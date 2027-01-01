/*
 * endpoints/vote.rs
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

use super::prelude::*;
use crate::constants::SYSTEM_USER_ID;
use crate::models::page::Model as PageModel;
use crate::models::page_vote::Model as PageVoteModel;
use crate::services::AuditService;
use crate::services::MutationAuthorization;
use crate::services::audit::AuditEvent;
use crate::services::page::GetPageScoreOutput;
use crate::services::relation::{GetSiteMember, RelationService};
use crate::services::render::{LegacyActionDescriptor, RateActionRegistry};
use crate::services::settings::{
    PageRatingPermission, PageRatingSettings, PageRatingType,
};
use crate::services::vote::{
    BatchVoteAction, BatchVoteActionOutput, CountVoteHistory, CreateVote, GetVote,
    GetVoteHistory, VoteAction, VoteValue, normalize_vote_invalidation_reason,
};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::entity::prelude::TimeDateTimeWithTimeZone;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Deserialize)]
struct SetVoteInput {
    page_id: i64,
    value: VoteValue,
}

#[derive(Deserialize)]
struct RemoveVoteInput {
    page_id: i64,
}

#[derive(Deserialize)]
struct WikidotLegacyRateInput {
    page_id: i64,
    last_revision_id: i64,
    action_index: usize,
    action_fingerprint: String,
}

async fn page_rating_settings(
    ctx: &ServiceContext<'_>,
    page_id: i64,
) -> Result<(crate::models::page::Model, PageRatingSettings)> {
    let page = PageService::get_direct(ctx, page_id, false).await?;
    let settings = SettingsService::get_page_rating_settings(
        ctx,
        page.site_id,
        page.page_category_id,
    )
    .await?;
    Ok((page, settings))
}

async fn ensure_actor_can_rate(
    ctx: &ServiceContext<'_>,
    submitted_page_id: i64,
    value: Option<i16>,
) -> Result<(PageModel, GetVote, PageRatingSettings)> {
    let site_id = ctx.request().site_id().or_raise(|| {
        Error::new(
            "vote mutation requires a site request context",
            ErrorType::PermissionDenied,
        )
    })?;
    let page_reference = ctx.request().page_reference().or_raise(|| {
        Error::new(
            "vote mutation requires a page request context",
            ErrorType::PermissionDenied,
        )
    })?;
    let route_page = PageService::get(ctx, site_id, page_reference.clone())
        .await
        .or_raise(|| Error::new("failed to resolve vote target", ErrorType::PageVote))?;
    if route_page.page_id != submitted_page_id {
        return Err(Error::new(
            "vote target does not match the route page",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let page =
        PageService::get_direct_optional_for_update(ctx, route_page.page_id, false)
            .await?
            .ok_or_raise(|| {
                Error::new("vote target is not available", ErrorType::PermissionDenied)
            })?;

    let actor_user_id = MutationAuthorization::require_permission(
        ctx,
        site_id,
        Some(Reference::Id(page.page_id)),
        Permission {
            resource_type: Resource::Page,
            resource_category: Some(Reference::Id(page.page_category_id)),
            action: Action::View,
        },
        "vote on a page",
    )
    .await?;
    let settings = SettingsService::get_page_rating_settings(
        ctx,
        page.site_id,
        page.page_category_id,
    )
    .await?;
    if !settings.enabled {
        return Err(Error::new(
            "page rating is disabled for this category",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    if page.rating_disabled {
        return Err(Error::new(
            "page rating is disabled for this page",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let lock_bypass = PageLockService::can_user_bypass_lock(
        ctx,
        page.site_id,
        page.page_id,
        Some(page.page_category_id),
        actor_user_id,
    )
    .await?;
    let seeded_system_lock = if lock_bypass.lock_present {
        PageLockService::get_active_lock_for_page(ctx, page.page_id)
            .await?
            .is_some_and(|lock| {
                lock.user_id == SYSTEM_USER_ID
                    && PageLockService::is_seeded_system_page_slug(&page.slug)
            })
    } else {
        false
    };
    if lock_bypass.lock_present && !(lock_bypass.can_edit && seeded_system_lock) {
        return Err(Error::new(
            "page rating is unavailable while the page is locked",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    if settings.permission == PageRatingPermission::Members
        && RelationService::get_optional_site_member(
            ctx,
            GetSiteMember {
                site_id: page.site_id,
                user_id: actor_user_id,
            },
        )
        .await?
        .is_none()
    {
        return Err(Error::new(
            "site membership is required to rate this page",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    if let Some(value) = value
        && !rating_value_is_valid(settings.rating_type, value)
    {
        return Err(Error::new(
            "vote value is not valid for this category's rating type",
            ErrorType::BadRequest,
        )
        .into());
    }
    if let Some(value) = value {
        VoteService::enforce_self_vote_policy(
            ctx,
            page.site_id,
            page.page_id,
            actor_user_id,
            value,
            &settings.self_vote_blocked_values,
        )
        .await?;
    }
    let page_id = page.page_id;
    Ok((
        page,
        GetVote {
            page_id,
            user_id: actor_user_id,
        },
        settings,
    ))
}

fn rating_value_is_valid(rating_type: PageRatingType, value: i16) -> bool {
    match rating_type {
        PageRatingType::Plus => value == 1,
        PageRatingType::PlusMinus => matches!(value, -1 | 1),
        PageRatingType::Stars => (1..=5).contains(&value),
    }
}

fn defer_vote_page_refresh(ctx: &ServiceContext<'_>, page: &PageModel) -> Result<()> {
    VoteService::defer_page_refresh(ctx, page)
}

fn user_history_is_authorized(
    actor_user_id: Option<i64>,
    kind: crate::services::vote::VoteHistoryKind,
) -> bool {
    match kind {
        crate::services::vote::VoteHistoryKind::Page(_) => true,
        crate::services::vote::VoteHistoryKind::User(user_id) => {
            actor_user_id == Some(user_id)
        }
    }
}

fn exclude_retracted_page_votes(
    kind: crate::services::vote::VoteHistoryKind,
    deleted: &mut Option<bool>,
    disabled: &mut Option<bool>,
) {
    if matches!(kind, crate::services::vote::VoteHistoryKind::Page(_)) {
        *deleted = Some(false);
        *disabled = Some(false);
    }
}

pub async fn vote_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<PageVoteModel>> {
    let input: GetVote = parse!(params, PageVote);
    let page_id = input.page_id;
    let user_id = input.user_id;

    let (page, settings) = page_rating_settings(ctx, page_id).await?;
    VoteService::ensure_can_view_individual_votes(
        ctx,
        page.site_id,
        settings.visibility,
        ctx.request().user_id().ok() == Some(user_id),
        false,
    )
    .await?;

    VoteService::get_optional(ctx, input, settings.rating_type.vote_store_key())
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to get vote cast by user ID {} on page ID {}",
                    user_id, page_id,
                ),
                ErrorType::PageVote,
            )
        })
}

pub async fn vote_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<PageVoteModel>> {
    let SetVoteInput { page_id, value } = parse!(params, PageVote);
    let (page, input, settings) =
        ensure_actor_can_rate(ctx, page_id, Some(value)).await?;
    let GetVote { page_id, user_id } = input;

    info!("Casting vote cast by {} on page {}", user_id, page_id,);

    let vote = VoteService::add(
        ctx,
        CreateVote {
            page_id,
            user_id,
            value,
        },
        settings.rating_type.vote_store_key(),
    )
    .await
    .or_raise(|| {
        Error::new(
            format!(
                "failed to set vote on page ID {} from user ID {}",
                page_id, user_id,
            ),
            ErrorType::PageVote,
        )
    })?;
    if vote.is_some() {
        defer_vote_page_refresh(ctx, &page)?;
    }
    Ok(vote)
}

pub async fn vote_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageVoteModel> {
    let RemoveVoteInput { page_id } = parse!(params, PageVote);
    let (page, input, settings) = ensure_actor_can_rate(ctx, page_id, None).await?;
    let GetVote { page_id, user_id } = input;

    info!("Removing vote cast by {} on page {}", user_id, page_id,);

    let vote = VoteService::remove(ctx, input, settings.rating_type.vote_store_key())
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to remove vote on page ID {} from user ID {}",
                    page_id, user_id,
                ),
                ErrorType::PageVote,
            )
        })?;
    defer_vote_page_refresh(ctx, &page)?;
    Ok(vote)
}

fn resolve_legacy_rate_action(
    source: &str,
    rating_type: PageRatingType,
    input: &WikidotLegacyRateInput,
) -> Option<LegacyActionDescriptor> {
    let registry = RateActionRegistry::from_authored_wikidot_source(source, rating_type);
    registry
        .resolve(input.action_index, &input.action_fingerprint)
        .cloned()
}

pub async fn wikidot_legacy_rate(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<GetPageScoreOutput> {
    let input: WikidotLegacyRateInput = parse!(params, PageVote);
    let (page, vote_key, settings) =
        ensure_actor_can_rate(ctx, input.page_id, None).await?;
    if page.latest_revision_id != Some(input.last_revision_id) {
        return Err(Error::new(
            "Rate action does not match the current page revision",
            ErrorType::NotLatestRevisionId,
        )
        .into());
    }
    let revision = PageRevisionService::get_latest(ctx, page.site_id, page.page_id)
        .await
        .or_raise(|| Error::new("failed to load Rate source", ErrorType::PageVote))?;
    if revision.revision_id != input.last_revision_id {
        return Err(Error::new(
            "Rate action does not match the current page revision",
            ErrorType::NotLatestRevisionId,
        )
        .into());
    }
    let source = TextService::get(ctx, &revision.wikitext_hash)
        .await
        .or_raise(|| Error::new("failed to load Rate source", ErrorType::PageVote))?;
    let descriptor = resolve_legacy_rate_action(&source, settings.rating_type, &input)
        .ok_or_raise(|| {
            Error::new(
                "Rate action does not match the current page revision",
                ErrorType::PermissionDenied,
            )
        })?;

    let rating_system = settings.rating_type.vote_store_key();
    let (changed, viewer_has_voted) = match descriptor {
        LegacyActionDescriptor::Rate(value) => {
            VoteService::enforce_self_vote_policy(
                ctx,
                page.site_id,
                page.page_id,
                vote_key.user_id,
                value,
                &settings.self_vote_blocked_values,
            )
            .await?;
            let inserted = VoteService::add(
                ctx,
                CreateVote {
                    page_id: vote_key.page_id,
                    user_id: vote_key.user_id,
                    value,
                },
                rating_system,
            )
            .await?
            .is_some();
            (inserted, true)
        }
        LegacyActionDescriptor::CancelRate => {
            if VoteService::get_optional(ctx, vote_key, rating_system)
                .await?
                .is_some()
            {
                VoteService::remove(ctx, vote_key, rating_system).await?;
                (true, false)
            } else {
                (false, false)
            }
        }
        _ => {
            return Err(Error::new(
                "unsupported Rate action descriptor",
                ErrorType::PermissionDenied,
            )
            .into());
        }
    };
    if changed {
        defer_vote_page_refresh(ctx, &page)?;
    }
    let reported = ScoreService::reported_score(ctx, page.page_id).await?;
    let hide_score_hint = crate::services::vote::should_hide_score_before_vote(
        settings.hide_score_before_vote,
        viewer_has_voted,
    );
    Ok(GetPageScoreOutput {
        page_id: page.page_id,
        score: reported.score,
        score_hidden: reported.score_hidden,
        score_hidden_until: reported.score_hidden_until,
        hide_score_hint,
    })
}

pub async fn vote_action(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageVoteModel> {
    let VoteAction {
        page_id,
        user_id,
        enable,
        acting_user_id,
        reason,
        ip_address,
    } = parse!(params, PageVote);
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "moderate a page vote")?;
    if acting_user_id != actor_user_id {
        return Err(Error::new(
            "request actor does not match the page vote moderator attribution",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let normalized_reason = normalize_vote_invalidation_reason(&reason)?;

    let key = GetVote { page_id, user_id };
    let (page, settings) = page_rating_settings(ctx, page_id).await?;
    let rating_system = settings.rating_type.vote_store_key();
    let current = VoteService::get(ctx, key, rating_system).await?;
    let changed = if enable {
        current.disabled_at.is_some()
    } else {
        current.disabled_at.is_none()
    };
    if !changed {
        return Ok(current);
    }
    let vote = VoteService::action(
        ctx,
        key,
        rating_system,
        enable,
        acting_user_id,
        &normalized_reason,
    )
        .await
        .or_raise(|| Error::new(
            format!(
                "failed to {} vote on page ID {} for user ID {} (performed by user ID {})",
                if enable { "enable" } else { "disable" },
                page_id,
                user_id,
                acting_user_id,
            ),
            ErrorType::PageVote,
        )
    )?;
    AuditService::log(
        ctx,
        ip_address.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        AuditEvent::PageVoteAction {
            acting_user_id,
            target_user_id: user_id,
            site_id: page.site_id,
            page_id: page.page_id,
            enable,
            reason: &normalized_reason,
        },
    )
    .await
    .or_raise(|| Error::new("failed to audit page vote action", ErrorType::PageVote))?;
    defer_vote_page_refresh(ctx, &page)?;
    Ok(vote)
}

pub async fn vote_batch_action(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<BatchVoteActionOutput> {
    let input: BatchVoteAction = parse!(params, PageVote);
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "batch moderate a user's page votes",
    )?;
    if input.acting_user_id != actor_user_id {
        return Err(Error::new(
            "request actor does not match the batch vote moderator attribution",
            ErrorType::PermissionDenied,
        )
        .into());
    }

    VoteService::batch_action_user_votes(ctx, input).await
}

pub async fn vote_list_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageVoteModel>> {
    let mut input: GetVoteHistory = parse!(params);
    exclude_retracted_page_votes(input.kind, &mut input.deleted, &mut input.disabled);
    if !user_history_is_authorized(ctx.request().user_id().ok(), input.kind) {
        return Err(Error::new(
            "a user's page-rating history is private",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let rating_system =
        if let crate::services::vote::VoteHistoryKind::Page(page_id) = input.kind {
            let (page, settings) = page_rating_settings(ctx, page_id).await?;
            VoteService::ensure_can_view_individual_votes(
                ctx,
                page.site_id,
                settings.visibility,
                false,
                false,
            )
            .await?;
            Some(settings.rating_type.vote_store_key())
        } else {
            None
        };

    VoteService::get_history(ctx, input, rating_system)
        .await
        .or_raise(|| Error::new("failed to list votes", ErrorType::PageVote))
}

pub async fn vote_list_count(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<u64> {
    let mut input: CountVoteHistory = parse!(params);
    exclude_retracted_page_votes(input.kind, &mut input.deleted, &mut input.disabled);
    if !user_history_is_authorized(ctx.request().user_id().ok(), input.kind) {
        return Err(Error::new(
            "a user's page-rating history is private",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let rating_system =
        if let crate::services::vote::VoteHistoryKind::Page(page_id) = input.kind {
            let (_, settings) = page_rating_settings(ctx, page_id).await?;
            Some(settings.rating_type.vote_store_key())
        } else {
            None
        };

    VoteService::count_history(ctx, input, rating_system)
        .await
        .or_raise(|| Error::new("failed to get vote count", ErrorType::PageVote))
}

const USER_VOTE_HISTORY_DEFAULT_LIMIT: u64 = 50;
const USER_VOTE_HISTORY_MAX_LIMIT: u64 = 100;

fn default_user_vote_history_limit() -> u64 {
    USER_VOTE_HISTORY_DEFAULT_LIMIT
}

#[derive(Deserialize)]
struct GetUserVoteHistoryInput {
    site_id: i64,
    user_id: i64,
    #[serde(default)]
    offset: u64,
    #[serde(default = "default_user_vote_history_limit")]
    limit: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct UserVoteHistoryEntry {
    pub page_vote_id: i64,
    pub page_id: i64,
    pub page_slug: String,
    pub page_title: String,
    pub rating_system: String,
    pub value: VoteValue,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Clone, Debug, Serialize)]
pub struct UserVoteHistoryOutput {
    pub votes: Vec<UserVoteHistoryEntry>,
    pub total: u64,
}

pub async fn vote_list_user(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserVoteHistoryOutput> {
    let GetUserVoteHistoryInput {
        site_id,
        user_id,
        offset,
        limit,
    } = parse!(params, PageVote);
    let kind = crate::services::vote::VoteHistoryKind::User(user_id);
    if !user_history_is_authorized(ctx.request().user_id().ok(), kind) {
        return Err(Error::new(
            "a user's page-rating history is private",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let limit = limit.clamp(1, USER_VOTE_HISTORY_MAX_LIMIT);
    let make_error = || Error::new("failed to list a user's votes", ErrorType::PageVote);

    let votes = VoteService::get_history(
        ctx,
        GetVoteHistory {
            kind,
            start_id: 0,
            deleted: Some(false),
            disabled: Some(false),
            limit,
            offset,
            descending: true,
            site_id: Some(site_id),
        },
        None,
    )
    .await
    .or_raise(make_error)?;
    let total = VoteService::count_history(
        ctx,
        CountVoteHistory {
            kind,
            start_id: 0,
            deleted: Some(false),
            disabled: Some(false),
            site_id: Some(site_id),
        },
        None,
    )
    .await
    .or_raise(make_error)?;

    if votes.is_empty() {
        return Ok(UserVoteHistoryOutput {
            votes: Vec::new(),
            total,
        });
    }

    let references = votes
        .iter()
        .map(|vote| Reference::Id(vote.page_id))
        .collect::<Vec<_>>();
    let page_ids = votes.iter().map(|vote| vote.page_id).collect::<Vec<_>>();
    let pages = PageService::get_pages(ctx, site_id, &references)
        .await
        .or_raise(make_error)?;
    let mut titles =
        PageRevisionService::get_latest_title_and_wikitext_batch(ctx, site_id, &page_ids)
            .await
            .or_raise(make_error)?;
    let mut pages_by_id = pages
        .into_iter()
        .map(|page| (page.page_id, page))
        .collect::<HashMap<_, _>>();
    let mut output = Vec::with_capacity(votes.len());
    for vote in votes {
        let page = pages_by_id.remove(&vote.page_id).ok_or_raise(make_error)?;
        let page_title = titles
            .remove(&vote.page_id)
            .flatten()
            .map(|(title, _)| title)
            .unwrap_or_else(|| page.slug.clone());
        output.push(UserVoteHistoryEntry {
            page_vote_id: vote.page_vote_id,
            page_id: vote.page_id,
            page_slug: page.slug,
            page_title,
            rating_system: vote.rating_system,
            value: vote.value,
            created_at: vote.created_at,
        });
    }

    Ok(UserVoteHistoryOutput {
        votes: output,
        total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::RateBrowserAction;

    fn fingerprint(action: &RateBrowserAction) -> &str {
        match action {
            RateBrowserAction::Rate { fingerprint, .. }
            | RateBrowserAction::RateCancel { fingerprint, .. } => fingerprint,
        }
    }

    #[test]
    fn rating_types_accept_only_their_live_wikidot_value_ranges() {
        assert!(rating_value_is_valid(PageRatingType::Plus, 1));
        assert!(!rating_value_is_valid(PageRatingType::Plus, -1));
        assert!(rating_value_is_valid(PageRatingType::PlusMinus, -1));
        assert!(rating_value_is_valid(PageRatingType::PlusMinus, 1));
        assert!(!rating_value_is_valid(PageRatingType::PlusMinus, 0));
        for value in 1..=5 {
            assert!(rating_value_is_valid(PageRatingType::Stars, value));
        }
        assert!(!rating_value_is_valid(PageRatingType::Stars, 0));
        assert!(!rating_value_is_valid(PageRatingType::Stars, 6));
    }

    #[test]
    fn legacy_rate_actions_reconcile_authored_source_and_fingerprints() {
        let source = "[[include page-with-rate]]\n[[module Rate]]\n";
        let html = concat!(
            r#"<div class="page-rate-widget-box">"#,
            r#"<a class="rateup btn btn-default" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)">+</a>"#,
            r#"<a class="ratedown btn btn-default" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, -1)">-</a>"#,
            r#"<a class="cancel btn btn-default" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)">x</a>"#,
            "</div>",
        );
        let browser = RateActionRegistry::from_authored_wikidot_source(
            source,
            PageRatingType::PlusMinus,
        )
        .browser_registry_for_wikidot_html(html, 7, 42, 91, None)
        .expect("the authored widget and its HTML should reconcile");
        let actions = browser.actions();
        assert_eq!(actions.len(), 3);
        for (index, expected) in [
            LegacyActionDescriptor::Rate(1),
            LegacyActionDescriptor::Rate(-1),
            LegacyActionDescriptor::CancelRate,
        ]
        .into_iter()
        .enumerate()
        {
            let input = WikidotLegacyRateInput {
                page_id: 42,
                last_revision_id: 91,
                action_index: index,
                action_fingerprint: fingerprint(&actions[index]).to_owned(),
            };
            assert_eq!(
                resolve_legacy_rate_action(source, PageRatingType::PlusMinus, &input),
                Some(expected),
            );
        }
        let mut forged = WikidotLegacyRateInput {
            page_id: 42,
            last_revision_id: 91,
            action_index: 0,
            action_fingerprint: "00000000000000000000000000000000".to_owned(),
        };
        assert_eq!(
            resolve_legacy_rate_action(source, PageRatingType::PlusMinus, &forged),
            None,
        );
        forged.action_fingerprint = fingerprint(&actions[0]).to_owned();
        forged.action_index = 3;
        assert_eq!(
            resolve_legacy_rate_action(source, PageRatingType::PlusMinus, &forged),
            None,
        );
        assert_eq!(
            resolve_legacy_rate_action(
                "[[include page-with-rate]]\n",
                PageRatingType::PlusMinus,
                &WikidotLegacyRateInput {
                    page_id: 42,
                    last_revision_id: 91,
                    action_index: 0,
                    action_fingerprint: forged.action_fingerprint.clone(),
                },
            ),
            None,
        );
    }

    #[test]
    fn user_rating_histories_are_visible_only_to_the_same_actor() {
        use crate::services::vote::VoteHistoryKind;

        assert!(user_history_is_authorized(
            Some(42),
            VoteHistoryKind::User(42)
        ));
        assert!(!user_history_is_authorized(
            Some(43),
            VoteHistoryKind::User(42)
        ));
        assert!(!user_history_is_authorized(None, VoteHistoryKind::User(42)));
        assert!(user_history_is_authorized(None, VoteHistoryKind::Page(42)));
    }

    #[test]
    fn page_vote_history_always_excludes_retracted_votes() {
        use crate::services::vote::VoteHistoryKind;

        for (deleted, disabled) in [
            (None, None),
            (Some(true), Some(true)),
            (Some(true), None),
            (None, Some(false)),
        ] {
            let (mut deleted, mut disabled) = (deleted, disabled);
            exclude_retracted_page_votes(
                VoteHistoryKind::Page(42),
                &mut deleted,
                &mut disabled,
            );
            assert_eq!(deleted, Some(false));
            assert_eq!(disabled, Some(false));
        }

        let (mut deleted, mut disabled) = (Some(true), None);
        exclude_retracted_page_votes(
            VoteHistoryKind::User(42),
            &mut deleted,
            &mut disabled,
        );
        assert_eq!(deleted, Some(true));
        assert_eq!(disabled, None);
    }
}
