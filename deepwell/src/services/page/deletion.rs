use super::{PageDeletePermissionOutput, PageService, service::check_last_revision};
use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::Model as Page;
use crate::models::page_deletion_approval::{self as approval, Entity as Approval};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::relation::{GetPageAttributions, PageAttribution};
use crate::services::role::{GetUserRolesInput, RoleService, user_has_staff_designation};
use crate::services::{
    PageHoldService, PageLockService, RelationService, ServiceContext,
};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Set};
use sea_query::OnConflict;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeletionDecision {
    Approve,
    Withdraw,
    Reject,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeletionConsensus {
    pub author_count: usize,
    pub approval_count: usize,
    pub approved: bool,
}

impl DeletionConsensus {
    fn new(authors: &BTreeSet<i64>, approvals: &BTreeSet<i64>, user_id: i64) -> Self {
        Self {
            author_count: authors.len(),
            approval_count: authors.intersection(approvals).count(),
            approved: approvals.contains(&user_id),
        }
    }

    fn unanimous(&self) -> bool {
        self.approval_count == self.author_count
    }
}

fn authors(attributions: &[PageAttribution]) -> BTreeSet<i64> {
    attributions
        .iter()
        .filter(|entry| entry.metadata.attribution_type.is_current_author())
        .map(|entry| entry.user_id)
        .collect()
}

fn approval_error() -> Error {
    Error::new("failed to access page deletion approvals", ErrorType::Page)
}

async fn staff_override(
    ctx: &ServiceContext<'_>,
    page: &Page,
    user_id: i64,
) -> Result<bool> {
    if matches!(user_id, ADMIN_USER_ID | SYSTEM_USER_ID) {
        return Ok(true);
    }
    let roles = RoleService::get_all_roles_for_user_and_site(
        ctx,
        GetUserRolesInput {
            site_id: page.site_id,
            user_id: Some(user_id),
            page_reference: None,
        },
    )
    .await?;
    let names = roles
        .iter()
        .map(|role| role.name.as_str())
        .collect::<Vec<_>>();
    if !user_has_staff_designation(&names) && !names.contains(&"root") {
        return Ok(false);
    }
    PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            site_id: page.site_id,
            user_id: Some(user_id),
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Page,
            resource_category: Some(Reference::Id(page.page_category_id)),
            action: Action::Delete,
        },
    )
    .await
}

impl PageService {
    pub(super) async fn deletion_attributions(
        ctx: &ServiceContext<'_>,
        page: &Page,
    ) -> Result<Vec<PageAttribution>> {
        RelationService::get_page_attributions(
            ctx,
            GetPageAttributions {
                site_id: page.site_id,
                page: Reference::Id(page.page_id),
            },
        )
        .await
    }

    pub async fn deletion_permission(
        ctx: &ServiceContext<'_>,
        page: &Page,
        user_id: i64,
    ) -> Result<PageDeletePermissionOutput> {
        let attributions = Self::deletion_attributions(ctx, page).await?;
        Self::deletion_status(ctx, page, user_id, &attributions).await
    }

    async fn deletion_status(
        ctx: &ServiceContext<'_>,
        page: &Page,
        user_id: i64,
        attributions: &[PageAttribution],
    ) -> Result<PageDeletePermissionOutput> {
        let authors = authors(attributions);
        let collaborative = authors.len() > 1;
        let staff_override = collaborative && staff_override(ctx, page, user_id).await?;
        let consensus = if collaborative && authors.contains(&user_id) {
            let approvals = Approval::find()
                .filter(approval::Column::PageId.eq(page.page_id))
                .filter(approval::Column::RevisionId.eq(page.latest_revision_id))
                .all(ctx.transaction())
                .await
                .or_raise(approval_error)?
                .into_iter()
                .map(|row| row.user_id)
                .collect();
            Some(DeletionConsensus::new(&authors, &approvals, user_id))
        } else {
            None
        };
        Ok(PageDeletePermissionOutput {
            can_delete: !collaborative
                || staff_override
                || consensus.as_ref().is_some_and(DeletionConsensus::unanimous),
            consensus,
            staff_override,
        })
    }

