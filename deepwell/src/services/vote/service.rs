/*
 *
 * services/vote/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::policy::is_self_vote_blocked;
use super::structs::{
    BatchVoteAction, BatchVoteActionOutput, CountVoteHistory, CreateVote, GetVote,
    GetVoteHistory, VoteHistoryKind,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Model as PageModel};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::page_vote::{self, Entity as PageVote, Model as PageVoteModel};
use crate::services::AuditService;
use crate::services::ServiceContext;
use crate::services::audit::AuditEvent;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::relation::{GetPageAttributions, RelationService};
use crate::services::settings::PageRatingVisibility;
use crate::services::site::SiteService;
use crate::types::{Action, PageId, Permission, Reference, RerenderDepth, Resource};
use crate::utils::now;
use pastey::paste;
use sea_orm::query::Order;
use sea_orm::sea_query::{Expr, Query};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};
use time::OffsetDateTime;

const MAX_CURRENT_PAGE_VOTES: usize = 16_384;
const CURRENT_PAGE_VOTE_QUERY_LIMIT: u64 = MAX_CURRENT_PAGE_VOTES as u64 + 1;
pub const MAXIMUM_VOTE_INVALIDATION_REASON_LENGTH: usize = 1000;

pub fn normalize_vote_invalidation_reason(reason: &str) -> Result<String> {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        bail!(Error::new(
            "a reason is required when invalidating or restoring votes",
            ErrorType::BadRequest,
        ));
    }
    if trimmed.chars().count() > MAXIMUM_VOTE_INVALIDATION_REASON_LENGTH {
        bail!(Error::new(
            format!(
                "vote invalidation reason exceeds maximum length of {MAXIMUM_VOTE_INVALIDATION_REASON_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed.to_owned())
}

fn hidden_vote_moderator_permission() -> Permission<'static> {
    Permission::new(Resource::Page, Action::BypassLock)
        .expect("page bypass-lock is a valid permission")
}

pub fn validate_batch_vote_window(
    since: Option<OffsetDateTime>,
    until: Option<OffsetDateTime>,
) -> Result<()> {
    if let (Some(since), Some(until)) = (since, until)
        && since > until
    {
        bail!(Error::new(
            "batch vote invalidation time window start must not be after its end",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct VoteService;

impl VoteService {
    pub fn individual_votes_hidden_policy(
        site_hide_individual_votes: bool,
        category_visibility: PageRatingVisibility,
        is_self_vote: bool,
        viewer_is_moderator: bool,
        official_capacity: bool,
    ) -> std::result::Result<(), &'static str> {
        if is_self_vote {
            return Ok(());
        }
        if category_visibility == PageRatingVisibility::Anonymous {
            return Err("this category keeps individual page ratings anonymous");
        }
        if site_hide_individual_votes {
            if viewer_is_moderator && official_capacity {
                return Ok(());
            }
            if viewer_is_moderator {
                return Err(
                    "individual votes are hidden on this site; moderators must explicitly request official-capacity access",
                );
            }
            return Err("this site hides individual votes on pages");
        }
        Ok(())
    }

    pub async fn ensure_can_view_individual_votes(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_visibility: PageRatingVisibility,
        is_self_vote: bool,
        official_capacity: bool,
    ) -> Result<()> {
        if is_self_vote {
            return Ok(());
        }
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let viewer_user_id = ctx.request().user_id().ok();
        let viewer_is_moderator = if site.hide_individual_votes {
            match viewer_user_id {
                Some(user_id) => {
                    let perm_ctx = CheckPermissionContext {
                        user_id: Some(user_id),
                        site_id,
                        page_reference: None,
                    };
                    let can_edit_site = PermissionService::check_user_can(
                        ctx,
                        &perm_ctx,
                        Permission::new(Resource::Site, Action::Edit)
                            .expect("site edit is a valid permission"),
                    )
                    .await?;
                    if can_edit_site {
                        true
                    } else {
                        PermissionService::check_user_can(
                            ctx,
                            &perm_ctx,
                            hidden_vote_moderator_permission(),
                        )
                        .await?
                    }
                }
                None => false,
            }
        } else {
            false
        };

        if let Err(message) = Self::individual_votes_hidden_policy(
            site.hide_individual_votes,
            category_visibility,
            is_self_vote,
            viewer_is_moderator,
            official_capacity,
        ) {
            return Err(Error::new(message, ErrorType::PermissionDenied).into());
        }

        if site.hide_individual_votes && viewer_is_moderator && official_capacity {
            info!(
                "Moderator user ID {:?} accessed hidden individual votes on site ID {} in official capacity",
                viewer_user_id, site_id,
            );
        }
        Ok(())
    }

    pub async fn collect_page_author_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<Vec<i64>> {
        let make_error = || {
            Error::new(
                format!("failed to load author IDs for page ID {page_id}"),
                ErrorType::PageVote,
            )
        };
        let mut authors = Vec::new();
        if let Some(first_rev) = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .order_by_asc(page_revision::Column::RevisionNumber)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
        {
            authors.push(first_rev.user_id);
        }
        let attributions = RelationService::get_page_attributions(
            ctx,
            GetPageAttributions {
                site_id,
                page: Reference::Id(page_id),
            },
        )
        .await
        .or_raise(make_error)?;
        for attr in attributions {
            if !authors.contains(&attr.user_id) {
                authors.push(attr.user_id);
            }
        }
        Ok(authors)
    }

    pub async fn enforce_self_vote_policy(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        actor_user_id: i64,
        value: i16,
        blocked_values: &[i16],
    ) -> Result<()> {
        if blocked_values.is_empty() || !blocked_values.contains(&value) {
            return Ok(());
        }
        let authors = Self::collect_page_author_ids(ctx, site_id, page_id).await?;
        if is_self_vote_blocked(actor_user_id, &authors, value, blocked_values) {
            return Err(Error::new(
                format!(
                    "self-voting with score value {value} is restricted on this page"
                ),
                ErrorType::PermissionDenied,
            )
            .into());
        }
        Ok(())
    }

    pub fn defer_page_refresh(ctx: &ServiceContext<'_>, page: &PageModel) -> Result<()> {
        ctx.defer_public_content_cache_invalidate_site(page.site_id)?;
        ctx.defer_rerender_page(PageId::from_page_model(page), RerenderDepth::default())
    }

    pub async fn get_current_page_votes(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        rating_system: &str,
    ) -> Result<Vec<PageVoteModel>> {
        let votes = Self::get_history(
            ctx,
            GetVoteHistory {
                kind: VoteHistoryKind::Page(page_id),
                start_id: 0,
                deleted: Some(false),
                disabled: Some(false),
                limit: CURRENT_PAGE_VOTE_QUERY_LIMIT,
                offset: 0,
                descending: false,
                site_id: None,
            },
            Some(rating_system),
        )
        .await?;

        if votes.len() > MAX_CURRENT_PAGE_VOTES {
            return Err(Error::new(
                format!(
                    "current vote list for page ID {page_id} exceeded its safe bound"
                ),
                ErrorType::PageVote,
            )
            .into());
        }

        Ok(votes)
    }

    pub async fn add(
        ctx: &ServiceContext<'_>,
        CreateVote {
            page_id,
            user_id,
            value,
        }: CreateVote,
        rating_system: &str,
    ) -> Result<Option<PageVoteModel>> {
        let txn = ctx.transaction();
        info!(
            "Casting new vote by user ID {} on page ID {} (value {})",
            user_id, page_id, value,
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to add new vote by user ID {} on page ID {} (value {})",
                    user_id, page_id, value,
                ),
                ErrorType::PageVote,
            )
        };

        let key = GetVote { page_id, user_id };
        if let Some(vote) = Self::get_optional(ctx, key, rating_system)
            .await
            .or_raise(make_error)?
        {
            if vote.disabled_at.is_some() {
                bail!(make_error());
            }

            if vote.value == value {
                return Ok(None);
            }

            let result = PageVote::update_many()
                .col_expr(page_vote::Column::DeletedAt, Expr::value(Some(now())))
                .filter(
                    Condition::all()
                        .add(page_vote::Column::PageVoteId.eq(vote.page_vote_id))
                        .add(page_vote::Column::DeletedAt.is_null())
                        .add(page_vote::Column::DisabledAt.is_null()),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?;

            match result.rows_affected {
                1 => {}
                _ => bail!(make_error()),
            }
        }

        let model = page_vote::ActiveModel {
            page_id: Set(page_id),
            user_id: Set(user_id),
            rating_system: Set(rating_system.to_owned()),
            value: Set(value),
            ..Default::default()
        };

        let vote = model.insert(txn).await.or_raise(make_error)?;
        Ok(Some(vote))
    }

    #[inline]
    pub async fn get(
        ctx: &ServiceContext<'_>,
        key: GetVote,
        rating_system: &str,
    ) -> Result<PageVoteModel> {
        find_or_error!(Self::get_optional(ctx, key, rating_system), "vote", Vote)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        GetVote { page_id, user_id }: GetVote,
        rating_system: &str,
    ) -> Result<Option<PageVoteModel>> {
        let txn = ctx.transaction();
        let vote = PageVote::find()
            .filter(
                Condition::all()
                    .add(page_vote::Column::PageId.eq(page_id))
                    .add(page_vote::Column::UserId.eq(user_id))
                    .add(page_vote::Column::RatingSystem.eq(rating_system))
                    .add(page_vote::Column::DeletedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to get individual vote by user ID {} on page ID {}",
                        user_id, page_id,
                    ),
                    ErrorType::PageVote,
                )
            })?;

        Ok(vote)
    }

    pub async fn action(
        ctx: &ServiceContext<'_>,
        key: GetVote,
        rating_system: &str,
        enable: bool,
        acting_user_id: i64,
        reason: &str,
    ) -> Result<PageVoteModel> {
        info!(
            "{} vote on {:?} (performed by user ID {})",
            if enable { "Enabling" } else { "Disabling" },
            key,
            acting_user_id,
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to {} vote on {:?} (performed by user ID {})",
                    if enable { "enable" } else { "disable" },
                    key,
                    acting_user_id,
                ),
                ErrorType::PageVote,
            )
        };

        let normalized_reason =
            normalize_vote_invalidation_reason(reason).or_raise(make_error)?;

        let txn = ctx.transaction();
        let model = Self::get(ctx, key, rating_system)
            .await
            .or_raise(make_error)?;

        let already_in_target_state = if enable {
            model.disabled_at.is_none()
        } else {
            model.disabled_at.is_some()
        };
        if already_in_target_state {
            return Ok(model);
        }

        let (disabled_at, disabled_by) = if enable {
            (None, None)
        } else {
            (Some(now()), Some(acting_user_id))
        };
        let disabled_reason = if enable {
            None
        } else {
            Some(normalized_reason)
        };

        let result = PageVote::update_many()
            .col_expr(page_vote::Column::DisabledAt, Expr::value(disabled_at))
            .col_expr(page_vote::Column::DisabledBy, Expr::value(disabled_by))
            .col_expr(
                page_vote::Column::DisabledReason,
                Expr::value(disabled_reason),
            )
            .filter(
                Condition::all()
                    .add(page_vote::Column::PageVoteId.eq(model.page_vote_id))
                    .add(page_vote::Column::DeletedAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        match result.rows_affected {
            1 => {}
            _ => bail!(make_error()),
        }

        let model = Self::get(ctx, key, rating_system)
            .await
            .or_raise(make_error)?;
        Ok(model)
    }

    pub async fn batch_action_user_votes(
        ctx: &ServiceContext<'_>,
        BatchVoteAction {
            site_id,
            user_id,
            enable,
            acting_user_id,
            reason,
            since,
            until,
            ip_address,
        }: BatchVoteAction,
    ) -> Result<BatchVoteActionOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to batch {} votes for user ID {} on site ID {} (performed by user ID {})",
                    if enable { "enable" } else { "disable" },
                    user_id,
                    site_id,
                    acting_user_id,
                ),
                ErrorType::PageVote,
            )
        };

        let normalized_reason = normalize_vote_invalidation_reason(&reason)?;
        validate_batch_vote_window(since, until)?;

        let txn = ctx.transaction();
        let site_pages_subquery = Query::select()
            .column(page::Column::PageId)
            .from(page::Entity)
            .and_where(page::Column::SiteId.eq(site_id))
            .to_owned();

        let mut condition = Condition::all()
            .add(page_vote::Column::UserId.eq(user_id))
            .add(page_vote::Column::DeletedAt.is_null())
            .add(page_vote::Column::PageId.in_subquery(site_pages_subquery));

        condition = if enable {
            condition.add(page_vote::Column::DisabledAt.is_not_null())
        } else {
            condition.add(page_vote::Column::DisabledAt.is_null())
        };

        if let Some(since) = since {
            condition = condition.add(page_vote::Column::CreatedAt.gte(since));
        }
        if let Some(until) = until {
            condition = condition.add(page_vote::Column::CreatedAt.lte(until));
        }

        let matching = PageVote::find()
            .filter(condition)
            .all(txn)
            .await
            .or_raise(make_error)?;

        if matching.is_empty() {
            return Ok(BatchVoteActionOutput {
                affected_votes: 0,
                affected_page_ids: Vec::new(),
                enabled: enable,
                reason: normalized_reason,
            });
        }

        let vote_ids = matching
            .iter()
            .map(|vote| vote.page_vote_id)
            .collect::<Vec<_>>();
        let affected_page_ids = matching
            .iter()
            .map(|vote| vote.page_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();

        let (disabled_at, disabled_by, disabled_reason) = if enable {
            (None, None, None)
        } else {
            (
                Some(now()),
                Some(acting_user_id),
                Some(normalized_reason.clone()),
            )
        };

        let result = PageVote::update_many()
            .col_expr(page_vote::Column::DisabledAt, Expr::value(disabled_at))
            .col_expr(page_vote::Column::DisabledBy, Expr::value(disabled_by))
            .col_expr(
                page_vote::Column::DisabledReason,
                Expr::value(disabled_reason),
            )
            .filter(page_vote::Column::PageVoteId.is_in(vote_ids))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        let pages = page::Entity::find()
            .filter(page::Column::PageId.is_in(affected_page_ids.clone()))
            .all(txn)
            .await
            .or_raise(make_error)?;
        for page in &pages {
            Self::defer_page_refresh(ctx, page).or_raise(make_error)?;
        }

        AuditService::log(
            ctx,
            ip_address.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            AuditEvent::PageVoteBatchAction {
                acting_user_id,
                target_user_id: user_id,
                site_id,
                enable,
                affected_votes: i32::try_from(result.rows_affected).unwrap_or(i32::MAX),
                reason: &normalized_reason,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(BatchVoteActionOutput {
            affected_votes: result.rows_affected,
            affected_page_ids,
            enabled: enable,
            reason: normalized_reason,
        })
    }

    pub async fn remove(
        ctx: &ServiceContext<'_>,
        key: GetVote,
        rating_system: &str,
    ) -> Result<PageVoteModel> {
        info!("Removing vote {key:?}");

        let make_error = || {
            Error::new(
                format!(
                    "failed to remove vote by user ID {} on page ID {}",
                    key.user_id, key.page_id,
                ),
                ErrorType::PageVote,
            )
        };

        let txn = ctx.transaction();
        let vote = Self::get(ctx, key, rating_system)
            .await
            .or_raise(make_error)?;

        if vote.disabled_at.is_some() {
            bail!(make_error());
        }

        let deleted_at = now();
        let result = PageVote::update_many()
            .col_expr(page_vote::Column::DeletedAt, Expr::value(Some(deleted_at)))
            .filter(
                Condition::all()
                    .add(page_vote::Column::PageVoteId.eq(vote.page_vote_id))
                    .add(page_vote::Column::DeletedAt.is_null())
                    .add(page_vote::Column::DisabledAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        match result.rows_affected {
            1 => {}
            _ => bail!(make_error()),
        }

        let model = PageVote::find_by_id(vote.page_vote_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(make_error)?;
        Ok(model)
    }

    pub async fn get_history(
        ctx: &ServiceContext<'_>,
        GetVoteHistory {
            kind,
            start_id,
            deleted,
            disabled,
            limit,
            offset,
            descending,
            site_id,
        }: GetVoteHistory,
        rating_system: Option<&str>,
    ) -> Result<Vec<PageVoteModel>> {
        let txn = ctx.transaction();
        let condition = Self::build_history_condition(
            kind,
            start_id,
            deleted,
            disabled,
            rating_system,
            site_id,
        );

        let order = if descending { Order::Desc } else { Order::Asc };
        let votes = PageVote::find()
            .filter(condition)
            .order_by(page_vote::Column::PageVoteId, order)
            .offset(offset)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(|| Self::build_history_error(kind, start_id, deleted, disabled))?;

        Ok(votes)
    }

    pub async fn count_history(
        ctx: &ServiceContext<'_>,
        CountVoteHistory {
            kind,
            start_id,
            deleted,
            disabled,
            site_id,
        }: CountVoteHistory,
        rating_system: Option<&str>,
    ) -> Result<u64> {
        let txn = ctx.transaction();
        let condition = Self::build_history_condition(
            kind,
            start_id,
            deleted,
            disabled,
            rating_system,
            site_id,
        );

        let vote_count = PageVote::find()
            .filter(condition)
            .count(txn)
            .await
            .or_raise(|| Self::build_history_error(kind, start_id, deleted, disabled))?;

        Ok(vote_count)
    }

    fn build_history_condition(
        kind: VoteHistoryKind,
        start_id: i64,
        deleted: Option<bool>,
        disabled: Option<bool>,
        rating_system: Option<&str>,
        site_id: Option<i64>,
    ) -> Condition {
        let kind_condition = match kind {
            VoteHistoryKind::Page(page_id) => page_vote::Column::PageId.eq(page_id),
            VoteHistoryKind::User(user_id) => page_vote::Column::UserId.eq(user_id),
        };

        let deleted_condition = match deleted {
            Some(true) => Some(page_vote::Column::DeletedAt.is_not_null()),
            Some(false) => Some(page_vote::Column::DeletedAt.is_null()),
            None => None,
        };

        let disabled_condition = match disabled {
            Some(true) => Some(page_vote::Column::DisabledAt.is_not_null()),
            Some(false) => Some(page_vote::Column::DisabledAt.is_null()),
            None => None,
        };

        let mut condition = Condition::all()
            .add(page_vote::Column::PageVoteId.gt(start_id))
            .add(kind_condition)
            .add_option(deleted_condition)
            .add_option(disabled_condition);
        if let Some(rating_system) = rating_system {
            condition = condition.add(page_vote::Column::RatingSystem.eq(rating_system));
        }
        if let Some(site_id) = site_id {
            condition = condition.add(
                page_vote::Column::PageId.in_subquery(
                    Query::select()
                        .column(page::Column::PageId)
                        .from(page::Entity)
                        .and_where(page::Column::SiteId.eq(site_id))
                        .and_where(page::Column::DeletedAt.is_null())
                        .to_owned(),
                ),
            );
        }
        condition
    }

    fn build_history_error(
        kind: VoteHistoryKind,
        start_id: i64,
        deleted: Option<bool>,
        disabled: Option<bool>,
    ) -> Error {
        let mut message = str!("failed to get vote history for ");

        match deleted {
            Some(true) => message.push_str("deleted "),
            Some(false) => message.push_str("current "),
            None => (),
        }

        match disabled {
            Some(true) => message.push_str("disabled "),
            Some(false) => message.push_str("enabled "),
            None => (),
        }

        match kind {
            VoteHistoryKind::Page(page_id) => {
                str_write!(&mut message, "votes on page ID {}", page_id)
            }
            VoteHistoryKind::User(user_id) => {
                str_write!(&mut message, "votes cast by user ID {}", user_id)
            }
        }

        str_write!(&mut message, ", starting at vote ID {}", start_id);

        Error::new(message, ErrorType::PageVote)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::settings::PageRatingVisibility;
    use time::Duration;

    #[test]
    fn normalize_vote_invalidation_reason_requires_non_blank_text() {
        assert!(normalize_vote_invalidation_reason("").is_err());
        assert!(normalize_vote_invalidation_reason("   \n\t ").is_err());
        assert_eq!(
            normalize_vote_invalidation_reason("  Brigading confirmed  ").unwrap(),
            "Brigading confirmed"
        );
        let exact = "x".repeat(MAXIMUM_VOTE_INVALIDATION_REASON_LENGTH);
        assert_eq!(normalize_vote_invalidation_reason(&exact).unwrap(), exact);
        let too_long = "x".repeat(MAXIMUM_VOTE_INVALIDATION_REASON_LENGTH + 1);
        assert!(normalize_vote_invalidation_reason(&too_long).is_err());
    }

    #[test]
    fn validate_batch_vote_window_rejects_inverted_bounds() {
        let t1 = now();
        let t2 = t1 + Duration::hours(1);
        assert!(validate_batch_vote_window(None, None).is_ok());
        assert!(validate_batch_vote_window(Some(t1), None).is_ok());
        assert!(validate_batch_vote_window(None, Some(t2)).is_ok());
        assert!(validate_batch_vote_window(Some(t1), Some(t1)).is_ok());
        assert!(validate_batch_vote_window(Some(t1), Some(t2)).is_ok());
        assert!(validate_batch_vote_window(Some(t2), Some(t1)).is_err());
    }

    #[test]
    fn hidden_individual_votes_blocks_ordinary_users_and_requires_official_capacity_for_mods()
     {
        assert!(
            VoteService::individual_votes_hidden_policy(
                false,
                PageRatingVisibility::Visible,
                false,
                false,
                false,
            )
            .is_ok()
        );
        assert!(
            VoteService::individual_votes_hidden_policy(
                true,
                PageRatingVisibility::Visible,
                true,
                false,
                false,
            )
            .is_ok()
        );
        assert!(
            VoteService::individual_votes_hidden_policy(
                true,
                PageRatingVisibility::Visible,
                false,
                false,
                false,
            )
            .is_err()
        );
        assert!(
            VoteService::individual_votes_hidden_policy(
                true,
                PageRatingVisibility::Visible,
                false,
                true,
                false,
            )
            .is_err()
        );
        assert!(
            VoteService::individual_votes_hidden_policy(
                true,
                PageRatingVisibility::Visible,
                false,
                true,
                true,
            )
            .is_ok()
        );
        assert!(
            VoteService::individual_votes_hidden_policy(
                false,
                PageRatingVisibility::Anonymous,
                false,
                true,
                true,
            )
            .is_err()
        );
    }

    #[test]
    fn hidden_vote_moderation_uses_the_page_bypass_lock_permission() {
        let permission = hidden_vote_moderator_permission();
        assert_eq!(permission.resource_type, Resource::Page);
        assert_eq!(permission.action, Action::BypassLock);
        assert!(Permission::new(Resource::PageLock, Action::Create).is_none());
    }

    #[tokio::test]
    async fn hidden_individual_votes_check_page_bypass_lock_for_non_site_editors() {
        use crate::models::site;
        use crate::services::context::RequestContext;
        use crate::services::context::test_database::TestDatabase;
        use crate::services::context::test_state::sample_site;

        let hidden_site = site::Model {
            hide_individual_votes: true,
            ..sample_site()
        };
        let request = RequestContext {
            user_id: Some(42),
            site_id: Some(1),
            ..Default::default()
        };

        let moderator = TestDatabase::new()
            .rows("FROM \"site\"", [hidden_site.clone()])
            .grants([(Resource::Page, Action::BypassLock)])
            .request(request.clone())
            .start()
            .await;
        VoteService::ensure_can_view_individual_votes(
            &moderator.ctx(),
            1,
            PageRatingVisibility::Visible,
            false,
            true,
        )
        .await
        .unwrap();

        let ordinary = TestDatabase::new()
            .rows("FROM \"site\"", [hidden_site])
            .grants([])
            .request(request)
            .start()
            .await;
        assert!(
            VoteService::ensure_can_view_individual_votes(
                &ordinary.ctx(),
                1,
                PageRatingVisibility::Visible,
                false,
                true,
            )
            .await
            .is_err()
        );
    }
}
