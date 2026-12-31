/*
 * services/page_draft/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::structs::{
    ConvertDraftToPullRequest, DiscardPageDraft, ListUserPageDrafts, PageDraftContent,
    PageDraftDetail, PageDraftIdentity, PageDraftPageType, PageDraftView, SavePageDraft,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_draft::{self, Entity as PageDraft, Model as PageDraftModel};
use crate::services::page_pull_request::{
    CreatePagePullRequest, PagePullRequestDetail, PagePullRequestService,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{
    CategoryService, PageService, RelationService, ServiceContext, SiteService,
};
use crate::types::{Action, Permission, Reference, Resource};
use crate::utils::get_category_name;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, Set, Statement, Value,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use time::{Duration, OffsetDateTime};
use wikidot_normalize::normalize;

const MAX_PAGE_DRAFTS: usize = 2_000;
const PAGE_DRAFT_SCAN_LIMIT: usize = MAX_PAGE_DRAFTS + 1;

#[derive(Debug)]
pub struct PageDraftService;

#[derive(Debug, FromQueryResult)]
struct PageDraftCandidate {
    slug: String,
    title: String,
    draft_page_id: Option<i64>,
    active_page_id: Option<i64>,
    page_category_id: Option<i64>,
    active_revision_id: Option<i64>,
    hidden: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy)]
enum DraftTarget {
    Page { page_id: i64, category_id: i64 },
    Absent,
}

impl PageDraftService {
    /// Persist one page editor state, or replace the state for the same exact
    /// page identity. A changed slug is intentionally not treated as a draft
    /// rename: that lifecycle is not evidenced and therefore fails closed.
    pub async fn save(
        ctx: &ServiceContext<'_>,
        mut input: SavePageDraft,
    ) -> Result<PageDraftModel> {
        let make_error = || Error::new("failed to save page draft", ErrorType::Page);
        Self::require_actor(ctx, input.site_id, input.user_id)?;

        let site = SiteService::get(ctx, Reference::Id(input.site_id))
            .await
            .or_raise(make_error)?;
        if !site.drafts_enabled {
            bail!(Error::new(
                "page drafts are disabled on this site",
                ErrorType::PageDraftDisabled,
            ));
        }
        let save_time = now();
        let expires_at = compute_draft_expiry(save_time, site.draft_expiry_days);

        PageService::check_slug_is_not_url(&input.slug)?;
        normalize(&mut input.slug);
        if input.slug.is_empty() {
            return Err(Error::new(
                "cannot save a page draft with an empty slug",
                ErrorType::PageSlugEmpty,
            )
            .into());
        }

        // The reserved `_admin` page is gated on Site/Edit: a draft
        // targeting it requires site admin standing, like every other
        // mutation on that page.
        if PermissionService::slug_targets_reserved_admin_page(&input.slug) {
            let can_access_admin = PermissionService::check_user_can_access_admin(
                ctx,
                Some(input.user_id),
                input.site_id,
            )
            .await
            .or_raise(make_error)?;
            if !can_access_admin {
                return Err(Error::new(
                    "user does not have permission to save a page draft",
                    ErrorType::PermissionDenied,
                )
                .into());
            }
        }

        if let Some(page_id) = input.page_id {
            let page = PageService::get_direct_optional(ctx, page_id, false)
                .await
                .or_raise(make_error)?
                .ok_or_else(|| {
                    Error::new(
                        "cannot save a draft for an unavailable page",
                        ErrorType::PermissionDenied,
                    )
                })?;
            if page.site_id != input.site_id || page.slug != input.slug {
                return Err(Error::new(
                    "page draft identity does not match its target page",
                    ErrorType::PermissionDenied,
                )
                .into());
            }
            let can_edit = PermissionService::check_user_can_act_on_page(
                ctx,
                Some(input.user_id),
                &page,
                Action::Edit,
            )
            .await
            .or_raise(make_error)?;
            if !can_edit {
                return Err(Error::new(
                    "user does not have permission to save a page draft",
                    ErrorType::PermissionDenied,
                )
                .into());
            }
        } else {
            let target = PageService::get_optional(
                ctx,
                input.site_id,
                Reference::Slug(Cow::Borrowed(&input.slug)),
            )
            .await
            .or_raise(make_error)?;
            if target.is_some() {
                return Err(Error::new(
                    "an existing page draft must carry its page identity",
                    ErrorType::PermissionDenied,
                )
                .into());
            }

            let category_slug = get_category_name(&input.slug);
            let category = CategoryService::get_optional(
                ctx,
                input.site_id,
                Reference::Slug(Cow::Borrowed(category_slug)),
            )
            .await
            .or_raise(make_error)?;
            Self::ensure_page_permission(
                ctx,
                input.site_id,
                None,
                category.map(|category| category.category_id),
                input.user_id,
                Action::Create,
            )
            .await?;
        }

        let txn = ctx.transaction();
        let by_slug = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(input.site_id))
            .filter(page_draft::Column::UserId.eq(input.user_id))
            .filter(page_draft::Column::Slug.eq(&input.slug))
            .one(txn)
            .await
            .or_raise(make_error)?;
        let by_page = match input.page_id {
            Some(page_id) => PageDraft::find()
                .filter(page_draft::Column::SiteId.eq(input.site_id))
                .filter(page_draft::Column::UserId.eq(input.user_id))
                .filter(page_draft::Column::PageId.eq(page_id))
                .one(txn)
                .await
                .or_raise(make_error)?,
            None => None,
        };

        if let Some(ref draft) = by_slug
            && draft.page_id != input.page_id
        {
            return Err(Error::new(
                "page draft slug is already owned by another draft identity",
                ErrorType::PermissionDenied,
            )
            .into());
        }
        if let Some(ref draft) = by_page
            && draft.slug != input.slug
        {
            return Err(Error::new(
                "page draft target has an unobserved renamed identity",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        let draft = by_page.or(by_slug);
        match draft {
            Some(draft) => page_draft::ActiveModel {
                page_draft_id: Set(draft.page_draft_id),
                updated_at: Set(Some(save_time)),
                title: Set(input.title),
                wikitext: Set(input.wikitext),
                comments: Set(input.comments),
                author_note: Set(input.author_note),
                is_suggestion: Set(input.is_suggestion),
                expires_at: Set(expires_at),
                ..Default::default()
            }
            .update(txn)
            .await
            .or_raise(make_error),
            None => page_draft::ActiveModel {
                site_id: Set(input.site_id),
                page_id: Set(input.page_id),
                user_id: Set(input.user_id),
                slug: Set(input.slug),
                title: Set(input.title),
                wikitext: Set(input.wikitext),
                comments: Set(input.comments),
                author_note: Set(input.author_note),
                is_suggestion: Set(input.is_suggestion),
                expires_at: Set(expires_at),
                created_at: Set(save_time),
                updated_at: Set(None),
                ..Default::default()
            }
            .insert(txn)
            .await
            .or_raise(make_error),
        }
    }

    pub async fn list_for_user(
        ctx: &ServiceContext<'_>,
        ListUserPageDrafts {
            site_id,
            user_id,
            include_expired,
        }: ListUserPageDrafts,
    ) -> Result<Vec<PageDraftDetail>> {
        Self::require_actor(ctx, site_id, user_id)?;
        let make_error =
            || Error::new("failed to list user page drafts", ErrorType::Page);
        let current_time = now();
        let rows = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(site_id))
            .filter(page_draft::Column::UserId.eq(user_id))
            .order_by_desc(page_draft::Column::UpdatedAt)
            .order_by_desc(page_draft::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(rows
            .into_iter()
            .filter_map(|draft| {
                let expired = is_draft_expired(draft.expires_at, current_time);
                if expired && !include_expired {
                    return None;
                }
                Some(PageDraftDetail {
                    page_draft_id: draft.page_draft_id,
                    site_id: draft.site_id,
                    page_id: draft.page_id,
                    user_id: draft.user_id,
                    slug: draft.slug,
                    title: draft.title,
                    author_note: draft.author_note,
                    is_suggestion: draft.is_suggestion,
                    created_at: draft.created_at,
                    updated_at: draft.updated_at,
                    expires_at: draft.expires_at,
                    is_expired: expired,
                })
            })
            .collect())
    }

    pub async fn discard(
        ctx: &ServiceContext<'_>,
        DiscardPageDraft {
            identity,
            confirm_discard,
        }: DiscardPageDraft,
    ) -> Result<bool> {
        Self::require_actor(ctx, identity.site_id, identity.user_id)?;
        let site = SiteService::get(ctx, Reference::Id(identity.site_id)).await?;
        validate_draft_discard_policy(
            site.draft_require_discard_confirm,
            confirm_discard,
        )?;
        Self::remove(ctx, identity).await
    }

    pub async fn convert_to_pull_request(
        ctx: &ServiceContext<'_>,
        ConvertDraftToPullRequest {
            identity,
            title,
            description,
            discussion_thread_id,
            remove_draft,
        }: ConvertDraftToPullRequest,
    ) -> Result<PagePullRequestDetail> {
        Self::require_actor(ctx, identity.site_id, identity.user_id)?;
        let page_id = identity.page_id.ok_or_else(|| {
            Error::new(
                "only drafts targeting an existing page can be converted into a proposed revision",
                ErrorType::BadRequest,
            )
        })?;
        let draft = Self::get(ctx, identity.clone())
            .await?
            .ok_or_else(|| Error::new("page draft not found", ErrorType::PageNotFound))?;

        let pr = PagePullRequestService::create(
            ctx,
            CreatePagePullRequest {
                site_id: identity.site_id,
                page_id,
                author_user_id: identity.user_id,
                title,
                description: if description.is_empty() {
                    draft.author_note
                } else {
                    description
                },
                proposed_title: draft.title,
                proposed_wikitext: draft.wikitext,
                proposed_comments: draft.comments,
                discussion_thread_id,
            },
        )
        .await?;

        if remove_draft {
            let _ = Self::remove(ctx, identity).await?;
        }

        Ok(pr)
    }

    /// List visible drafts for a site. Only a live target with the same
    /// stored identity is considered an existing page; stale page-linked rows
    /// are omitted rather than receiving inferred rename/delete semantics.
    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_type: PageDraftPageType,
    ) -> Result<Vec<PageDraftView>> {
        Self::list_for_viewer(ctx, site_id, page_type, ctx.request().user_id).await
    }

    pub(crate) async fn list_for_viewer(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_type: PageDraftPageType,
        viewer_user_id: Option<i64>,
    ) -> Result<Vec<PageDraftView>> {
        let make_error = || Error::new("failed to list page drafts", ErrorType::Page);
        if ctx
            .request()
            .site_id
            .is_some_and(|request_site_id| request_site_id != site_id)
        {
            return Err(Error::new(
                "page draft site does not match the request context",
                ErrorType::PermissionDenied,
            )
            .into());
        }
        let txn = ctx.transaction();
        let candidates =
            PageDraftCandidate::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                format!(
                    r#"SELECT d.slug, d.title,
                              d.page_id AS draft_page_id,
                              p.page_id AS active_page_id,
                              p.page_category_id,
                              r.revision_id AS active_revision_id,
                              r.hidden
                       FROM page_draft d
                       LEFT JOIN page p
                         ON p.site_id = d.site_id
                        AND p.deleted_at IS NULL
                        AND ((d.page_id IS NOT NULL
                              AND p.page_id = d.page_id
                              AND p.slug = d.slug)
                             OR (d.page_id IS NULL AND p.slug = d.slug))
                       LEFT JOIN page_revision r ON r.revision_id = p.latest_revision_id
                       WHERE d.site_id = $1
                       ORDER BY d.created_at DESC,
                                d.page_draft_id DESC
                       LIMIT {PAGE_DRAFT_SCAN_LIMIT}"#,
                ),
                [Value::from(site_id)],
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;
        if candidates.len() > MAX_PAGE_DRAFTS {
            return Err(Error::new(
                "page draft scan exceeded its public limit",
                ErrorType::Page,
            )
            .into());
        }

        // The reserved `_admin` page is gated on Site/Edit, so its drafts
        // are visible to site admins only; every other draft is listed for
        // any viewer who can view its target, as on live Wikidot.
        let viewer_is_admin = match viewer_user_id {
            Some(user_id) => PermissionService::check_user_can_access_admin(
                ctx,
                Some(user_id),
                site_id,
            )
            .await
            .or_raise(make_error)?,
            None => false,
        };

        let mut listed = Vec::new();
        for candidate in candidates {
            if !viewer_is_admin
                && PermissionService::slug_targets_reserved_admin_page(&candidate.slug)
            {
                continue;
            }
            let target = match candidate.active_page_id {
                Some(page_id) => {
                    let (Some(category_id), Some(_), Some(hidden)) = (
                        candidate.page_category_id,
                        candidate.active_revision_id,
                        candidate.hidden,
                    ) else {
                        continue;
                    };
                    if hidden
                        .iter()
                        .any(|field| field == "title" || field == "slug")
                    {
                        continue;
                    }
                    DraftTarget::Page {
                        page_id,
                        category_id,
                    }
                }
                None if candidate.draft_page_id.is_some()
                    || page_type == PageDraftPageType::Exists =>
                {
                    continue;
                }
                None => DraftTarget::Absent,
            };
            let draft = PageDraftView {
                slug: candidate.slug,
                title: candidate.title,
            };
            listed.push((draft, target));
        }

        let viewable = Self::viewable_targets(ctx, site_id, viewer_user_id, &listed)
            .await
            .or_raise(make_error)?;
        Ok(listed
            .into_iter()
            .zip(viewable)
            .filter_map(|((draft, _), can_view)| can_view.then_some(draft))
            .collect())
    }

    /// Only a page the viewer is attributed on can add a page-scoped role to a
    /// check, so those pages are checked one by one and the rest together.
    async fn viewable_targets(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        viewer_user_id: Option<i64>,
        drafts: &[(PageDraftView, DraftTarget)],
    ) -> Result<Vec<bool>> {
        let page_ids = drafts
            .iter()
            .filter_map(|(_, target)| match target {
                DraftTarget::Page { page_id, .. } => Some(*page_id),
                DraftTarget::Absent => None,
            })
            .collect::<Vec<_>>();
        let attributed = match viewer_user_id {
            Some(user_id) => {
                RelationService::filter_attributed_page_ids(ctx, user_id, &page_ids)
                    .await?
            }
            None => BTreeSet::new(),
        };
        let absent_categories = CategoryService::get_ids_by_slug(
            ctx,
            site_id,
            drafts
                .iter()
                .filter(|(_, target)| matches!(target, DraftTarget::Absent))
                .map(|(draft, _)| get_category_name(&draft.slug)),
        )
        .await?;

        let category_ids = drafts
            .iter()
            .map(|(draft, target)| match target {
                DraftTarget::Page { category_id, .. } => Some(*category_id),
                DraftTarget::Absent => absent_categories
                    .get(get_category_name(&draft.slug))
                    .copied(),
            })
            .collect::<Vec<_>>();
        let mut viewable = PermissionService::batch_check_page_view_without_page_roles(
            ctx,
            viewer_user_id,
            site_id,
            &category_ids,
            &mut BTreeMap::new(),
        )
        .await?;

        let mut attributed_views = BTreeMap::new();
        for ((_, target), can_view) in drafts.iter().zip(&mut viewable) {
            let DraftTarget::Page {
                page_id,
                category_id,
            } = *target
            else {
                continue;
            };
            if !attributed.contains(&page_id) {
                continue;
            }
            *can_view = match attributed_views.get(&page_id) {
                Some(&can_view) => can_view,
                None => {
                    let can_view = Self::can_view_page(
                        ctx,
                        site_id,
                        page_id,
                        category_id,
                        viewer_user_id,
                    )
                    .await?;
                    attributed_views.insert(page_id, can_view);
                    can_view
                }
            };
        }
        Ok(viewable)
    }

    async fn can_view_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        page_category_id: i64,
        viewer_user_id: Option<i64>,
    ) -> Result<bool> {
        PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: viewer_user_id,
                site_id,
                page_reference: Some(Reference::Id(page_id)),
            },
            Permission {
                resource_type: Resource::Page,
                resource_category: Some(Reference::Id(page_category_id)),
                action: Action::View,
            },
        )
        .await
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        identity: PageDraftIdentity,
    ) -> Result<Option<PageDraftContent>> {
        Self::require_actor(ctx, identity.site_id, identity.user_id)?;
        let make_error = || Error::new("failed to get page draft", ErrorType::Page);
        let slug = normalize_draft_slug(identity.slug);
        let mut query = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(identity.site_id))
            .filter(page_draft::Column::UserId.eq(identity.user_id))
            .filter(page_draft::Column::Slug.eq(slug));
        query = match identity.page_id {
            Some(page_id) => query.filter(page_draft::Column::PageId.eq(page_id)),
            None => query.filter(page_draft::Column::PageId.is_null()),
        };
        query
            .one(ctx.transaction())
            .await
            .or_raise(make_error)
            .map(|draft| draft.map(PageDraftContent::from))
    }

    pub async fn exists(
        ctx: &ServiceContext<'_>,
        identity: PageDraftIdentity,
    ) -> Result<bool> {
        Self::require_actor(ctx, identity.site_id, identity.user_id)?;
        let make_error = || Error::new("failed to check page draft", ErrorType::Page);
        let slug = normalize_draft_slug(identity.slug);
        let mut query = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(identity.site_id))
            .filter(page_draft::Column::UserId.eq(identity.user_id))
            .filter(page_draft::Column::Slug.eq(slug));
        query = match identity.page_id {
            Some(page_id) => query.filter(page_draft::Column::PageId.eq(page_id)),
            None => query.filter(page_draft::Column::PageId.is_null()),
        };
        Ok(query
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .is_some())
    }

    pub async fn remove(
        ctx: &ServiceContext<'_>,
        identity: PageDraftIdentity,
    ) -> Result<bool> {
        Self::require_actor(ctx, identity.site_id, identity.user_id)?;
        let make_error = || Error::new("failed to remove page draft", ErrorType::Page);
        let slug = normalize_draft_slug(identity.slug);
        let mut query = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(identity.site_id))
            .filter(page_draft::Column::UserId.eq(identity.user_id))
            .filter(page_draft::Column::Slug.eq(slug));
        query = match identity.page_id {
            Some(page_id) => query.filter(page_draft::Column::PageId.eq(page_id)),
            None => query.filter(page_draft::Column::PageId.is_null()),
        };
        let Some(draft) = query.one(ctx.transaction()).await.or_raise(make_error)? else {
            return Ok(false);
        };
        PageDraft::delete_by_id(draft.page_draft_id)
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(true)
    }

    async fn ensure_page_permission(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: Option<i64>,
        page_category_id: Option<i64>,
        user_id: i64,
        action: Action,
    ) -> Result<()> {
        let can_act = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: Some(user_id),
                site_id,
                page_reference: page_id.map(Reference::Id),
            },
            Permission {
                resource_type: Resource::Page,
                resource_category: page_category_id.map(Reference::Id),
                action,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check page draft permission",
                ErrorType::Permission,
            )
        })?;
        if can_act {
            Ok(())
        } else {
            Err(Error::new(
                "user does not have permission to save a page draft",
                ErrorType::PermissionDenied,
            )
            .into())
        }
    }

    fn require_actor(ctx: &ServiceContext<'_>, site_id: i64, user_id: i64) -> Result<()> {
        if ctx.request().site_id != Some(site_id) {
            return Err(Error::new(
                "page draft site does not match the request context",
                ErrorType::PermissionDenied,
            )
            .into());
        }
        if ctx.request().user_id != Some(user_id) {
            return Err(Error::new(
                "page draft actor does not match the request context",
                ErrorType::PermissionDenied,
            )
            .into());
        }
        Ok(())
    }
}

fn normalize_draft_slug(mut slug: String) -> String {
    normalize(&mut slug);
    slug
}

pub(crate) fn compute_draft_expiry(
    saved_at: OffsetDateTime,
    expiry_days: Option<i32>,
) -> Option<OffsetDateTime> {
    expiry_days
        .filter(|days| *days > 0)
        .map(|days| saved_at + Duration::days(i64::from(days)))
}

pub(crate) fn is_draft_expired(
    expires_at: Option<OffsetDateTime>,
    now_time: OffsetDateTime,
) -> bool {
    expires_at.is_some_and(|ts| ts <= now_time)
}

pub(crate) fn validate_draft_discard_policy(
    require_confirm: bool,
    confirm_discard: bool,
) -> Result<()> {
    if require_confirm && !confirm_discard {
        bail!(Error::new(
            "discarding a page draft requires explicit confirmation on this site",
            ErrorType::PageDraftDiscardConfirmationRequired,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod lifecycle_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::relation;
    use crate::services::context::test_state::state_with_database;
    use crate::types::{RelationObjectType, RelationType};
    use sea_orm::{DatabaseBackend, MockDatabase, TransactionTrait};
    use std::collections::HashSet;

    #[test]
    fn draft_expiry_calculation_and_expiration_check() {
        let base = OffsetDateTime::UNIX_EPOCH;
        assert_eq!(compute_draft_expiry(base, None), None);
        assert_eq!(compute_draft_expiry(base, Some(0)), None);
        assert_eq!(compute_draft_expiry(base, Some(-5)), None);

        let expiry = compute_draft_expiry(base, Some(7)).expect("7-day expiry");
        assert_eq!(expiry, base + Duration::days(7));
        assert!(!is_draft_expired(Some(expiry), base + Duration::days(6)));
        assert!(is_draft_expired(Some(expiry), base + Duration::days(7)));
        assert!(!is_draft_expired(None, base + Duration::days(365)));
    }

    #[test]
    fn draft_discard_confirmation_policy_enforces_guard() {
        assert!(validate_draft_discard_policy(false, false).is_ok());
        assert!(validate_draft_discard_policy(true, true).is_ok());
        let err = validate_draft_discard_policy(true, false)
            .expect_err("discard without confirm should fail");
        assert!(crate::error::exn_any_error(&err, |e| {
            matches!(
                e.error_type,
                ErrorType::PageDraftDiscardConfirmationRequired
            )
        }));
    }

    fn candidate(
        slug: &str,
        page: Option<(i64, Option<i64>)>,
        hidden: &[&str],
    ) -> BTreeMap<&'static str, Value> {
        BTreeMap::from([
            ("slug", Value::from(slug)),
            ("title", Value::from(format!("Draft of {slug}"))),
            (
                "draft_page_id",
                Value::from(page.map(|(page_id, _)| page_id)),
            ),
            (
                "active_page_id",
                Value::from(page.map(|(page_id, _)| page_id)),
            ),
            (
                "page_category_id",
                Value::from(page.and_then(|(_, category_id)| category_id)),
            ),
            ("active_revision_id", Value::from(page.map(|_| 20_i64))),
            (
                "hidden",
                Value::from(
                    hidden
                        .iter()
                        .map(|field| (*field).to_owned())
                        .collect::<Vec<_>>(),
                ),
            ),
        ])
    }

    /// Lets `user_id` view pages in every category but `closed_category`.
    fn allow_views(ctx: &ServiceContext<'_>, user_id: Option<i64>, closed_category: i64) {
        ctx.cache_site_allows_view(user_id, 1, true);
        ctx.cache_user_permissions_without_page_roles(
            user_id,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );
        for category_id in [5, 6, 7] {
            ctx.cache_category_scoped_permission(
                1,
                Resource::Page,
                category_id,
                Action::View,
                category_id == closed_category,
            );
        }
    }

    #[tokio::test]
    async fn listed_drafts_are_checked_in_one_batch() {
        let mut orphan = candidate("orphan", Some((14, Some(5))), &[]);
        orphan.insert("active_page_id", Value::from(None::<i64>));
        let candidates = vec![
            candidate("open", Some((10, Some(5))), &[]),
            candidate("closed:page", Some((11, Some(6))), &[]),
            candidate("hidden", Some((12, Some(5))), &["title"]),
            candidate("uncategorized", Some((13, None)), &[]),
            orphan,
            candidate("new:absent", None, &[]),
            candidate("closed:absent", None, &[]),
        ];
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([candidates])
            .append_query_results([[
                BTreeMap::from([
                    ("0_slug", Value::from("closed")),
                    ("1_category_id", Value::from(6_i64)),
                ]),
                BTreeMap::from([
                    ("0_slug", Value::from("new")),
                    ("1_category_id", Value::from(7_i64)),
                ]),
            ]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        allow_views(&ctx, None, 6);

        let drafts =
            PageDraftService::list_for_viewer(&ctx, 1, PageDraftPageType::All, None)
                .await
                .unwrap();
        assert_eq!(
            drafts
                .iter()
                .map(|draft| draft.slug.as_str())
                .collect::<Vec<_>>(),
            ["open", "new:absent"],
        );
        assert_eq!(drafts[0].title, "Draft of open");
    }

    #[tokio::test]
    async fn pages_the_viewer_is_attributed_on_are_checked_once_each() {
        let draft = |page_id, category_id| {
            (
                PageDraftView {
                    slug: format!("page-{page_id}"),
                    title: String::new(),
                },
                DraftTarget::Page {
                    page_id,
                    category_id,
                },
            )
        };
        let attribution = relation::Model {
            relation_id: 1,
            relation_type: RelationType::PageAttribution,
            dest_type: RelationObjectType::Page,
            dest_id: 11,
            from_type: RelationObjectType::User,
            from_id: 7,
            metadata: serde_json::Value::Null,
            created_by: 7,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[attribution]])
            .append_query_results(vec![Vec::<relation::Model>::new(); 8])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        allow_views(&ctx, Some(7), 6);

        let drafts = [draft(10, 5), draft(11, 5), draft(11, 5)];
        let viewable =
            PageDraftService::viewable_targets(&ctx, 1, Some(7), &drafts).await;
        drop(ctx);
        drop(transaction);
        let statements = database.into_transaction_log();
        let viewable =
            viewable.unwrap_or_else(|error| panic!("{error:?}\n{statements:#?}"));
        assert_eq!(viewable, [true, false, false]);
    }
}
