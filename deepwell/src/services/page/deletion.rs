use super::{PageDeletePermissionOutput, PageService, service::check_last_revision};
use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Model as Page};
use crate::models::page_deletion_approval::{self as approval, Entity as Approval};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::relation::{GetPageAttributions, PageAttribution};
use crate::services::role::{GetUserRolesInput, RoleService, user_has_staff_designation};
use crate::services::{
    PageHoldService, PageLockService, RelationService, ServiceContext,
};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set};
use sea_query::OnConflict;
use std::collections::{BTreeSet, HashMap};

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
                Self::clear_deletion_approvals(ctx, &[page_id]).await?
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
        Self::clear_deletion_approvals(ctx, &[page_id]).await
    }

    pub(super) async fn lock_live_pages(
        ctx: &ServiceContext<'_>,
        page_ids: impl IntoIterator<Item = i64>,
    ) -> Result<HashMap<i64, Page>> {
        let pages = page::Entity::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .order_by_asc(page::Column::PageId)
            .lock_exclusive()
            .all(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to lock pages", ErrorType::Page))?;
        Ok(pages
            .into_iter()
            .filter(|page| page.deleted_at.is_none())
            .map(|page| (page.page_id, page))
            .collect())
    }

    pub(super) async fn clear_deletion_approvals(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<()> {
        Approval::delete_many()
            .filter(approval::Column::PageId.is_in(page_ids.iter().copied()))
            .exec(ctx.transaction())
            .await
            .or_raise(approval_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::relation;
    use crate::services::context::test_state::{sample_page, state_with_database};
    use crate::types::{RelationObjectType, RelationType};
    use sea_orm::{
        DatabaseBackend, DbErr, MockDatabase, MockExecResult, TransactionTrait,
    };
    use time::OffsetDateTime;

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

    #[tokio::test]
    async fn live_pages_are_locked_with_one_query() {
        let live = sample_page();
        let deleted = Page {
            page_id: 11,
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..sample_page()
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[live, deleted]])
            .append_query_errors([DbErr::Custom("page query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let locked = PageService::lock_live_pages(&ctx, [10, 11]).await.unwrap();
        assert_eq!(locked.into_keys().collect::<Vec<_>>(), [10]);
        let error = PageService::lock_live_pages(&ctx, [10])
            .await
            .expect_err("a failed page query should be reported");
        assert_eq!(error.error_type, ErrorType::Page);
    }

    #[tokio::test]
    async fn rejecting_a_deletion_clears_every_approval() {
        let attribution = |relation_id, user_id| relation::Model {
            relation_id,
            relation_type: RelationType::PageAttribution,
            dest_type: RelationObjectType::Page,
            dest_id: 10,
            from_type: RelationObjectType::User,
            from_id: user_id,
            metadata: serde_json::json!({
                "attribution_type": "author",
                "attribution_date": "2026-01-01",
            }),
            created_by: user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        };
        let cleared = MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_page()]])
            .append_query_results([[attribution(1, ADMIN_USER_ID), attribution(2, 5)]])
            .append_query_results([Vec::<approval::Model>::new()])
            .append_query_results([[sample_page()]])
            .append_exec_results([cleared.clone(), cleared])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let status = PageService::decide_deletion(
            &ctx,
            &sample_page(),
            ADMIN_USER_ID,
            sample_page().latest_revision_id.unwrap(),
            DeletionDecision::Reject,
        )
        .await
        .unwrap();
        assert_eq!(status.consensus.unwrap().approval_count, 0);
        PageService::reset_deletion_approvals_for_attribution_change(&ctx, 10)
            .await
            .unwrap();
        drop(ctx);
        drop(transaction);
        let deletes = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.to_string().starts_with("DELETE"))
            .count();
        assert_eq!(deletes, 2);
    }
}