    pub(super) async fn require_deletion_consensus(
        ctx: &ServiceContext<'_>,
        page: &Page,
        user_id: i64,
        attributions: &[PageAttribution],
    ) -> Result<()> {
        let status = Self::deletion_status(ctx, page, user_id, attributions).await?;
        if !status.can_delete
            || ((status.consensus.is_some() || status.staff_override)
                && !PermissionService::check_user_can_act_on_page(
                    ctx,
                    Some(user_id),
                    page,
                    Action::Delete,
                )
                .await?)
        {
            bail!(Error::new(
                "all current authors must approve deletion of this revision",
                ErrorType::PermissionDenied
            ));
        }
        Ok(())
    }

    pub async fn decide_deletion(
        ctx: &ServiceContext<'_>,
        page: &Page,
        user_id: i64,
        last_revision_id: i64,
        decision: DeletionDecision,
    ) -> Result<PageDeletePermissionOutput> {
        let page = Self::lock_active_page(ctx, page.page_id).await?;
        check_last_revision(None, page.latest_revision_id, last_revision_id)?;
        let attributions = Self::deletion_attributions(ctx, &page).await?;
        let authors = authors(&attributions);
        if authors.len() < 2 || !authors.contains(&user_id) {
            bail!(Error::new(
                "only co-authors can decide on page deletion",
                ErrorType::PermissionDenied
            ));
        }
        let page_id = page.page_id;
        match decision {
            DeletionDecision::Approve => {
                PageHoldService::require_not_held(ctx, page_id).await?;
                PageLockService::require_write_allowed_for_page(ctx, &page, user_id)
                    .await?;
                Approval::insert(approval::ActiveModel {
                    page_id: Set(page_id),
                    user_id: Set(user_id),
                    revision_id: Set(last_revision_id),
                })
                .on_conflict(
                    OnConflict::columns([
                        approval::Column::PageId,
                        approval::Column::UserId,
                    ])
                    .update_column(approval::Column::RevisionId)
                    .to_owned(),
                )
                .exec_without_returning(ctx.transaction())
                .await
                .or_raise(approval_error)?;
            }
            DeletionDecision::Withdraw => {
                Approval::delete_by_id((page_id, user_id))
                    .exec(ctx.transaction())
                    .await
                    .or_raise(approval_error)?;
            }
            DeletionDecision::Reject => {
                Self::clear_deletion_approvals(ctx, page_id).await?
            }
        }
        Self::deletion_status(ctx, &page, user_id, &attributions).await
    }

    pub async fn lock_active_page(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Page> {
        Self::get_direct_optional_for_update(ctx, page_id, false)
            .await?
            .ok_or_else(|| Error::new("page was already deleted", ErrorType::Page).into())
    }

    pub(crate) async fn reset_deletion_approvals_for_attribution_change(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<()> {
        Self::lock_active_page(ctx, page_id).await?;
        Self::clear_deletion_approvals(ctx, page_id).await
    }

    pub(super) async fn clear_deletion_approvals(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<()> {
        Approval::delete_many()
            .filter(approval::Column::PageId.eq(page_id))
            .exec(ctx.transaction())
            .await
            .or_raise(approval_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_count_distinct_current_authors_only() {
        let authors = BTreeSet::from([1, 1, 2, 3]);
        let mut approvals = BTreeSet::from([1, 1, 2, 4]);
        let pending = DeletionConsensus::new(&authors, &approvals, 3);
        assert_eq!((pending.approval_count, pending.author_count), (2, 3));
        assert!(!pending.approved);
        assert!(!pending.unanimous());
        approvals.insert(3);
        let ready = DeletionConsensus::new(&authors, &approvals, 3);
        assert!(ready.approved && ready.unanimous());
        approvals.remove(&1);
        assert!(!DeletionConsensus::new(&authors, &approvals, 3).unanimous());
    }
}
