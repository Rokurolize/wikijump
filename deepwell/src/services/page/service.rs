/*
 * services/page/service.rs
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

use super::fragments::{
    collect_active_fragment_children, fragment_cascade_delete_comment,
    resolve_fragment_cascade,
};
use super::policy::{
    CheckDuplicateTitles, DuplicateTitleCheckOutput, DuplicateTitleMatch,
    MatchedTitleField, check_new_category_creation_allowed,
    classify_duplicate_title_matches, collect_normalized_proposed_titles,
    deletion_message_recipients, format_deletion_message_subject,
    format_deletion_message_wikitext, validate_deletion_message,
};
use super::structs::{
    CreatePage, CreatePageOutput, DeletePage, DeletePageOutput, EditPage, EditPageBody,
    EditPageLease, EditPageOutput, GetPageBotAccess, GetPageBotAccessOutput,
    GetPageLengthExtension, GetPageLicense, GetPageLicenseOutput, ListUserPageHistory,
    MovePage, MovePageOutput, PageLengthExtensionOutput, PageLifecycleIdentity,
    RestorePage, RestorePageOutput, RollbackPage, SetPageBotAccess, SetPageLayout,
    SetPageLengthExtension, SetPageLicense, SetPageRatingDisabled, SetPageRestrictions,
    SetPageTheme, SetPageVisibilityPolicy, UndoPage, UserPageHistoryEntry,
    UserPageHistoryOutput,
};
use crate::error::prelude::{Error, ErrorType, ExnError, OptionExt, Result, ResultExt};
use crate::license::validate_wikidot_license_override;
use crate::models::page::{self, Entity as Page, Model as PageModel};
use crate::models::page_category::Model as PageCategoryModel;
use crate::models::page_revision::{
    self as page_revision, Entity as PageRevision, Model as PageRevisionModel,
};
use crate::services::RevertMonitorService;
use crate::services::audit::{
    AuditEvent, AuditService, ObjectScope, PageEditDenialCause, PageThemeFields,
};
use crate::services::file::{ImageSizeLimits, enforce_embedded_image_limits};
use crate::services::filter::{FilterClass, FilterType};
use crate::services::message::{CreateMessageDraft, SendMessageDraft};
use crate::services::moderation_review::ModerationReviewService;
use crate::services::page_edit_lock;
use crate::services::page_move_history::RecordPageMove;
use crate::services::page_revision::{
    CreateFirstPageRevision, CreateFirstPageRevisionOutput, CreatePageRevision,
    CreatePageRevisionBody, CreatePageRevisionOutput, CreateResurrectionPageRevision,
    CreateTombstonePageRevision, GetPageRevision, RerenderType,
};
use crate::services::permission::{PermissionService, PermissionTarget};
use crate::services::render::{ContentLintDiagnostic, lint_wikitext};
use crate::services::vandalism::{ScorePageEdit, VandalismScoringService};
use crate::services::view::{
    CategoryRedirectPolicy, RedirectPolicy, RedirectPolicyDecision,
    evaluate_redirect_policy, inspect_redirect_module,
};
use crate::services::{
    CategoryService, ContentRuleService, FilterService, MessageService, OutdateService,
    PageEditLockService, PageHoldService, PageLockService, PageMoveHistoryService,
    PageRevisionService, ParentService, ServiceContext, SiteService, SlugRuleService,
    TextBlockService, TextService,
};
use crate::types::Maybe;
use crate::types::{
    Action, BotAccessPolicy, PageEditLockMode, PageId, PageMilestoneSort, PageOrder,
    PageRevisionChange, PageRevisionType, Reference, RerenderDepth,
};
use crate::utils::now;
use crate::utils::{get_category_name, is_url_slug, trim_default};
use exn::Frame;
use pastey::paste;
use ref_map::OptionRefMap;
use sea_orm::ActiveValue;
use sea_orm::query::Order;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait,
    FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Set, SqlErr,
    Statement, Value,
};
use sea_query::{Expr, NullOrdering};
use std::net::IpAddr;
use time::OffsetDateTime;
use wikidot_normalize::normalize;

/// Largest accepted page source, in characters (Unicode scalar values).
///
/// Wikidot rejects page saves whose source is longer than this. The bound
/// was measured empirically on a Wikidot sandbox (2026-10-24, via the same
/// save path the editor uses): a source of 200,001 characters saves and
/// round-trips exactly, while 200,002 characters is rejected, for ASCII
/// and multibyte sources alike (so the unit is characters, not bytes).
/// Large real pages corroborate it: every sampled page over 190,000
/// characters on scp-wiki / scp-jp sits just below the bound (the largest
/// found was 199,898 characters).
pub const MAX_PAGE_SOURCE_LENGTH: usize = 200_001;

/// Hard platform safety ceiling for moderator-approved page length extensions.
pub const MAX_EXTENDED_PAGE_SOURCE_LENGTH: usize = 2_000_000;

pub fn effective_max_page_source_length(
    max_source_length_override: Option<i32>,
) -> usize {
    match max_source_length_override {
        Some(limit) if limit > 0 => (limit as usize)
            .clamp(MAX_PAGE_SOURCE_LENGTH, MAX_EXTENDED_PAGE_SOURCE_LENGTH),
        _ => MAX_PAGE_SOURCE_LENGTH,
    }
}

pub fn validate_page_length_extension(
    max_source_length_override: Option<i32>,
) -> Result<Option<i32>> {
    let Some(limit) = max_source_length_override else {
        return Ok(None);
    };
    if limit <= 0 {
        return Err(Error::new(
            "page length extension must be a positive character limit",
            ErrorType::Page,
        )
        .into());
    }
    let limit_usize = limit as usize;
    if !(MAX_PAGE_SOURCE_LENGTH..=MAX_EXTENDED_PAGE_SOURCE_LENGTH).contains(&limit_usize)
    {
        return Err(Error::new(
            format!(
                "page length extension {limit_usize} must be between {MAX_PAGE_SOURCE_LENGTH} and {MAX_EXTENDED_PAGE_SOURCE_LENGTH} characters"
            ),
            ErrorType::Page,
        )
        .into());
    }
    Ok(Some(limit))
}

pub fn check_page_source_length_with_limit(
    wikitext: &str,
    max_length: usize,
) -> Result<()> {
    let length = wikitext.chars().count();
    if length > max_length {
        return Err(Error::new(
            format!(
                "page source is {length} characters, which exceeds the maximum of {max_length} characters"
            ),
            ErrorType::Page,
        )
        .into());
    }
    Ok(())
}

fn check_page_source_length(wikitext: &str) -> Result<()> {
    check_page_source_length_with_limit(wikitext, MAX_PAGE_SOURCE_LENGTH)
}

#[derive(Debug)]
pub struct PageService;

pub(in crate::services) fn foreign_snapshot_exclusion_sql(
    page_id_ref: &str,
    site_id: i64,
) -> String {
    let id = site_id.to_string();
    foreign_snapshot_predicate(page_id_ref, &id, &id)
}

pub(in crate::services) fn exclude_foreign_snapshots(
    site_id: i64,
) -> sea_query::SimpleExpr {
    Expr::cust_with_values(
        foreign_snapshot_predicate("page.page_id", "$1", "$2"),
        [site_id, site_id],
    )
}

fn foreign_snapshot_predicate(
    page_id_ref: &str,
    site_id: &str,
    branch_site_id: &str,
) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM wikidot_page_snapshot snapshot \
         WHERE snapshot.page_id = {page_id_ref} \
         AND snapshot.source_site NOT IN (SELECT slug FROM \"site\" WHERE site_id = {site_id}) \
         AND snapshot.source_site NOT IN (SELECT DISTINCT source_branch FROM wikidot_corpus_import_run WHERE site_id = {branch_site_id}))"
    )
}

impl PageService {
    async fn log_edit_denial(
        ctx: &ServiceContext<'_>,
        ip_address: IpAddr,
        user_id: i64,
        site_id: i64,
        page_id: i64,
        cause: PageEditDenialCause,
    ) {
        if let Err(audit_error) = AuditService::log_durable_page_edit_denial(
            ctx,
            ip_address,
            Some(user_id),
            site_id,
            page_id,
            "edit",
            cause,
        )
        .await
        {
            error!("failed to durably record page edit denial: {audit_error}");
        }
    }

    pub async fn get_lifecycle_identity(
        ctx: &ServiceContext<'_>,
        page: &PageModel,
    ) -> Result<PageLifecycleIdentity> {
        #[derive(FromQueryResult)]
        struct LifecycleIdentityRow {
            created_by: Option<String>,
            updated_by: Option<String>,
        }

        let make_error =
            || Error::new("failed to resolve page lifecycle identity", ErrorType::Page);
        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            r#"
SELECT
    CASE
        WHEN creator_revision.from_wikidot THEN
            NULLIF(BTRIM(snapshot.created_by_name), '')
        WHEN creator_user.user_id IS NOT NULL THEN
            CASE WHEN creator_user.deleted_at IS NULL
                 THEN NULLIF(BTRIM(creator_user.name), '')
                 ELSE NULL
            END
        WHEN creator_wikidot_user.user_id IS NOT NULL THEN
            CASE WHEN creator_wikidot_user.is_deleted = FALSE
                 THEN NULLIF(BTRIM(creator_wikidot_user.name), '')
                 ELSE NULL
            END
        ELSE NULL
    END AS created_by,
    CASE
        WHEN current_revision.from_wikidot THEN
            NULLIF(BTRIM(snapshot.updated_by_name), '')
        WHEN updater_user.user_id IS NOT NULL THEN
            CASE WHEN updater_user.deleted_at IS NULL
                 THEN NULLIF(BTRIM(updater_user.name), '')
                 ELSE NULL
            END
        WHEN updater_wikidot_user.user_id IS NOT NULL THEN
            CASE WHEN updater_wikidot_user.is_deleted = FALSE
                 THEN NULLIF(BTRIM(updater_wikidot_user.name), '')
                 ELSE NULL
            END
        ELSE NULL
    END AS updated_by
FROM page
LEFT JOIN LATERAL (
    SELECT revision.from_wikidot, revision.user_id
    FROM page_revision revision
    WHERE revision.site_id = page.site_id
      AND revision.page_id = page.page_id
    ORDER BY revision.revision_number ASC, revision.revision_id ASC
    LIMIT 1
) creator_revision ON TRUE
LEFT JOIN page_revision current_revision
  ON current_revision.revision_id = page.latest_revision_id
 AND current_revision.site_id = page.site_id
 AND current_revision.page_id = page.page_id
LEFT JOIN wikidot_page_snapshot snapshot ON snapshot.page_id = page.page_id
LEFT JOIN "user" creator_user
  ON creator_user.user_id = creator_revision.user_id
LEFT JOIN wikidot_user creator_wikidot_user
  ON creator_wikidot_user.user_id::bigint = creator_revision.user_id
LEFT JOIN "user" updater_user
  ON updater_user.user_id = current_revision.user_id
LEFT JOIN wikidot_user updater_wikidot_user
  ON updater_wikidot_user.user_id::bigint = current_revision.user_id
WHERE page.site_id = $1
  AND page.page_id = $2
  AND page.deleted_at IS NULL
"#,
            [Value::from(page.site_id), Value::from(page.page_id)],
        );

        let row = LifecycleIdentityRow::find_by_statement(statement)
            .one(txn)
            .await
            .or_raise(make_error)?;
        Ok(match row {
            Some(row) => PageLifecycleIdentity {
                created_by: row.created_by,
                updated_by: row.updated_by,
            },
            None => PageLifecycleIdentity {
                created_by: None,
                updated_by: None,
            },
        })
    }

    /// Reject a URL pasted into a page slug field, which normalization would
    /// otherwise rewrite into an unrelated page name.
    pub(crate) fn check_slug_is_not_url(slug: &str) -> Result<()> {
        if is_url_slug(slug) {
            bail!(Error::new(
                format!("cannot use a URL as a page slug: '{}'", slug.trim()),
                ErrorType::PageSlugIsUrl,
            ));
        }

        Ok(())
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        CreatePage {
            site_id,
            wikitext,
            title,
            alt_title,
            secondary_title,
            tags,
            mut slug,
            layout,
            revision_comments: comments,
            user_id,
            bypass_filter,
            confirm_redirect,
            ip_address,
        }: CreatePage,
    ) -> Result<CreatePageOutput> {
        check_page_source_length(&wikitext)?;
        Self::check_slug_is_not_url(&slug)?;
        if wikitext.trim().is_empty() {
            let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
            if site.deny_empty_pages {
                validate_empty_page_policy(&wikitext, true, false, false, false)?;
            }
        }
        let scored_wikitext = wikitext.clone();

        let txn = ctx.transaction();

        normalize(&mut slug);

        let requested_slug = slug.clone();
        let make_error = || {
            Error::new(
                format!(
                    "failed to create page '{}' in site ID {}, performed by user ID {}",
                    requested_slug, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let filter_flags = Self::run_filter(
            ctx,
            site_id,
            None,
            Some(&wikitext),
            Some(&title),
            alt_title.as_ref(),
            ip_address,
            bypass_filter,
        )
        .await
        .or_raise(make_error)?;

        if !tags.is_empty() {
            crate::services::TagService::enforce_for_page_actor(
                ctx,
                site_id,
                user_id,
                &[],
                &tags,
            )
            .await
            .or_raise(make_error)?;
        }

        let category_slug = str!(get_category_name(&slug));
        Self::ensure_category_creation_allowed(ctx, site_id, &category_slug, user_id)
            .await
            .or_raise(make_error)?;
        let category = CategoryService::get_or_create(ctx, site_id, &category_slug)
            .await
            .or_raise(make_error)?;
        let category = CategoryService::get_for_update(
            ctx,
            site_id,
            Reference::Id(category.category_id),
        )
        .await
        .or_raise(make_error)?;
        let category_id = category.category_id;
        let category_redirect_policy = CategoryRedirectPolicy {
            policy: RedirectPolicy::from_db(&category.redirect_policy),
            redirect_allowed_role_ids: category.redirect_allowed_role_ids.clone(),
            offsite_redirect_allowed_role_ids: category
                .offsite_redirect_allowed_role_ids
                .clone(),
            require_redirect_confirmation: category.require_redirect_confirmation,
        };
        if category.autonumber_enabled {
            slug = if category.slug == "_default" {
                category.autonumber_next.to_string()
            } else {
                format!("{}:{}", category.slug, category.autonumber_next)
            };
            Self::check_conflicts(ctx, site_id, &slug, "create")
                .await
                .or_raise(make_error)?;
            let next = category.autonumber_next.checked_add(1).ok_or_else(|| {
                Error::new("page autonumber allocator exhausted", ErrorType::Page)
            })?;
            let mut category = category.into_active_model();
            category.autonumber_next = Set(next);
            category.update(txn).await.or_raise(make_error)?;
            ctx.invalidate_category_read_cache(site_id);
        } else {
            Self::check_conflicts(ctx, site_id, &slug, "create")
                .await
                .or_raise(make_error)?;
        }

        SlugRuleService::check_creation_allowed(ctx, site_id, &slug, user_id)
            .await
            .or_raise(make_error)?;

        ContentRuleService::check_content_allowed(
            ctx,
            site_id,
            &slug,
            &category_slug,
            &wikitext,
            user_id,
        )
        .await
        .or_raise(make_error)?;

        let site_domains = Self::enforce_page_image_and_redirect_policies(
            ctx,
            site_id,
            &category_redirect_policy,
            &slug,
            &wikitext,
            user_id,
            bypass_filter,
            confirm_redirect,
        )
        .await
        .or_raise(make_error)?;

        let model = page::ActiveModel {
            site_id: Set(site_id),
            page_category_id: Set(category_id),
            slug: Set(slug.clone()),
            ..Default::default()
        };
        let PageModel { page_id, .. } = model.insert(txn).await.or_raise(make_error)?;
        let revision_input = CreateFirstPageRevision {
            user_id,
            comments,
            wikitext,
            title,
            alt_title,
            secondary_title,
            tags,
            slug: slug.clone(),
            layout,
        };

        let CreateFirstPageRevisionOutput {
            revision_id,
            parser_errors,
            followups,
        } = PageRevisionService::create_first(
            ctx,
            PageId {
                site_id,
                category_id,
                page_id,
            },
            revision_input,
        )
        .await
        .or_raise(make_error)?;

        let model = page::ActiveModel {
            page_id: Set(page_id),
            latest_revision_id: Set(Some(revision_id)),
            ..Default::default()
        };
        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);
        PageRevisionService::apply_first_followups(
            ctx,
            PageId {
                site_id,
                category_id,
                page_id,
            },
            followups,
        )
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageCreate {
                site_id,
                page_id,
                user_id,
                revision_id,
                category_id,
            },
        )
        .await
        .or_raise(make_error)?;

        let tiered_flag_count = filter_flags.len();
        let content_flags = ModerationReviewService::commit_filter_flags(
            ctx,
            filter_flags,
            Some(site_id),
            "page",
            &page_id.to_string(),
            ip_address,
        )
        .await
        .or_raise(make_error)?;

        VandalismScoringService::score_and_flag(
            ctx,
            ScorePageEdit {
                site_id,
                page_id,
                revision_id,
                actor_user_id: user_id,
                event_type: "create",
                wikitext: &scored_wikitext,
                previous_wikitext: None,
                tiered_flag_count,
                ip_address,
            },
        )
        .await
        .or_raise(make_error)?;

        if PageLockService::is_seeded_system_page_slug(&slug) {
            PageLockService::create_seeded_lock(ctx, site_id, page_id, ip_address)
                .await
                .or_raise(make_error)?;
        }

        let lint_diagnostics =
            lint_wikitext(&scored_wikitext, &site_domains, &parser_errors);

        Ok(CreatePageOutput {
            site_id,
            page_id,
            slug,
            revision_id,
            parser_errors,
            content_flags,
            lint_diagnostics,
        })
    }

    pub async fn edit(
        ctx: &ServiceContext<'_>,
        EditPage {
            site_id,
            page: reference,
            last_revision_id,
            revision_comments: comments,
            user_id,
            body:
                EditPageBody {
                    wikitext,
                    title,
                    alt_title,
                    secondary_title,
                    tags,
                },
            ip_address,
            bypass_filter,
            confirm_redirect,
            lease,
            system_writer,
        }: EditPage<'_>,
    ) -> Result<Option<EditPageOutput>> {
        if let Some(wikitext) = wikitext.to_option()
            && wikitext.trim().is_empty()
        {
            let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
            if site.deny_empty_pages {
                validate_empty_page_policy(wikitext, true, false, true, false)?;
            }
        }

        if let Some(lease) = lease {
            return Self::edit_with_lease(
                ctx,
                EditPage {
                    site_id,
                    page: reference,
                    last_revision_id,
                    revision_comments: comments,
                    user_id,
                    body: EditPageBody {
                        wikitext,
                        title,
                        alt_title,
                        secondary_title,
                        tags,
                    },
                    ip_address,
                    bypass_filter,
                    confirm_redirect,
                    lease: Some(lease),
                    system_writer,
                },
            )
            .await;
        }

        let txn = ctx.transaction();

        let page = Self::get(ctx, site_id, reference)
            .await
            .or_raise(|| Error::new("failed to edit page", ErrorType::Page))?;
        let PageModel {
            page_id,
            page_category_id: category_id,
            latest_revision_id,
            max_source_length_override,
            ..
        } = page;
        let slug = page.slug.clone();

        if let Some(wikitext) = wikitext.to_option() {
            check_page_source_length_with_limit(
                wikitext,
                effective_max_page_source_length(max_source_length_override),
            )?;
        }

        let id = PageId {
            site_id,
            category_id,
            page_id,
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to edit page '{}' (ID {}) in site ID {}, performed by user ID {}",
                    slug, page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let lock_result =
            PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await;
        if let Err(error) = &lock_result
            && crate::error::exn_any_error(error, |error| {
                matches!(error.error_type, ErrorType::PermissionDenied)
            })
        {
            Self::log_edit_denial(
                ctx,
                ip_address,
                user_id,
                site_id,
                page_id,
                PageEditDenialCause::PageLock,
            )
            .await;
        }
        lock_result?;

        let mut edit_site_domains = Vec::new();
        if !system_writer && let Some(updated_wikitext) = wikitext.to_option() {
            let edit_category_slug = get_category_name(&slug);
            ContentRuleService::check_content_allowed(
                ctx,
                site_id,
                &slug,
                edit_category_slug,
                updated_wikitext,
                user_id,
            )
            .await
            .or_raise(make_error)?;
            let category_model =
                CategoryService::get(ctx, site_id, Reference::Id(category_id))
                    .await
                    .or_raise(make_error)?;
            let redirect_policy = CategoryRedirectPolicy {
                policy: RedirectPolicy::from_db(&category_model.redirect_policy),
                redirect_allowed_role_ids: category_model.redirect_allowed_role_ids,
                offsite_redirect_allowed_role_ids: category_model
                    .offsite_redirect_allowed_role_ids,
                require_redirect_confirmation: category_model
                    .require_redirect_confirmation,
            };
            edit_site_domains = Self::enforce_page_image_and_redirect_policies(
                ctx,
                site_id,
                &redirect_policy,
                &slug,
                updated_wikitext,
                user_id,
                bypass_filter,
                confirm_redirect,
            )
            .await
            .or_raise(make_error)?;
        }

        if wikitext.is_set() && !system_writer {
            let lock_rows = PageEditLockService::rows_for_page(ctx, page_id)
                .await
                .or_raise(make_error)?;
            let error_type = if page_edit_lock::any_live_lock_from_other_user(
                &lock_rows,
                user_id,
                now(),
            ) {
                ErrorType::PageEditLockConflict
            } else {
                ErrorType::PageEditLockMissing
            };
            Self::log_edit_denial(
                ctx,
                ip_address,
                user_id,
                site_id,
                page_id,
                PageEditDenialCause::EditLease,
            )
            .await;
            bail!(Error::new(
                format!(
                    "page edit of '{}' (ID {}) in site ID {}, performed by user ID {}, \
                     carries new source but no edit lease",
                    slug, page_id, site_id, user_id,
                ),
                error_type,
            ));
        }

        let filter_flags = Self::run_filter(
            ctx,
            site_id,
            Some(page_id),
            wikitext.to_option(),
            title.to_option(),
            match alt_title {
                Maybe::Set(Some(ref alt_title)) => Some(alt_title),
                _ => None,
            },
            ip_address,
            bypass_filter,
        )
        .await
        .or_raise(make_error)?;

        let last_revision = PageRevisionService::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;
        let previous_wikitext = PageRevisionService::get_wikitext_optional(
            ctx,
            site_id,
            Reference::Id(page_id),
        )
        .await
        .or_raise(make_error)?;
        let scored_wikitext = wikitext.to_option().map(|text| text.to_string());

        check_last_revision(Some(&last_revision), latest_revision_id, last_revision_id)
            .or_raise(make_error)?;

        if !system_writer
            && let Maybe::Set(ref proposed_tags) = tags
            && proposed_tags != &last_revision.tags
        {
            crate::services::TagService::enforce_for_page_actor(
                ctx,
                site_id,
                user_id,
                &last_revision.tags,
                proposed_tags,
            )
            .await
            .or_raise(make_error)?;
        }

        let revision_input = CreatePageRevision {
            user_id,
            comments,
            revision_type: PageRevisionType::Regular,
            body: CreatePageRevisionBody {
                wikitext,
                title,
                alt_title,
                secondary_title,
                tags,
                ..Default::default()
            },
        };

        let edited_page_title = last_revision.title.clone();
        let persisted_revision =
            PageRevisionService::create(ctx, id, revision_input, last_revision)
                .await
                .map_err(|error| {
                    raise_if_revision_insert_conflict(
                        error,
                        last_revision_id,
                        ErrorType::NotLatestRevisionId,
                    )
                })
                .or_raise(make_error)?;

        let revision_id =
            persisted_revision.ref_map(|revision| revision.output.revision_id);

        let model = page::ActiveModel {
            page_id: Set(page_id),
            latest_revision_id: match revision_id {
                Some(revision_id) => ActiveValue::Set(Some(revision_id)),
                None => ActiveValue::NotSet,
            },
            updated_at: Set(Some(now())),
            ..Default::default()
        };

        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        let mut revision_output = match persisted_revision {
            Some(revision) => Some(
                PageRevisionService::apply_followups(ctx, id, revision)
                    .await
                    .or_raise(make_error)?,
            ),
            None => None,
        };
        if let Some(output) = &mut revision_output {
            if let Some(updated_wikitext) = scored_wikitext.as_deref() {
                let parse_errs = output.parser_errors.as_deref().unwrap_or(&[]);
                output.lint_diagnostics =
                    lint_wikitext(updated_wikitext, &edit_site_domains, parse_errs);
            }
            let tiered_flag_count = filter_flags.len();
            output.content_flags = ModerationReviewService::commit_filter_flags(
                ctx,
                filter_flags,
                Some(site_id),
                "page",
                &page_id.to_string(),
                ip_address,
            )
            .await
            .or_raise(make_error)?;

            VandalismScoringService::score_and_flag(
                ctx,
                ScorePageEdit {
                    site_id,
                    page_id,
                    revision_id: output.revision_id,
                    actor_user_id: user_id,
                    event_type: "edit",
                    wikitext: scored_wikitext
                        .as_deref()
                        .or(previous_wikitext.as_deref())
                        .unwrap_or(""),
                    previous_wikitext: previous_wikitext.as_deref(),
                    tiered_flag_count,
                    ip_address,
                },
            )
            .await
            .or_raise(make_error)?;
            RevertMonitorService::check_tag_change_for_revision(
                ctx,
                site_id,
                page_id,
                output.revision_id,
                user_id,
                ip_address,
            )
            .await
            .or_raise(make_error)?;
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageEdit {
                site_id,
                page_id,
                user_id,
                revision_id,
            },
        )
        .await
        .or_raise(make_error)?;

        if let Some(rev_id) = revision_id {
            PageLockService::consume_release_for_edit(
                ctx, site_id, page_id, user_id, rev_id, ip_address,
            )
            .await
            .or_raise(make_error)?;
            crate::services::notification::NotificationService::notify_page_watchers(
                ctx,
                crate::services::notification::NotifyPageWatchers {
                    site_id,
                    page_id,
                    page_slug: &page.slug,
                    page_title: &edited_page_title,
                    actor_user_id: user_id,
                    event: crate::services::notification::PageWatchEventKind::Edited,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        Ok(revision_output)
    }

    async fn edit_with_lease(
        ctx: &ServiceContext<'_>,
        EditPage {
            site_id,
            page: reference,
            last_revision_id: presented_revision_id,
            revision_comments: comments,
            user_id,
            body:
                EditPageBody {
                    wikitext,
                    title,
                    alt_title,
                    secondary_title,
                    tags,
                },
            ip_address,
            bypass_filter,
            confirm_redirect: _,
            lease,
            system_writer: _,
        }: EditPage<'_>,
    ) -> Result<Option<EditPageOutput>> {
        let lease = lease.expect("edit_with_lease called without lease data");
        let txn = ctx.transaction();

        let PageModel {
            page_id,
            page_category_id: category_id,
            slug,
            max_source_length_override,
            ..
        } = Self::get(ctx, site_id, reference)
            .await
            .or_raise(|| Error::new("failed to edit page", ErrorType::Page))?;

        let id = PageId {
            site_id,
            category_id,
            page_id,
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to edit page '{}' (ID {}) in site ID {}, performed by user ID {}",
                    slug, page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let last_revision = PageRevisionService::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;
        let previous_wikitext = PageRevisionService::get_wikitext_optional(
            ctx,
            site_id,
            Reference::Id(page_id),
        )
        .await
        .or_raise(make_error)?;

        let decision_result = Self::decide_lease_save(
            ctx,
            page_id,
            user_id,
            &lease,
            presented_revision_id,
            &last_revision,
        )
        .await;
        if let Err(error) = &decision_result
            && crate::error::exn_any_error(error, |error| {
                matches!(error.error_type, ErrorType::PageEditLockConflict)
            })
        {
            Self::log_edit_denial(
                ctx,
                ip_address,
                user_id,
                site_id,
                page_id,
                PageEditDenialCause::EditLease,
            )
            .await;
        }
        let decision = decision_result.or_raise(make_error)?;

        if lease.mode != PageEditLockMode::Page {
            let site = crate::services::SiteService::get(ctx, Reference::Id(site_id))
                .await
                .or_raise(make_error)?;
            page_edit_lock::check_site_edit_mode_enabled(
                site.enable_section_editing,
                site.enable_append_editing,
                lease.mode,
            )?;
        }

        let latest_wikitext = match lease.mode {
            PageEditLockMode::Page => None,
            _ => Some(
                TextService::get(ctx, &last_revision.wikitext_hash)
                    .await
                    .or_raise(make_error)?,
            ),
        };

        let effective_wikitext: Maybe<String> = match lease.mode {
            PageEditLockMode::Page => wikitext,
            PageEditLockMode::Append => match wikitext {
                Maybe::Set(addition) => Maybe::Set(page_edit_lock::append_wikitext(
                    latest_wikitext
                        .as_deref()
                        .expect("append mode fetched wikitext"),
                    &addition,
                )),
                Maybe::Unset => Maybe::Unset,
            },
            PageEditLockMode::Section => match wikitext {
                Maybe::Set(replacement) => {
                    let section_index = lease.section_index.ok_or_else(|| {
                        Error::new(
                            "section edit lease is missing its section index",
                            ErrorType::BadRequest,
                        )
                    })?;
                    let spliced = page_edit_lock::splice_section(
                        latest_wikitext
                            .as_deref()
                            .expect("section mode fetched wikitext"),
                        section_index,
                        &replacement,
                    )
                    .ok_or_else(|| {
                        Error::new(
                            format!(
                                "section {} no longer exists on page ID {}",
                                section_index, page_id,
                            ),
                            ErrorType::BadRequest,
                        )
                    })?;
                    Maybe::Set(spliced)
                }
                Maybe::Unset => Maybe::Unset,
            },
        };

        if let Some(text) = effective_wikitext.to_option() {
            check_page_source_length_with_limit(
                text,
                effective_max_page_source_length(max_source_length_override),
            )?;
        }

        let (filter_title, filter_alt_title) = match lease.mode {
            PageEditLockMode::Page => (
                title.to_option(),
                match alt_title {
                    Maybe::Set(Some(ref alt_title)) => Some(alt_title),
                    _ => None,
                },
            ),
            _ => (None, None),
        };

        let locked_page = Self::get_direct_optional_for_update(ctx, page_id, false)
            .await
            .or_raise(make_error)?;
        let Some(locked_page) = locked_page else {
            bail!(Error::new(
                format!(
                    "page ID {} was deleted before the edit could proceed",
                    page_id
                ),
                ErrorType::Page,
            ));
        };

        let lock_result =
            PageLockService::require_write_allowed_for_page(ctx, &locked_page, user_id)
                .await;
        if let Err(error) = &lock_result
            && crate::error::exn_any_error(error, |error| {
                matches!(error.error_type, ErrorType::PermissionDenied)
            })
        {
            Self::log_edit_denial(
                ctx,
                ip_address,
                user_id,
                site_id,
                page_id,
                PageEditDenialCause::PageLock,
            )
            .await;
        }
        lock_result?;

        let filter_flags = Self::run_filter(
            ctx,
            site_id,
            Some(page_id),
            effective_wikitext.to_option(),
            filter_title,
            filter_alt_title,
            ip_address,
            bypass_filter,
        )
        .await
        .or_raise(make_error)?;

        let scored_wikitext = effective_wikitext.clone();
        let revision_body = match lease.mode {
            PageEditLockMode::Page => CreatePageRevisionBody {
                wikitext: effective_wikitext,
                title,
                alt_title,
                secondary_title,
                tags,
                ..Default::default()
            },
            _ => CreatePageRevisionBody {
                wikitext: effective_wikitext,
                ..Default::default()
            },
        };

        let revision_input = CreatePageRevision {
            user_id,
            comments,
            revision_type: PageRevisionType::Regular,
            body: revision_body,
        };

        let watched_page_title = last_revision.title.clone();
        let persisted_revision =
            PageRevisionService::create(ctx, id, revision_input, last_revision)
                .await
                .map_err(|error| {
                    raise_if_revision_insert_conflict(
                        error,
                        presented_revision_id,
                        ErrorType::PageEditLockConflict,
                    )
                })
                .or_raise(make_error)?;

        PageEditLockService::mark_gone_by_id(ctx, decision.release_row_id)
            .await
            .or_raise(make_error)?;

        let revision_id =
            persisted_revision.ref_map(|revision| revision.output.revision_id);

        let model = page::ActiveModel {
            page_id: Set(page_id),
            latest_revision_id: match revision_id {
                Some(revision_id) => ActiveValue::Set(Some(revision_id)),
                None => ActiveValue::NotSet,
            },
            updated_at: Set(Some(now())),
            ..Default::default()
        };

        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        let mut revision_output = match persisted_revision {
            Some(revision) => Some(
                PageRevisionService::apply_followups(ctx, id, revision)
                    .await
                    .or_raise(make_error)?,
            ),
            None => None,
        };

        if let Some(output) = &mut revision_output {
            let tiered_flag_count = filter_flags.len();
            output.content_flags = ModerationReviewService::commit_filter_flags(
                ctx,
                filter_flags,
                Some(site_id),
                "page",
                &page_id.to_string(),
                ip_address,
            )
            .await
            .or_raise(make_error)?;

            VandalismScoringService::score_and_flag(
                ctx,
                ScorePageEdit {
                    site_id,
                    page_id,
                    revision_id: output.revision_id,
                    actor_user_id: user_id,
                    event_type: "edit",
                    wikitext: scored_wikitext
                        .to_option()
                        .map(String::as_str)
                        .or(previous_wikitext.as_deref())
                        .unwrap_or(""),
                    previous_wikitext: previous_wikitext.as_deref(),
                    tiered_flag_count,
                    ip_address,
                },
            )
            .await
            .or_raise(make_error)?;
            RevertMonitorService::check_tag_change_for_revision(
                ctx,
                site_id,
                page_id,
                output.revision_id,
                user_id,
                ip_address,
            )
            .await
            .or_raise(make_error)?;
            output.lock_recreated = decision.lock_recreated;
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageEdit {
                site_id,
                page_id,
                user_id,
                revision_id,
            },
        )
        .await
        .or_raise(make_error)?;

        if let Some(rev_id) = revision_id {
            PageLockService::consume_release_for_edit(
                ctx, site_id, page_id, user_id, rev_id, ip_address,
            )
            .await
            .or_raise(make_error)?;
            crate::services::notification::NotificationService::notify_page_watchers(
                ctx,
                crate::services::notification::NotifyPageWatchers {
                    site_id,
                    page_id,
                    page_slug: &page.slug,
                    page_title: &watched_page_title,
                    actor_user_id: user_id,
                    event: crate::services::notification::PageWatchEventKind::Edited,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        Ok(revision_output)
    }

    async fn decide_lease_save(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        user_id: i64,
        lease: &EditPageLease,
        presented_revision_id: i64,
        last_revision: &PageRevisionModel,
    ) -> Result<LeaseSaveDecision> {
        let now = now();
        let rows = PageEditLockService::rows_for_page(ctx, page_id).await?;
        let named = rows.iter().find(|row| row.lock_id == lease.lock_id);

        if let Some(row) = named
            && row.lock_secret == lease.lock_secret
            && row.user_id == user_id
            && row.mode == lease.mode
            && row.section_index == lease.section_index
            && page_edit_lock::is_live(row, now)
        {
            let moved = Self::lease_base_moved(
                ctx,
                page_id,
                row.base_revision_id,
                row.mode,
                row.section_index,
                last_revision,
            )
            .await?;

            if moved {
                bail!(Error::new(
                    format!(
                        "last revision verification failed, the source changed after \
                         edit lock {} took its base at revision ID {:?}",
                        lease.lock_id, row.base_revision_id,
                    ),
                    ErrorType::PageEditLockConflict,
                ));
            }

            let conflict = rows.iter().any(|other| {
                other.page_edit_lock_id != row.page_edit_lock_id
                    && page_edit_lock::is_live(other, now)
                    && page_edit_lock::modes_conflict(
                        row.mode,
                        row.section_index,
                        other.mode,
                        other.section_index,
                    )
            });

            if conflict {
                bail!(Error::new(
                    format!(
                        "page ID {} has another live edit lock conflicting with lock {}",
                        page_id, lease.lock_id,
                    ),
                    ErrorType::PageEditLockConflict,
                ));
            }

            return Ok(LeaseSaveDecision {
                lock_recreated: false,
                release_row_id: row.page_edit_lock_id,
            });
        }

        let Some(row) = named else {
            let global = PageEditLockService::find_by_lock_id(ctx, lease.lock_id).await?;
            if global.is_some() {
                bail!(Error::new(
                    format!(
                        "page edit lock {} does not belong to page ID {}",
                        lease.lock_id, page_id,
                    ),
                    ErrorType::PageEditLockConflict,
                ));
            }

            bail!(Error::new(
                format!(
                    "page edit lock {} is not a known lease for page ID {}",
                    lease.lock_id, page_id,
                ),
                ErrorType::PageEditLockConflict,
            ));
        };

        if row.lock_secret == lease.lock_secret
            && row.user_id == user_id
            && (row.mode != lease.mode || row.section_index != lease.section_index)
        {
            bail!(Error::new(
                format!(
                    "page edit lock {} does not match the requested edit mode or section",
                    lease.lock_id,
                ),
                ErrorType::PageEditLockConflict,
            ));
        }

        if row.lock_secret != lease.lock_secret || row.user_id != user_id {
            bail!(Error::new(
                format!(
                    "page edit lock {} is not a valid lock held by user ID {} on page ID {}",
                    lease.lock_id, user_id, page_id,
                ),
                ErrorType::PageEditLockConflict,
            ));
        }

        let row_gone = page_edit_lock::is_gone(row);
        let presented_matches_lease_base =
            row.base_revision_id == Some(presented_revision_id);
        let base_revision_id = if row_gone {
            Some(presented_revision_id)
        } else {
            row.base_revision_id
        };

        let moved = Self::lease_base_moved(
            ctx,
            page_id,
            base_revision_id,
            row.mode,
            row.section_index,
            last_revision,
        )
        .await?;

        if moved {
            bail!(Error::new(
                format!(
                    "last revision verification failed, the source changed after \
                     edit lock {} took its base at revision ID {:?}",
                    lease.lock_id, base_revision_id,
                ),
                if row_gone && !presented_matches_lease_base {
                    ErrorType::PageEditLockConflict
                } else {
                    ErrorType::NotLatestRevisionId
                },
            ));
        }

        let conflict = rows.iter().any(|other| {
            page_edit_lock::is_live(other, now)
                && page_edit_lock::modes_conflict(
                    row.mode,
                    row.section_index,
                    other.mode,
                    other.section_index,
                )
        });

        if conflict {
            bail!(Error::new(
                format!(
                    "page ID {} has a live edit lock conflicting with the presented \
                     lock {}",
                    page_id, lease.lock_id,
                ),
                ErrorType::PageEditLockConflict,
            ));
        }

        Ok(LeaseSaveDecision {
            lock_recreated: true,
            release_row_id: row.page_edit_lock_id,
        })
    }

    async fn lease_base_moved(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        base_revision_id: Option<i64>,
        mode: PageEditLockMode,
        section_index: Option<i32>,
        last_revision: &PageRevisionModel,
    ) -> Result<bool> {
        match mode {
            PageEditLockMode::Page => {
                Self::source_moved_after(ctx, page_id, base_revision_id).await
            }
            PageEditLockMode::Append => Ok(false),
            PageEditLockMode::Section => {
                Self::section_moved(
                    ctx,
                    page_id,
                    base_revision_id,
                    section_index,
                    last_revision,
                )
                .await
            }
        }
    }

    async fn source_moved_after(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        base_revision_id: Option<i64>,
    ) -> Result<bool> {
        let Some(base_revision_id) = base_revision_id else {
            return Ok(false);
        };

        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to check revisions after ID {base_revision_id}"),
                ErrorType::PageRevision,
            )
        };

        let base = PageRevisionService::get_direct_optional(ctx, base_revision_id)
            .await
            .or_raise(make_error)?;

        let Some(base) = base else {
            return Ok(true);
        };

        if base.page_id != page_id {
            return Ok(true);
        }

        let revisions = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .filter(page_revision::Column::RevisionNumber.gt(base.revision_number))
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(revisions.iter().any(|revision| {
            revision
                .changes
                .iter()
                .any(|change| change == PageRevisionChange::Wikitext.database_value())
        }))
    }

    async fn section_moved(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        base_revision_id: Option<i64>,
        section_index: Option<i32>,
        last_revision: &PageRevisionModel,
    ) -> Result<bool> {
        let (Some(base_revision_id), Some(section_index)) =
            (base_revision_id, section_index)
        else {
            return Ok(true);
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to compare section {} against revision ID {}",
                    section_index, base_revision_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let base = PageRevisionService::get_direct_optional(ctx, base_revision_id)
            .await
            .or_raise(make_error)?;

        let Some(base) = base else {
            return Ok(true);
        };

        if base.page_id != page_id {
            return Ok(true);
        }

        let base_wikitext = TextService::get(ctx, &base.wikitext_hash)
            .await
            .or_raise(make_error)?;
        let latest_wikitext = TextService::get(ctx, &last_revision.wikitext_hash)
            .await
            .or_raise(make_error)?;

        match (
            page_edit_lock::extract_section(&base_wikitext, section_index),
            page_edit_lock::extract_section(&latest_wikitext, section_index),
        ) {
            (Some(base_section), Some(latest_section)) => {
                Ok(base_section != latest_section)
            }
            _ => Ok(true),
        }
    }

    pub(crate) async fn record_parent_metadata_revision(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        child_reference: Reference<'_>,
        parent_reference: Reference<'_>,
        user_id: i64,
    ) -> Result<CreatePageRevisionOutput> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                "failed to record parent metadata revision",
                ErrorType::PageRevision,
            )
        };

        let child = Self::get(ctx, site_id, child_reference)
            .await
            .or_raise(make_error)?;
        let parent = Self::get(ctx, site_id, parent_reference)
            .await
            .or_raise(make_error)?;
        let id = PageId::from_page_model(&child);
        let last_revision = PageRevisionService::get_latest(ctx, site_id, child.page_id)
            .await
            .or_raise(make_error)?;
        let persisted_revision = PageRevisionService::create(
            ctx,
            id,
            CreatePageRevision {
                user_id,
                comments: format!("Parent page set to: \"{}\".", parent.slug),
                revision_type: PageRevisionType::Regular,
                body: CreatePageRevisionBody {
                    parent_changed: true,
                    ..Default::default()
                },
            },
            last_revision,
        )
        .await
        .or_raise(make_error)?
        .ok_or_raise(make_error)?;

        let revision_id = persisted_revision.output.revision_id;
        let model = page::ActiveModel {
            page_id: Set(child.page_id),
            latest_revision_id: Set(Some(revision_id)),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        PageRevisionService::apply_followups(ctx, id, persisted_revision)
            .await
            .or_raise(make_error)
    }

    async fn check_move_base_after_lock(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        locked_latest_revision_id: Option<i64>,
        presented_revision_id: i64,
    ) -> Result<()> {
        if locked_latest_revision_id == Some(presented_revision_id) {
            return Ok(());
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to revalidate move base revision ID {presented_revision_id} for page ID {page_id}"
                ),
                ErrorType::PageRevision,
            )
        };
        let base = PageRevisionService::get_direct_optional(ctx, presented_revision_id)
            .await
            .or_raise(make_error)?;
        let Some(base) = base else {
            return check_last_revision(
                None,
                locked_latest_revision_id,
                presented_revision_id,
            );
        };
        if base.page_id != page_id {
            return check_last_revision(
                None,
                locked_latest_revision_id,
                presented_revision_id,
            );
        }
        let intervening = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .filter(page_revision::Column::RevisionNumber.gt(base.revision_number))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let incompatible = intervening.iter().any(|revision| {
            matches!(
                revision.revision_type,
                PageRevisionType::Move
                    | PageRevisionType::Delete
                    | PageRevisionType::Undelete
            ) || revision
                .changes
                .iter()
                .any(|change| change == PageRevisionChange::Slug.database_value())
        });
        if incompatible {
            return check_last_revision(
                None,
                locked_latest_revision_id,
                presented_revision_id,
            );
        }

        Ok(())
    }

    pub async fn r#move(
        ctx: &ServiceContext<'_>,
        MovePage {
            site_id,
            page: reference,
            mut new_slug,
            last_revision_id,
            revision_comments: comments,
            user_id,
            ip_address,
        }: MovePage<'_>,
    ) -> Result<MovePageOutput> {
        let txn = ctx.transaction();
        Self::check_slug_is_not_url(&new_slug)?;
        normalize(&mut new_slug);

        let PageModel {
            page_id,
            slug: unlocked_slug,
            latest_revision_id: unlocked_latest_revision_id,
            ..
        } = Self::get(ctx, site_id, reference)
            .await
            .or_raise(|| Error::new("failed to move page", ErrorType::Page))?;

        check_last_revision(None, unlocked_latest_revision_id, last_revision_id)
            .or_raise(|| Error::new("failed to move page", ErrorType::Page))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to move page '{}' to '{}' (ID {}) in site ID {}, performed by user ID {}",
                    unlocked_slug, new_slug, page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let locked_page = Self::get_direct_optional_for_update(ctx, page_id, false)
            .await
            .or_raise(make_error)?;

        let Some(locked_page) = locked_page else {
            bail!(Error::new(
                format!(
                    "page ID {} was deleted before the move could proceed",
                    page_id,
                ),
                ErrorType::Page,
            ));
        };
        let old_slug = locked_page.slug.clone();

        Self::check_move_base_after_lock(
            ctx,
            page_id,
            locked_page.latest_revision_id,
            last_revision_id,
        )
        .await
        .or_raise(make_error)?;

        PageLockService::require_write_allowed_for_page(ctx, &locked_page, user_id)
            .await?;

        let lease_conflicts = PageEditLockService::conflicting_live_rows(
            ctx,
            page_id,
            PageEditLockMode::Page,
            None,
        )
        .await
        .or_raise(make_error)?;

        if !lease_conflicts.is_empty() {
            bail!(Error::new(
                format!(
                    "page '{}' (ID {}) has a live edit lock and cannot be moved",
                    old_slug, page_id,
                ),
                ErrorType::PageEditLockConflict,
            ));
        }

        if old_slug == new_slug {
            bail!(Error::new(
                format!(
                    "cannot move page, source and destination slugs are the same: '{}'",
                    old_slug
                ),
                ErrorType::PageSlugExists
            ));
        }

        Self::check_conflicts(ctx, site_id, &new_slug, "move")
            .await
            .or_raise(make_error)?;

        SlugRuleService::check_creation_allowed(ctx, site_id, &new_slug, user_id)
            .await
            .or_raise(make_error)?;

        let new_category_slug = get_category_name(&new_slug);
        Self::ensure_category_creation_allowed(ctx, site_id, new_category_slug, user_id)
            .await
            .or_raise(make_error)?;

        let PageCategoryModel { category_id, .. } =
            CategoryService::get_or_create(ctx, site_id, new_category_slug)
                .await
                .or_raise(make_error)?;
        let id = PageId {
            site_id,
            category_id,
            page_id,
        };

        let last_revision = PageRevisionService::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;

        let model = page::ActiveModel {
            page_id: Set(page_id),
            slug: Set(new_slug.clone()),
            page_category_id: Set(category_id),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        let revision_input = CreatePageRevision {
            user_id,
            comments,
            revision_type: PageRevisionType::Move,
            body: CreatePageRevisionBody {
                slug: Maybe::Set(new_slug.clone()),
                ..Default::default()
            },
        };

        let moved_page_title = last_revision.title.clone();
        let persisted_revision =
            PageRevisionService::create(ctx, id, revision_input, last_revision)
                .await
                .map_err(|error| {
                    raise_if_revision_insert_conflict(
                        error,
                        last_revision_id,
                        ErrorType::NotLatestRevisionId,
                    )
                })
                .or_raise(make_error)?;

        let latest_revision_id = match persisted_revision {
            Some(ref revision) => ActiveValue::Set(Some(revision.output.revision_id)),
            None => ActiveValue::NotSet,
        };

        let model = page::ActiveModel {
            page_id: Set(page_id),
            latest_revision_id,
            updated_at: Set(Some(now())),
            ..Default::default()
        };

        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        let revision_output = match persisted_revision {
            Some(revision) => Some(
                PageRevisionService::apply_followups(ctx, id, revision)
                    .await
                    .or_raise(make_error)?,
            ),
            None => None,
        };

        match revision_output {
            Some(CreatePageRevisionOutput {
                revision_id,
                revision_number,
                parser_errors,
                ..
            }) => {
                PageMoveHistoryService::record_move(
                    ctx,
                    RecordPageMove {
                        site_id,
                        page_id,
                        revision_id,
                        moved_by_user_id: user_id,
                        from_category_id: locked_page.page_category_id,
                        from_slug: &old_slug,
                        to_category_id: category_id,
                        to_slug: &new_slug,
                    },
                )
                .await
                .or_raise(make_error)?;

                AuditService::log(
                    ctx,
                    ip_address,
                    AuditEvent::PageMove {
                        site_id,
                        page_id,
                        user_id,
                        revision_id,
                        old_slug: &old_slug,
                        new_slug: &new_slug,
                    },
                )
                .await
                .or_raise(make_error)?;

                crate::services::notification::NotificationService::notify_page_watchers(
                    ctx,
                    crate::services::notification::NotifyPageWatchers {
                        site_id,
                        page_id,
                        page_slug: &new_slug,
                        page_title: &moved_page_title,
                        actor_user_id: user_id,
                        event: crate::services::notification::PageWatchEventKind::Moved {
                            old_slug: &old_slug,
                        },
                    },
                )
                .await
                .or_raise(make_error)?;

                Ok(MovePageOutput {
                    old_slug,
                    new_slug,
                    revision_id,
                    revision_number,
                    parser_errors,
                })
            }
            None => {
                error!("Page move did not create new revision");
                bail!(Error::new(
                    "page move did not create a new revision",
                    ErrorType::BadRequest
                ));
            }
        }
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        input: DeletePage<'_>,
    ) -> Result<DeletePageOutput> {
        Self::delete_with_fragment_override(ctx, input, None).await
    }

    pub async fn delete_with_fragment_override(
        ctx: &ServiceContext<'_>,
        DeletePage {
            site_id,
            page: reference,
            last_revision_id,
            user_id,
            revision_comments: comments,
            ip_address,
            deletion_message,
        }: DeletePage<'_>,
        delete_fragments_override: Option<bool>,
    ) -> Result<DeletePageOutput> {
        let txn = ctx.transaction();

        let PageModel {
            page_id,
            latest_revision_id,
            slug,
            site_id,
            ..
        } = Self::get(ctx, site_id, reference)
            .await
            .or_raise(|| Error::new("failed to delete page", ErrorType::Page))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to delete page '{}' (ID {}) in site ID {}",
                    slug, page_id, site_id
                ),
                ErrorType::Page,
            )
        };

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let should_delete_fragments = resolve_fragment_cascade(
            site.delete_fragments_with_parent,
            delete_fragments_override,
        );
        let fragment_children = if should_delete_fragments {
            collect_active_fragment_children(ctx, site_id, page_id)
                .await
                .or_raise(make_error)?
        } else {
            Vec::new()
        };
        let parent_comment_for_fragments = comments.clone();

        let last_revision = PageRevisionService::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;

        check_last_revision(Some(&last_revision), latest_revision_id, last_revision_id)
            .or_raise(make_error)?;

        let locked_page = Self::lock_active_page(ctx, page_id).await?;
        check_last_revision(None, locked_page.latest_revision_id, last_revision_id)?;
        PageHoldService::require_not_held(ctx, page_id).await?;
        PageLockService::require_write_allowed_for_page(ctx, &locked_page, user_id)
            .await?;
        let attributions = Self::deletion_attributions(ctx, &locked_page).await?;
        Self::require_deletion_consensus(ctx, &locked_page, user_id, &attributions)
            .await?;

        let fragment_ids = if fragment_children.is_empty() {
            Vec::new()
        } else {
            Self::lock_deletable_fragments(ctx, &fragment_children, user_id).await?
        };

        let creator_user_id = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .order_by_asc(page_revision::Column::RevisionNumber)
            .one(txn)
            .await
            .or_raise(make_error)?
            .map(|rev| rev.user_id);
        let attribution_user_ids = attributions
            .into_iter()
            .map(|entry| entry.user_id)
            .collect::<Vec<_>>();
        let message_recipients =
            deletion_message_recipients(creator_user_id, &attribution_user_ids, user_id);
        let validated_deletion_message = validate_deletion_message(
            site.require_deletion_message,
            &message_recipients,
            deletion_message.as_deref(),
        )?;
        let pre_deletion_revision_id = last_revision.revision_id;
        let pre_deletion_title = last_revision.title.clone();

        let output = PageRevisionService::create_tombstone(
            ctx,
            CreateTombstonePageRevision {
                site_id,
                page_id,
                user_id,
                comments,
            },
            last_revision,
        )
        .await
        .map_err(|error| {
            raise_if_revision_insert_conflict(
                error,
                last_revision_id,
                ErrorType::NotLatestRevisionId,
            )
        })
        .or_raise(make_error)?;

        let model = page::ActiveModel {
            page_id: Set(page_id),
            latest_revision_id: Set(Some(output.revision_id)),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };
        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        Self::clear_deletion_approvals(ctx, &[page_id]).await?;
        PageEditLockService::delete_all_for_pages(ctx, &[page_id])
            .await
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageDelete {
                site_id,
                page_id,
                user_id,
                revision_id: output.revision_id,
                page_slug: &page.slug,
            },
        )
        .await
        .or_raise(make_error)?;

        TextBlockService::delete_blocks(ctx, page_id)
            .await
            .or_raise(make_error)?;

        crate::services::notification::NotificationService::notify_page_watchers(
            ctx,
            crate::services::notification::NotifyPageWatchers {
                site_id,
                page_id,
                page_slug: &page.slug,
                page_title: &pre_deletion_title,
                actor_user_id: user_id,
                event: crate::services::notification::PageWatchEventKind::Deleted,
            },
        )
        .await
        .or_raise(make_error)?;

        let mut delete_output: DeletePageOutput = (output, page_id).into();
        if let Some(message_text) = validated_deletion_message
            && !message_recipients.is_empty()
        {
            let draft = MessageService::create_draft(
                ctx,
                CreateMessageDraft {
                    user_id,
                    recipients: message_recipients,
                    carbon_copy: Vec::new(),
                    blind_carbon_copy: Vec::new(),
                    locale: site.locale,
                    subject: format_deletion_message_subject(
                        &pre_deletion_title,
                        &page.slug,
                    ),
                    wikitext: format_deletion_message_wikitext(
                        &message_text,
                        &page.slug,
                        pre_deletion_revision_id,
                    ),
                    reply_to: None,
                    forwarded_from: None,
                    compose_key: None,
                },
            )
            .await
            .or_raise(make_error)?;
            let _ = MessageService::send(
                ctx,
                &SendMessageDraft {
                    message_draft_id: draft.external_id,
                    ip_address,
                    bypass_filter: true,
                    compose_key: None,
                },
            )
            .await
            .or_raise(make_error)?;
            delete_output.deletion_message_sent = true;
        }

        let mut fragment_last_revisions =
            PageRevisionService::get_latest_batch(ctx, fragment_ids.iter().copied())
                .await
                .or_raise(make_error)?;
        let fragment_comment =
            fragment_cascade_delete_comment(&page.slug, &parent_comment_for_fragments);
        for &fragment_id in &fragment_ids {
            let fragment_last_revision = fragment_last_revisions
                .remove(&(site_id, fragment_id))
                .ok_or_raise(|| {
                    Error::new(
                        format!("fragment page ID {fragment_id} has no revisions"),
                        ErrorType::PageRevisionNotFound,
                    )
                })
                .or_raise(make_error)?;
            let fragment_output = PageRevisionService::create_tombstone(
                ctx,
                CreateTombstonePageRevision {
                    site_id,
                    page_id: fragment_id,
                    user_id,
                    comments: fragment_comment.clone(),
                },
                fragment_last_revision,
            )
            .await
            .or_raise(make_error)?;

            let fragment_model = page::ActiveModel {
                page_id: Set(fragment_id),
                latest_revision_id: Set(Some(fragment_output.revision_id)),
                deleted_at: Set(Some(now())),
                ..Default::default()
            };
            let deleted_fragment =
                fragment_model.update(txn).await.or_raise(make_error)?;
            assert_latest_revision(&deleted_fragment);

            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::PageDelete {
                    site_id,
                    page_id: fragment_id,
                    user_id,
                    revision_id: fragment_output.revision_id,
                    page_slug: &deleted_fragment.slug,
                },
            )
            .await
            .or_raise(make_error)?;

            TextBlockService::delete_blocks(ctx, fragment_id)
                .await
                .or_raise(make_error)?;
        }
        if !fragment_ids.is_empty() {
            Self::clear_deletion_approvals(ctx, &fragment_ids).await?;
            PageEditLockService::delete_all_for_pages(ctx, &fragment_ids)
                .await
                .or_raise(make_error)?;
        }

        delete_output.deleted_fragment_page_ids = fragment_ids;
        Ok(delete_output)
    }

    async fn lock_deletable_fragments(
        ctx: &ServiceContext<'_>,
        fragments: &[PageModel],
        user_id: i64,
    ) -> Result<Vec<i64>> {
        let locked =
            Self::lock_live_pages(ctx, fragments.iter().map(|page| page.page_id)).await?;
        let fragment_ids = fragments
            .iter()
            .map(|page| page.page_id)
            .filter(|page_id| locked.contains_key(page_id))
            .collect::<Vec<_>>();
        let holds = PageHoldService::active_holds(ctx, &fragment_ids).await?;
        let write_locked =
            PageLockService::pages_with_active_lock(ctx, &fragment_ids).await?;

        for fragment_id in &fragment_ids {
            let fragment = &locked[fragment_id];
            if let Some(hold) = holds.get(fragment_id) {
                bail!(PageHoldService::hold_active_error(hold));
            }
            if write_locked.contains(fragment_id) {
                PageLockService::require_write_allowed_for_page(ctx, fragment, user_id)
                    .await?;
            }
            let attributions = Self::deletion_attributions(ctx, fragment).await?;
            Self::require_deletion_consensus(ctx, fragment, user_id, &attributions)
                .await?;
        }
        Ok(fragment_ids)
    }

    pub async fn restore(
        ctx: &ServiceContext<'_>,
        RestorePage {
            site_id,
            page_id,
            user_id,
            slug,
            revision_comments: comments,
            ip_address,
        }: RestorePage,
    ) -> Result<RestorePageOutput> {
        let txn = ctx.transaction();

        let page = Self::get_direct(ctx, page_id, true)
            .await
            .or_raise(|| Error::new("failed to restore page", ErrorType::Page))?;

        let slug = slug.unwrap_or(page.slug);
        Self::check_slug_is_not_url(&slug)?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to restore page '{}' (ID {}) to site ID {}",
                    slug, page_id, site_id,
                ),
                ErrorType::Page,
            )
        };

        if page.site_id != site_id {
            warn!(
                "Page's site ID ({}) and passed site ID ({}) do not match",
                page.site_id, site_id,
            );
            bail!(Error::new(
                "cannot restore page to a different site",
                ErrorType::PageNotFound,
            ));
        }

        if page.deleted_at.is_none() {
            warn!("Page requested to be restored is not currently deleted");
            bail!(Error::new(
                "cannot restore a page that isn't deleted",
                ErrorType::PageNotDeleted,
            ));
        }

        let locked_page = Self::get_direct_optional_for_update(ctx, page_id, true)
            .await
            .or_raise(make_error)?;

        if locked_page.is_none() {
            bail!(Error::new(
                format!("page ID {} no longer exists", page_id),
                ErrorType::Page,
            ));
        }

        PageLockService::require_write_allowed_for_page(
            ctx,
            locked_page
                .as_ref()
                .expect("locked page presence was checked"),
            user_id,
        )
        .await?;

        Self::check_conflicts(ctx, site_id, &slug, "restore")
            .await
            .or_raise(make_error)?;

        SlugRuleService::check_creation_allowed(ctx, site_id, &slug, user_id)
            .await
            .or_raise(make_error)?;

        let category =
            CategoryService::get_or_create(ctx, site_id, get_category_name(&slug))
                .await
                .or_raise(make_error)?;
        let id = PageId {
            site_id,
            category_id: category.category_id,
            page_id,
        };

        let last_revision = PageRevisionService::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;

        let revision = PageRevisionService::create_resurrection(
            ctx,
            CreateResurrectionPageRevision {
                id,
                user_id,
                comments,
                new_slug: slug.clone(),
            },
            last_revision,
        )
        .await
        .or_raise(make_error)?;

        PageEditLockService::kill_conflicting_live(
            ctx,
            page_id,
            PageEditLockMode::Page,
            None,
        )
        .await
        .or_raise(make_error)?;

        let model = page::ActiveModel {
            page_id: Set(page_id),
            page_category_id: Set(category.category_id),
            latest_revision_id: Set(Some(revision.output.revision_id)),
            slug: Set(slug.clone()),
            deleted_at: Set(None),
            ..Default::default()
        };

        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        let parents = ParentService::get_parents(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        for parent in &parents {
            let cyclic = ParentService::check_cycle(ctx, parent.parent_page_id, page_id)
                .await
                .or_raise(make_error)?;
            if cyclic {
                error!(
                    "Restoring page {} with parent {} creates a cycle",
                    page_id, parent.parent_page_id
                );
                bail!(Error::new(
                    format!(
                        "Restoring page {} with parent {} creates a cycle",
                        page_id, parent.parent_page_id
                    ),
                    ErrorType::PageParent
                ));
            }
        }

        let output = PageRevisionService::apply_resurrection_followups(ctx, id, revision)
            .await
            .or_raise(make_error)?;

        PageRevisionService::rerender(
            ctx,
            id,
            RerenderDepth::default(),
            RerenderType::NavigationOnly,
        )
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageUndelete {
                site_id,
                page_id,
                user_id,
                revision_id: output.revision_id,
                category_id: category.category_id,
                page_slug: &slug,
            },
        )
        .await
        .or_raise(make_error)?;

        if PageLockService::is_seeded_system_page_slug(&slug)
            && !PageLockService::active_lock_exists(ctx, page_id)
                .await
                .or_raise(make_error)?
        {
            PageLockService::create_seeded_lock(ctx, site_id, page_id, ip_address)
                .await
                .or_raise(make_error)?;
        }

        Ok((output, slug).into())
    }

    pub async fn rollback(
        ctx: &ServiceContext<'_>,
        RollbackPage {
            site_id,
            page: reference,
            last_revision_id,
            revision_number,
            revision_comments: comments,
            user_id,
            ip_address,
        }: RollbackPage<'_>,
    ) -> Result<Option<EditPageOutput>> {
        let txn = ctx.transaction();

        let PageModel {
            page_id,
            page_category_id: category_id,
            latest_revision_id,
            slug,
            ..
        } = Self::get(ctx, site_id, reference)
            .await
            .or_raise(|| Error::new("failed to roll back page", ErrorType::Page))?;

        let id = PageId {
            site_id,
            category_id,
            page_id,
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to roll back page '{}' (ID {}) on site ID {}, performed by user ID {}",
                    slug, page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let locked_page = Self::get_direct_optional_for_update(ctx, page_id, false)
            .await
            .or_raise(make_error)?;

        if locked_page.is_none() {
            bail!(Error::new(
                format!(
                    "page ID {} was deleted before the rollback could proceed",
                    page_id,
                ),
                ErrorType::Page,
            ));
        }

        PageLockService::require_write_allowed_for_page(
            ctx,
            locked_page
                .as_ref()
                .expect("locked page presence was checked"),
            user_id,
        )
        .await?;

        let (target_revision, last_revision) = join!(
            PageRevisionService::get(
                ctx,
                GetPageRevision {
                    site_id,
                    page_id,
                    revision_number,
                },
            ),
            PageRevisionService::get_latest(ctx, site_id, page_id),
        );
        let (target_revision, last_revision) =
            raise_multiple!(target_revision, last_revision; make_error);

        check_last_revision(Some(&last_revision), latest_revision_id, last_revision_id)
            .or_raise(make_error)?;

        let PageRevisionModel {
            wikitext_hash,
            title,
            alt_title,
            tags,
            hidden,
            ..
        } = target_revision;

        let hide_wikitext = hidden.iter().any(|field| field == "wikitext");
        let hide_title = hidden.iter().any(|field| field == "title");
        let hide_alt_title = hidden.iter().any(|field| field == "alt_title");
        let hide_tags = hidden.iter().any(|field| field == "tags");

        let wikitext = if hide_wikitext {
            Maybe::Unset
        } else {
            let text = TextService::get(ctx, &wikitext_hash)
                .await
                .or_raise(make_error)?;
            Maybe::Set(text)
        };

        let revision_input = CreatePageRevision {
            user_id,
            revision_type: PageRevisionType::Rollback,
            comments,
            body: CreatePageRevisionBody {
                wikitext,
                title: if hide_title {
                    Maybe::Unset
                } else {
                    Maybe::Set(title)
                },
                alt_title: if hide_alt_title {
                    Maybe::Unset
                } else {
                    Maybe::Set(alt_title)
                },
                secondary_title: Maybe::Unset,
                tags: if hide_tags {
                    Maybe::Unset
                } else {
                    Maybe::Set(tags)
                },
                slug: Maybe::Unset,
                parent_changed: false,
            },
        };

        let persisted_revision =
            PageRevisionService::create(ctx, id, revision_input, last_revision)
                .await
                .map_err(|error| {
                    raise_if_revision_insert_conflict(
                        error,
                        last_revision_id,
                        ErrorType::NotLatestRevisionId,
                    )
                })
                .or_raise(make_error)?;

        if persisted_revision.is_some() {
            PageEditLockService::kill_conflicting_live(
                ctx,
                page_id,
                PageEditLockMode::Page,
                None,
            )
            .await
            .or_raise(make_error)?;
        }

        let latest_revision_id = match persisted_revision {
            Some(ref revision) => ActiveValue::Set(Some(revision.output.revision_id)),
            None => ActiveValue::NotSet,
        };

        let model = page::ActiveModel {
            page_id: Set(page_id),
            updated_at: Set(Some(now())),
            latest_revision_id,
            ..Default::default()
        };

        let page = model.update(txn).await.or_raise(make_error)?;
        assert_latest_revision(&page);

        let revision_output = match persisted_revision {
            Some(revision) => Some(
                PageRevisionService::apply_followups(ctx, id, revision)
                    .await
                    .or_raise(make_error)?,
            ),
            None => None,
        };

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageRollback {
                site_id,
                page_id,
                user_id,
                revision_id: revision_output.ref_map(|output| output.revision_id),
                revision_number,
            },
        )
        .await
        .or_raise(make_error)?;

        if let Some(ref output) = revision_output {
            RevertMonitorService::check_reversion(
                ctx,
                site_id,
                page_id,
                output.revision_id,
                user_id,
                None,
                ip_address,
            )
            .await
            .or_raise(make_error)?;
        }

        Ok(revision_output)
    }

    pub async fn undo(
        ctx: &ServiceContext<'_>,
        UndoPage {
            site_id,
            page,
            last_revision_id,
            revision_number,
            revision_comments: comments,
            user_id,
            ip_address,
        }: UndoPage<'_>,
    ) -> Result<Option<EditPageOutput>> {
        let txn = ctx.transaction();
        let PageModel {
            page_id,
            page_category_id: category_id,
            latest_revision_id,
            ..
        } = Self::get(ctx, site_id, page)
            .await
            .or_raise(|| Error::new("failed to undo page revision", ErrorType::Page))?;
        let id = PageId {
            site_id,
            category_id,
            page_id,
        };
        let make_error = || {
            Error::new(
                format!(
                    "failed to undo revision {revision_number} for page ID {page_id}"
                ),
                ErrorType::Page,
            )
        };
        let locked_page = Self::get_direct_optional_for_update(ctx, page_id, false)
            .await
            .or_raise(make_error)?;
        if locked_page.is_none() {
            bail!(Error::new(
                format!("page ID {page_id} was deleted before the undo could proceed"),
                ErrorType::Page,
            ));
        }
        PageLockService::require_write_allowed_for_page(
            ctx,
            locked_page
                .as_ref()
                .expect("locked page presence was checked"),
            user_id,
        )
        .await?;

        if revision_number < 1 {
            bail!(Error::new(
                "cannot undo the first page revision".to_owned(),
                ErrorType::PageUndoConflict,
            ));
        }
        let (target_revision, previous_revision, last_revision) = (
            PageRevisionService::get(
                ctx,
                GetPageRevision {
                    site_id,
                    page_id,
                    revision_number,
                },
            )
            .await,
            PageRevisionService::get(
                ctx,
                GetPageRevision {
                    site_id,
                    page_id,
                    revision_number: revision_number - 1,
                },
            )
            .await,
            PageRevisionService::get_latest(ctx, site_id, page_id).await,
        );
        let target_revision = target_revision.or_raise(make_error)?;
        let previous_revision = previous_revision.or_raise(make_error)?;
        let last_revision = last_revision.or_raise(make_error)?;
        check_last_revision(Some(&last_revision), latest_revision_id, last_revision_id)
            .or_raise(make_error)?;

        let undo_conflict = |field: &str| {
            Error::new(
                format!("revision {revision_number} cannot be undone cleanly: {field}"),
                ErrorType::PageUndoConflict,
            )
        };
        for field in ["wikitext", "title", "alt_title", "tags", "slug"] {
            if target_revision.hidden.iter().any(|hidden| hidden == field)
                || previous_revision
                    .hidden
                    .iter()
                    .any(|hidden| hidden == field)
                || last_revision.hidden.iter().any(|hidden| hidden == field)
            {
                bail!(undo_conflict(field));
            }
        }
        if target_revision.slug != previous_revision.slug {
            bail!(undo_conflict("slug changes are not reversible by undo"));
        }
        if target_revision
            .changes
            .iter()
            .any(|change| change == "parent")
        {
            bail!(undo_conflict("parent changes are not reversible by undo"));
        }

        let target_wikitext = TextService::get(ctx, &target_revision.wikitext_hash)
            .await
            .or_raise(make_error)?;
        let previous_wikitext = TextService::get(ctx, &previous_revision.wikitext_hash)
            .await
            .or_raise(make_error)?;
        let latest_wikitext = TextService::get(ctx, &last_revision.wikitext_hash)
            .await
            .or_raise(make_error)?;
        let merged_wikitext =
            match diffy::merge(&target_wikitext, &latest_wikitext, &previous_wikitext) {
                Ok(wikitext) => wikitext,
                Err(_) => bail!(undo_conflict("wikitext has conflicting later edits")),
            };
        check_page_source_length_with_limit(
            &merged_wikitext,
            effective_max_page_source_length(
                locked_page
                    .as_ref()
                    .and_then(|page_model| page_model.max_source_length_override),
            ),
        )?;

        macro_rules! undo_scalar {
            ($field:ident) => {
                if target_revision.$field != previous_revision.$field {
                    if last_revision.$field != target_revision.$field {
                        bail!(undo_conflict(stringify!($field)));
                    }
                    Maybe::Set(previous_revision.$field.clone())
                } else {
                    Maybe::Set(last_revision.$field.clone())
                }
            };
        }
        let title = undo_scalar!(title);
        let alt_title = undo_scalar!(alt_title);
        let tags = undo_scalar!(tags);

        let revision_input = CreatePageRevision {
            user_id,
            revision_type: PageRevisionType::Undo,
            comments,
            body: CreatePageRevisionBody {
                wikitext: Maybe::Set(merged_wikitext),
                title,
                alt_title,
                secondary_title: Maybe::Unset,
                tags,
                slug: Maybe::Unset,
                parent_changed: false,
            },
        };
        let persisted_revision =
            PageRevisionService::create(ctx, id, revision_input, last_revision)
                .await
                .map_err(|error| {
                    raise_if_revision_insert_conflict(
                        error,
                        last_revision_id,
                        ErrorType::NotLatestRevisionId,
                    )
                })
                .or_raise(make_error)?;
        if persisted_revision.is_some() {
            PageEditLockService::kill_conflicting_live(
                ctx,
                page_id,
                PageEditLockMode::Page,
                None,
            )
            .await
            .or_raise(make_error)?;
        }
        let latest_revision_id = match persisted_revision {
            Some(ref revision) => ActiveValue::Set(Some(revision.output.revision_id)),
            None => ActiveValue::NotSet,
        };
        let page = page::ActiveModel {
            page_id: Set(page_id),
            updated_at: Set(Some(now())),
            latest_revision_id,
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;
        assert_latest_revision(&page);
        let revision_output = match persisted_revision {
            Some(revision) => Some(
                PageRevisionService::apply_followups(ctx, id, revision)
                    .await
                    .or_raise(make_error)?,
            ),
            None => None,
        };
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageUndo {
                site_id,
                page_id,
                user_id,
                revision_id: revision_output.ref_map(|output| output.revision_id),
                revision_number,
            },
        )
        .await
        .or_raise(make_error)?;
        if let Some(ref output) = revision_output {
            RevertMonitorService::check_reversion(
                ctx,
                site_id,
                page_id,
                output.revision_id,
                user_id,
                None,
                ip_address,
            )
            .await
            .or_raise(make_error)?;
        }
        Ok(revision_output)
    }

    pub async fn set_layout(
        ctx: &ServiceContext<'_>,
        SetPageLayout {
            site_id,
            page_id,
            layout,
            user_id,
            ip_address,
        }: SetPageLayout,
    ) -> Result<()> {
        debug!("Setting page layout for site ID {site_id} page ID {page_id}");

        let make_error = || {
            Error::new(
                format!(
                    "failed to set layout for page ID {} in site ID {}, performed by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let txn = ctx.transaction();
        let new_layout = layout.map(|l| str!(l.value()));
        let model = page::ActiveModel {
            page_id: Set(page_id),
            layout: Set(new_layout.clone()),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        // The compiled body of the latest revision was rendered under the
        // previous layout, and rendering is layout-dependent (for instance,
        // the Redirect module executes under the Wikidot layout but stays
        // literal under the Wikijump layout). Re-render in place so the
        // stored body matches the new layout; the page view serves the
        // stored body and does not notice layout changes on its own.
        if page.layout != new_layout
            && page.latest_revision_id.is_some()
            && page.deleted_at.is_none()
        {
            PageRevisionService::rerender(
                ctx,
                PageId::from_page_model(&page),
                RerenderDepth::default(),
                RerenderType::Full,
            )
            .await
            .or_raise(make_error)?;
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLayoutUpdate {
                user_id,
                site_id,
                page_id,
                layout,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn set_rating_disabled(
        ctx: &ServiceContext<'_>,
        SetPageRatingDisabled {
            site_id,
            page_id,
            rating_disabled,
            user_id,
            ip_address,
        }: SetPageRatingDisabled,
    ) -> Result<()> {
        debug!(
            "Setting page rating disabled for site ID {site_id} page ID {page_id} to {rating_disabled}"
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to set rating disabled for page ID {} in site ID {}, performed by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let txn = ctx.transaction();
        let model = page::ActiveModel {
            page_id: Set(page_id),
            rating_disabled: Set(rating_disabled),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageRatingUpdate {
                user_id,
                site_id,
                page_id,
                disabled: rating_disabled,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn set_restrictions(
        ctx: &ServiceContext<'_>,
        SetPageRestrictions {
            site_id,
            page_id,
            source_restricted,
            history_restricted,
            user_id,
            ip_address,
        }: SetPageRestrictions,
    ) -> Result<()> {
        debug!(
            "Setting page restrictions for site ID {site_id} page ID {page_id} to source={source_restricted} history={history_restricted}"
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to set restrictions for page ID {} in site ID {}, performed by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let txn = ctx.transaction();
        let model = page::ActiveModel {
            page_id: Set(page_id),
            source_restricted: Set(source_restricted),
            history_restricted: Set(history_restricted),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        if page.source_restricted != source_restricted
            || page.history_restricted != history_restricted
        {
            OutdateService::outdate_include_visibility(ctx, site_id, Some(page_id))
                .await?;
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageRestrictionUpdate {
                user_id,
                site_id,
                page_id,
                source_restricted,
                history_restricted,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn set_visibility_policy(
        ctx: &ServiceContext<'_>,
        SetPageVisibilityPolicy {
            site_id,
            page_id,
            visibility_policy,
            user_id,
            ip_address: _,
        }: SetPageVisibilityPolicy,
    ) -> Result<crate::types::PageVisibilityPolicy> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to set visibility policy for page ID {page_id} in site ID {site_id}, performed by user ID {user_id}"
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let model = page::ActiveModel {
            page_id: Set(page_id),
            visibility_policy: Set(visibility_policy),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(ctx.transaction()).await.or_raise(make_error)?;

        if page.visibility_policy != visibility_policy {
            OutdateService::outdate_include_visibility(ctx, site_id, Some(page_id))
                .await?;
        }

        Ok(visibility_policy)
    }

    pub async fn check_empty_page_policy(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: Option<i64>,
        user_id: i64,
        wikitext: &str,
        confirm_empty: bool,
    ) -> Result<()> {
        if !wikitext.trim().is_empty() {
            return Ok(());
        }
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let (is_existing_page, can_delete_page) = match page_id {
            Some(pid) => {
                let page = Self::get_direct_optional(ctx, pid, false).await?;
                let can_delete = match page {
                    Some(ref page) => PermissionService::check_user_can_act_on_page(
                        ctx,
                        Some(user_id),
                        page,
                        Action::Delete,
                    )
                    .await
                    .unwrap_or(false),
                    None => false,
                };
                (true, can_delete)
            }
            None => (false, false),
        };
        validate_empty_page_policy(
            wikitext,
            site.deny_empty_pages,
            confirm_empty,
            is_existing_page,
            can_delete_page,
        )
    }

    pub async fn list_user_page_history(
        ctx: &ServiceContext<'_>,
        ListUserPageHistory {
            user_id,
            site_id,
            include_deleted,
            limit,
            offset,
        }: ListUserPageHistory,
    ) -> Result<UserPageHistoryOutput> {
        let make_error = || {
            Error::new(
                format!("failed to list page history for user ID {user_id}"),
                ErrorType::Page,
            )
        };
        let limit = limit.unwrap_or(50).clamp(1, 200);
        let offset = offset.unwrap_or(0);

        let mut rev_query = PageRevision::find()
            .filter(page_revision::Column::UserId.eq(user_id))
            .filter(page_revision::Column::RevisionNumber.eq(0))
            .order_by_desc(page_revision::Column::CreatedAt);
        if let Some(site_id) = site_id {
            rev_query = rev_query.filter(page_revision::Column::SiteId.eq(site_id));
        }

        let first_revs = rev_query
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if first_revs.is_empty() {
            return Ok(UserPageHistoryOutput {
                user_id,
                total_count: 0,
                entries: Vec::new(),
            });
        }

        let page_ids: Vec<i64> = first_revs.iter().map(|rev| rev.page_id).collect();
        let pages: std::collections::HashMap<i64, PageModel> = Page::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|p| (p.page_id, p))
            .collect();

        let mut all_entries = Vec::new();
        for rev in first_revs {
            let Some(page) = pages.get(&rev.page_id) else {
                continue;
            };
            if !include_deleted && page.deleted_at.is_some() {
                continue;
            }
            all_entries.push(build_user_page_history_entry(
                page.page_id,
                page.site_id,
                page.slug.clone(),
                rev.title,
                page.created_at,
                page.deleted_at,
            ));
        }

        let total_count = all_entries.len() as u64;
        let entries = all_entries
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();

        Ok(UserPageHistoryOutput {
            user_id,
            total_count,
            entries,
        })
    }

    pub async fn get_bot_access(
        ctx: &ServiceContext<'_>,
        GetPageBotAccess { site_id, page_id }: GetPageBotAccess,
    ) -> Result<GetPageBotAccessOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get bot access label for page ID {} in site ID {}",
                    page_id, site_id,
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        let policy = match page.bot_access.as_deref() {
            Some(raw) => Some(BotAccessPolicy::parse(raw).or_raise(make_error)?),
            None => None,
        };

        Ok(GetPageBotAccessOutput {
            page_id,
            bot_access: page.bot_access,
            policy,
        })
    }

    pub async fn set_bot_access(
        ctx: &ServiceContext<'_>,
        SetPageBotAccess {
            site_id,
            page_id,
            bot_access,
            user_id,
            ip_address,
        }: SetPageBotAccess,
    ) -> Result<GetPageBotAccessOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to set bot access label for page ID {} in site ID {}, performed by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let policy = match bot_access.as_deref().map(str::trim) {
            Some(raw) if !raw.is_empty() => Some(BotAccessPolicy::parse(raw)?),
            _ => None,
        };
        let canonical = policy.as_ref().map(BotAccessPolicy::canonical_string);

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let txn = ctx.transaction();
        let model = page::ActiveModel {
            page_id: Set(page_id),
            bot_access: Set(canonical.clone()),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageBotAccessUpdate {
                user_id,
                site_id,
                page_id,
                bot_access: canonical.as_deref(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(GetPageBotAccessOutput {
            page_id,
            bot_access: canonical,
            policy,
        })
    }

    pub async fn get_length_extension(
        ctx: &ServiceContext<'_>,
        GetPageLengthExtension { site_id, page_id }: GetPageLengthExtension,
    ) -> Result<PageLengthExtensionOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get page length extension for page ID {page_id} in site ID {site_id}"
                ),
                ErrorType::Page,
            )
        };
        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        Ok(PageLengthExtensionOutput {
            page_id,
            default_max_source_length: MAX_PAGE_SOURCE_LENGTH,
            max_source_length_override: page.max_source_length_override,
            effective_max_source_length: effective_max_page_source_length(
                page.max_source_length_override,
            ),
        })
    }

    pub async fn set_length_extension(
        ctx: &ServiceContext<'_>,
        SetPageLengthExtension {
            site_id,
            page_id,
            max_source_length_override,
            user_id,
            ip_address,
        }: SetPageLengthExtension,
    ) -> Result<PageLengthExtensionOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to set page length extension for page ID {page_id} in site ID {site_id}, performed by user ID {user_id}"
                ),
                ErrorType::Page,
            )
        };
        let validated = validate_page_length_extension(max_source_length_override)?;
        let _page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        let txn = ctx.transaction();
        let model = page::ActiveModel {
            page_id: Set(page_id),
            max_source_length_override: Set(validated),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLengthExtensionUpdate {
                user_id,
                site_id,
                page_id,
                max_source_length_override: validated,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(PageLengthExtensionOutput {
            page_id,
            default_max_source_length: MAX_PAGE_SOURCE_LENGTH,
            max_source_length_override: validated,
            effective_max_source_length: effective_max_page_source_length(validated),
        })
    }

    pub async fn set_license(
        ctx: &ServiceContext<'_>,
        SetPageLicense {
            site_id,
            page_id,
            license,
            license_other,
            user_id,
            ip_address,
        }: SetPageLicense,
    ) -> Result<()> {
        debug!("Setting page license for site ID {site_id} page ID {page_id}");

        let make_error = || {
            Error::new(
                format!(
                    "failed to set license for page ID {} in site ID {}, performed by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let (license, license_other) = validate_wikidot_license_override(
            license.as_deref(),
            license_other.as_deref(),
        )
        .or_raise(make_error)?;

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let txn = ctx.transaction();
        let model = page::ActiveModel {
            page_id: Set(page_id),
            license: Set(license.clone()),
            license_other: Set(license_other.clone()),
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageLicenseUpdate {
                user_id,
                site_id,
                page_id,
                license: license.as_deref(),
                license_other: license_other.as_deref(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn get_license(
        ctx: &ServiceContext<'_>,
        GetPageLicense { site_id, page_id }: GetPageLicense,
    ) -> Result<GetPageLicenseOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get license for page ID {} in site ID {}",
                    page_id, site_id,
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;

        Ok(GetPageLicenseOutput {
            page_id,
            license: page.license,
            license_other: page.license_other,
        })
    }

    pub async fn set_theme(
        ctx: &ServiceContext<'_>,
        SetPageTheme {
            site_id,
            page_id,
            theme,
            user_id,
            ip_address,
        }: SetPageTheme,
    ) -> Result<()> {
        debug!("Setting page theme for site ID {site_id} page ID {page_id}");
        theme.validate()?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to set theme for page ID {} in site ID {}, performed by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::Page,
            )
        };

        let page = Self::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let previous_fields = PageThemeFields {
            theme_kind: page.theme_kind.as_str(),
            theme_builtin_id: page.theme_builtin_id,
            theme_external_url: page.theme_external_url.as_deref(),
            theme_custom_css: page.theme_custom_css.as_deref(),
        };
        let storage = theme.to_storage();
        let changed_fields = PageThemeFields {
            theme_kind: storage.kind,
            theme_builtin_id: storage.builtin_id,
            theme_external_url: storage.external_url,
            theme_custom_css: storage.custom_css,
        };

        let txn = ctx.transaction();
        let model = page::ActiveModel {
            page_id: Set(page_id),
            theme_kind: Set(str!(storage.kind)),
            theme_builtin_id: Set(storage.builtin_id),
            theme_external_url: Set(storage.external_url.map(ToOwned::to_owned)),
            theme_custom_css: Set(storage.custom_css.map(ToOwned::to_owned)),
            ..Default::default()
        };
        model.update(txn).await.or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageThemeUpdate {
                user_id,
                site_id,
                page_id,
                previous_fields,
                changed_fields,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    #[inline]
    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<PageModel> {
        find_or_error!(Self::get_optional(ctx, site_id, reference), "page", Page)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Option<PageModel>> {
        Self::get_optional_impl(ctx, site_id, reference, true).await
    }

    pub async fn get_optional_including_foreign_snapshots(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Option<PageModel>> {
        Self::get_optional_impl(ctx, site_id, reference, false).await
    }

    async fn get_optional_impl(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
        filter_foreign_snapshots: bool,
    ) -> Result<Option<PageModel>> {
        let txn = ctx.transaction();
        let page = {
            let condition = match reference {
                Reference::Id(id) => page::Column::PageId.eq(id),
                Reference::Slug(slug) => page::Column::Slug.eq(trim_default(&slug)),
            };

            let mut condition = Condition::all()
                .add(condition)
                .add(page::Column::SiteId.eq(site_id))
                .add(page::Column::DeletedAt.is_null());
            if filter_foreign_snapshots {
                condition = condition.add(exclude_foreign_snapshots(site_id));
            }

            Page::find()
                .filter(condition)
                .one(txn)
                .await
                .or_raise(|| Error::new("failed to get page", ErrorType::Page))?
        };

        Ok(page)
    }

    pub async fn get_deleted_by_slug(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
    ) -> Result<Vec<PageModel>> {
        let txn = ctx.transaction();
        let pages = {
            Page::find()
                .filter(
                    Condition::all()
                        .add(page::Column::Slug.eq(trim_default(slug)))
                        .add(page::Column::SiteId.eq(site_id))
                        .add(page::Column::DeletedAt.is_not_null()),
                )
                .order_by_desc(page::Column::CreatedAt)
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to get deleted page '{}' in site ID {}",
                            slug, site_id,
                        ),
                        ErrorType::Page,
                    )
                })?
        };

        Ok(pages)
    }

    /// Every incarnation of a slug, live or deleted, ordered ascending by
    /// `sort` with live incarnations last when sorting by deletion.
    pub async fn get_milestones(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
        sort: PageMilestoneSort,
    ) -> Result<Vec<PageModel>> {
        let txn = ctx.transaction();
        let pages = {
            Page::find()
                .filter(
                    Condition::all()
                        .add(page::Column::Slug.eq(trim_default(slug)))
                        .add(page::Column::SiteId.eq(site_id))
                        .add(Expr::cust(foreign_snapshot_exclusion_sql(
                            "page.page_id",
                            site_id,
                        ))),
                )
                .order_by_with_nulls(sort.into_column(), Order::Asc, NullOrdering::Last)
                .order_by_asc(page::Column::PageId)
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to get milestones for page '{}' in site ID {}",
                            slug, site_id,
                        ),
                        ErrorType::Page,
                    )
                })?
        };

        Ok(pages)
    }

    pub async fn get_id(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<i64> {
        match reference {
            Reference::Id(page_id) => Ok(page_id),
            Reference::Slug(slug) => {
                let slug: &str = slug.as_ref();
                let PageModel { page_id, .. } =
                    Self::get(ctx, site_id, Reference::Slug(cow!(slug)))
                        .await
                        .or_raise(|| {
                            Error::new(
                                format!(
                                    "failed to get ID of page '{}' in site ID {}",
                                    slug, site_id,
                                ),
                                ErrorType::Page,
                            )
                        })?;

                Ok(page_id)
            }
        }
    }

    pub async fn get_direct(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        allow_deleted: bool,
    ) -> Result<PageModel> {
        find_or_error!(
            Self::get_direct_optional(ctx, page_id, allow_deleted),
            "page",
            Page,
        )
    }

    pub async fn get_direct_optional(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        allow_deleted: bool,
    ) -> Result<Option<PageModel>> {
        let txn = ctx.transaction();
        let page = Page::find_by_id(page_id).one(txn).await.or_raise(|| {
            Error::new(
                format!(
                    "failed to get page ID {} directly (accept deleted {})",
                    page_id, allow_deleted,
                ),
                ErrorType::Page,
            )
        })?;

        if let Some(ref page) = page
            && !allow_deleted
            && page.deleted_at.is_some()
        {
            return Ok(None);
        }

        Ok(page)
    }

    pub async fn get_direct_optional_for_update(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        allow_deleted: bool,
    ) -> Result<Option<PageModel>> {
        let txn = ctx.transaction();
        let page = Page::find_by_id(page_id)
            .lock_exclusive()
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to lock page ID {} directly (accept deleted {})",
                        page_id, allow_deleted,
                    ),
                    ErrorType::Page,
                )
            })?;

        if let Some(ref page) = page
            && !allow_deleted
            && page.deleted_at.is_some()
        {
            return Ok(None);
        }

        Ok(page)
    }

    pub async fn get_pages(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        references: &[Reference<'_>],
    ) -> Result<Vec<PageModel>> {
        if references.is_empty() {
            return Ok(Vec::new());
        }
        info!(
            "Getting {} pages from references in site ID {}",
            references.len(),
            site_id,
        );

        let mut filter_ids = Vec::new();
        let mut filter_slugs = Vec::new();

        for reference in references {
            match reference {
                Reference::Id(id) => filter_ids.push(*id),
                Reference::Slug(slug) => filter_slugs.push(slug.as_ref()),
            }
        }

        let txn = ctx.transaction();
        let models = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add(page::Column::DeletedAt.is_null())
                    .add(
                        Condition::any()
                            .add(page::Column::PageId.is_in(filter_ids))
                            .add(page::Column::Slug.is_in(filter_slugs)),
                    ),
            )
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get a series of {} pages", references.len()),
                    ErrorType::Page,
                )
            })?;

        Ok(models)
    }

    pub async fn get_all(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category: Option<Reference<'_>>,
        deleted: Option<bool>,
        order: PageOrder,
    ) -> Result<Vec<PageModel>> {
        let txn = ctx.transaction();

        let make_error =
            || Error::new("failed to perform an all-site pages query", ErrorType::Page);

        let category_condition = match category {
            None => None,
            Some(category_reference) => {
                let PageCategoryModel { category_id, .. } =
                    CategoryService::get(ctx, site_id, category_reference)
                        .await
                        .or_raise(make_error)?;

                Some(page::Column::PageCategoryId.eq(category_id))
            }
        };

        let deleted_condition = match deleted {
            Some(true) => Some(page::Column::DeletedAt.is_not_null()),
            Some(false) => Some(page::Column::DeletedAt.is_null()),
            None => None,
        };

        let pages = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add_option(category_condition)
                    .add_option(deleted_condition),
            )
            .order_by(order.column.into_column(), order.direction)
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(pages)
    }

    async fn check_conflicts(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
        action: &str,
    ) -> Result<()> {
        let txn = ctx.transaction();

        if slug.is_empty() {
            bail!(Error::new(
                "cannot create page with empty slug",
                ErrorType::PageSlugEmpty,
            ));
        }

        let result = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add(page::Column::Slug.eq(slug))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "checking page conflicts for page '{}' on site ID {} failed",
                        slug, site_id,
                    ),
                    ErrorType::Page,
                )
            })?;

        match result {
            None => Ok(()),
            Some(page) => {
                error!(
                    "Page {} with slug '{}' already exists on site ID {}, cannot {}",
                    page.page_id, slug, site_id, action,
                );
                bail!(Error::new(
                    format!(
                        "cannot {} page '{}' on site ID {}, another page (ID {}) already exists",
                        action, slug, site_id, page.page_id,
                    ),
                    ErrorType::PageExists,
                ));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_filter<S: AsRef<str>>(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: Option<i64>,
        wikitext: Option<S>,
        title: Option<S>,
        alt_title: Option<S>,
        ip_address: IpAddr,
        override_requested: bool,
    ) -> Result<Vec<crate::services::filter::FilterFlag>> {
        info!("Checking page data against filters...");

        let make_error = || Error::new("filter verification failed", ErrorType::Page);

        let filter_matcher = FilterService::get_matcher(
            ctx,
            FilterClass::PlatformAndSite(site_id),
            FilterType::Page,
        )
        .await
        .or_raise(make_error)?;

        macro_rules! verify_optional {
            ($field:expr) => {
                async {
                    match $field {
                        None => Ok(Vec::new()),
                        Some(value) => {
                            let field = stringify!($field);
                            let value = value.as_ref();
                            let object = match page_id {
                                Some(id) => ObjectScope::Page(id),
                                None => ObjectScope::Other,
                            };

                            filter_matcher
                                .verify_or_override(
                                    ctx,
                                    field,
                                    value,
                                    object,
                                    Some(site_id),
                                    ip_address,
                                    override_requested,
                                )
                                .await
                                .or_raise(make_error)
                        }
                    }
                }
            };
        }

        let (result1, result2, result3) = join!(
            verify_optional!(title),
            verify_optional!(alt_title),
            verify_optional!(wikitext),
        );
        let (flags1, flags2, flags3) =
            raise_multiple!(result1, result2, result3; make_error);

        Ok([flags1, flags2, flags3].concat())
    }

    pub async fn check_user_permission(
        ctx: &ServiceContext<'_>,
        action: Action,
    ) -> Result<bool> {
        let make_error =
            || Error::new("failed to check user permissions for page", ErrorType::Page);

        let page_ref = ctx.request().page_reference().or_raise(make_error)?;
        let site_id = ctx.request().site_id().or_raise(make_error)?;

        Self::check_user_permission_for_page(ctx, site_id, page_ref.clone(), action)
            .await
            .or_raise(make_error)
    }

    pub async fn check_user_permission_for_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        action: Action,
    ) -> Result<bool> {
        let make_error =
            || Error::new("failed to check user permissions for page", ErrorType::Page);

        info!(
            "Checking edit permission for page {:?} in site ID {:?}",
            page_ref, site_id
        );

        let page_model = Self::get(ctx, site_id, page_ref.clone())
            .await
            .or_raise(make_error)?;

        PermissionService::can_user(
            ctx,
            Some(site_id),
            action,
            PermissionTarget::Page {
                page_id: page_model.page_id,
                category_id: page_model.page_category_id,
            },
        )
        .await
        .or_raise(make_error)
    }

    async fn ensure_category_creation_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_slug: &str,
        user_id: i64,
    ) -> Result<()> {
        if category_slug == "_default" {
            return Ok(());
        }
        let category_exists =
            CategoryService::get_optional(ctx, site_id, Reference::from(category_slug))
                .await?
                .is_some();
        if category_exists {
            return Ok(());
        }
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        if !site.restrict_new_category_creation {
            crate::services::CategoryPolicyService::check_creation_allowed(
                ctx,
                site_id,
                category_slug,
            )
            .await?;
            return Ok(());
        }
        let actor_is_moderator = user_id == crate::constants::ADMIN_USER_ID
            || user_id == crate::constants::SYSTEM_USER_ID
            || PermissionService::check_user_can_access_admin(
                ctx,
                Some(user_id),
                site_id,
            )
            .await?;
        check_new_category_creation_allowed(
            site.restrict_new_category_creation,
            category_exists,
            category_slug,
            actor_is_moderator,
        )?;
        Ok(())
    }

    async fn site_domains_for_policy(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<String>> {
        #[derive(Debug, sea_orm::FromQueryResult)]
        struct DomainRow {
            domain: String,
        }
        let rows = DomainRow::find_by_statement(sea_orm::Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            "SELECT domain FROM site_domain WHERE site_id = $1",
            [sea_orm::Value::from(site_id)],
        ))
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to load domains for site ID {site_id}"),
                ErrorType::Site,
            )
        })?;
        Ok(rows.into_iter().map(|r| r.domain).collect())
    }

    async fn actor_role_ids_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Vec<i64>> {
        #[derive(Debug, sea_orm::FromQueryResult)]
        struct RoleRow {
            role_id: i64,
        }
        let rows = RoleRow::find_by_statement(sea_orm::Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            "SELECT ur.role_id \
             FROM user_role ur \
             JOIN role r ON r.role_id = ur.role_id \
             WHERE ur.user_id = $1 AND r.site_id = $2",
            [sea_orm::Value::from(user_id), sea_orm::Value::from(site_id)],
        ))
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to load role IDs for user ID {user_id} on site ID {site_id}"
                ),
                ErrorType::Role,
            )
        })?;
        Ok(rows.into_iter().map(|r| r.role_id).collect())
    }

    #[allow(clippy::too_many_arguments)]
    async fn enforce_page_image_and_redirect_policies(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        redirect_policy: &CategoryRedirectPolicy,
        slug: &str,
        wikitext: &str,
        user_id: i64,
        bypass_filter: bool,
        confirm_redirect: bool,
    ) -> Result<Vec<String>> {
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let actor_is_admin = user_id == crate::constants::ADMIN_USER_ID
            || user_id == crate::constants::SYSTEM_USER_ID
            || PermissionService::check_user_can_access_admin(
                ctx,
                Some(user_id),
                site_id,
            )
            .await?;

        let image_limits = ImageSizeLimits {
            max_file_size_bytes: site.max_image_file_size_bytes,
            max_width: site.max_image_width,
            max_height: site.max_image_height,
        };
        if image_limits.is_configured() {
            enforce_embedded_image_limits(
                wikitext,
                image_limits,
                &std::collections::HashMap::new(),
                bypass_filter,
                actor_is_admin,
            )?;
        }

        let site_domains = Self::site_domains_for_policy(ctx, site_id).await?;
        if let Some(redirect_info) =
            inspect_redirect_module(wikitext, slug, &site_domains)
        {
            let role_ids = Self::actor_role_ids_for_site(ctx, site_id, user_id).await?;
            match evaluate_redirect_policy(
                Some(&redirect_info),
                redirect_policy,
                &role_ids,
                actor_is_admin,
                confirm_redirect,
            ) {
                RedirectPolicyDecision::Allowed => {}
                RedirectPolicyDecision::Denied { reason, is_offsite } => {
                    bail!(Error::new(
                        reason,
                        ErrorType::RedirectRestricted { is_offsite },
                    ));
                }
                RedirectPolicyDecision::ConfirmationRequired {
                    destination,
                    is_offsite,
                } => {
                    bail!(Error::new(
                        format!(
                            "redirect module to '{}' requires explicit confirmation before saving",
                            destination
                        ),
                        ErrorType::RedirectConfirmationRequired {
                            destination,
                            is_offsite,
                        },
                    ));
                }
            }
        }

        Ok(site_domains)
    }

    pub async fn lint_wikitext(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        wikitext: &str,
    ) -> Result<Vec<ContentLintDiagnostic>> {
        let site_domains = Self::site_domains_for_policy(ctx, site_id).await?;
        let mut text = wikitext.to_owned();
        ftml::preprocess(&mut text);
        let tokens = ftml::tokenize(&text);
        let page_info = ftml::data::PageInfo {
            page: std::borrow::Cow::Borrowed("lint-preview"),
            category: None,
            site: std::borrow::Cow::Borrowed("site"),
            title: std::borrow::Cow::Borrowed("Lint Preview"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: std::borrow::Cow::Borrowed("en"),
        };
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikijump,
        );
        let parse_outcome = ftml::parse_owned(tokens, &page_info, &settings);
        Ok(lint_wikitext(
            wikitext,
            &site_domains,
            parse_outcome.errors(),
        ))
    }

    pub async fn check_duplicate_titles(
        ctx: &ServiceContext<'_>,
        input: CheckDuplicateTitles,
    ) -> Result<DuplicateTitleCheckOutput> {
        let proposed = collect_normalized_proposed_titles(
            &input.title,
            input.alt_title.as_deref(),
            input.secondary_title.as_deref(),
        );
        if proposed.is_empty() {
            return Ok(DuplicateTitleCheckOutput::default());
        }

        #[derive(Debug, sea_orm::FromQueryResult)]
        struct DuplicateRow {
            site_id: i64,
            site_slug: String,
            site_name: String,
            page_id: i64,
            slug: String,
            title: String,
            alt_title: Option<String>,
            secondary_title: Option<String>,
        }

        let array_values: Vec<sea_orm::Value> =
            proposed.iter().cloned().map(sea_orm::Value::from).collect();
        let sql = if input.include_other_sites {
            "SELECT p.site_id, s.slug AS site_slug, s.name AS site_name, \
                    p.page_id, pr.slug, pr.title, pr.alt_title, pr.secondary_title \
             FROM page p \
             JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
             JOIN site s ON s.site_id = p.site_id \
             WHERE p.deleted_at IS NULL AND s.deleted_at IS NULL \
               AND (LOWER(TRIM(pr.title)) = ANY($1::TEXT[]) \
                 OR LOWER(TRIM(COALESCE(pr.alt_title, ''))) = ANY($1::TEXT[]) \
                 OR LOWER(TRIM(COALESCE(pr.secondary_title, ''))) = ANY($1::TEXT[])) \
             ORDER BY (p.site_id = $2) DESC, p.page_id ASC \
             LIMIT 100"
        } else {
            "SELECT p.site_id, s.slug AS site_slug, s.name AS site_name, \
                    p.page_id, pr.slug, pr.title, pr.alt_title, pr.secondary_title \
             FROM page p \
             JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
             JOIN site s ON s.site_id = p.site_id \
             WHERE p.deleted_at IS NULL AND s.deleted_at IS NULL AND p.site_id = $2 \
               AND (LOWER(TRIM(pr.title)) = ANY($1::TEXT[]) \
                 OR LOWER(TRIM(COALESCE(pr.alt_title, ''))) = ANY($1::TEXT[]) \
                 OR LOWER(TRIM(COALESCE(pr.secondary_title, ''))) = ANY($1::TEXT[])) \
             ORDER BY p.page_id ASC \
             LIMIT 100"
        };

        let rows =
            DuplicateRow::find_by_statement(sea_orm::Statement::from_sql_and_values(
                ctx.transaction().get_database_backend(),
                sql,
                [
                    sea_orm::Value::Array(
                        sea_orm::sea_query::ArrayType::String,
                        Some(Box::new(array_values)),
                    ),
                    sea_orm::Value::from(input.site_id),
                ],
            ))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to check duplicate titles for site ID {}",
                        input.site_id
                    ),
                    ErrorType::Page,
                )
            })?;

        let candidates = rows
            .into_iter()
            .map(|row| {
                let matched_field = if proposed.contains(&row.title.trim().to_lowercase())
                {
                    MatchedTitleField::Title
                } else if row
                    .alt_title
                    .as_deref()
                    .is_some_and(|v| proposed.contains(&v.trim().to_lowercase()))
                {
                    MatchedTitleField::AltTitle
                } else {
                    MatchedTitleField::SecondaryTitle
                };
                DuplicateTitleMatch {
                    site_id: row.site_id,
                    site_slug: row.site_slug,
                    site_name: row.site_name,
                    page_id: row.page_id,
                    slug: row.slug,
                    title: row.title,
                    alt_title: row.alt_title,
                    secondary_title: row.secondary_title,
                    matched_field,
                }
            })
            .collect();

        Ok(classify_duplicate_title_matches(
            input.site_id,
            input.exclude_page_id,
            candidates,
        ))
    }
}

struct LeaseSaveDecision {
    lock_recreated: bool,
    release_row_id: i64,
}

pub(super) fn check_last_revision(
    last_revision_model: Option<&PageRevisionModel>,
    page_latest_revision_id: Option<i64>,
    arg_last_revision_id: i64,
) -> Result<()> {
    let latest_revision_id = match last_revision_model {
        Some(model) => model.revision_id,
        None => page_latest_revision_id.expect("Page row has NULL latest_revision_id"),
    };

    if latest_revision_id != arg_last_revision_id {
        error!(
            "Latest revision ID is {}, but user argument has ID {}",
            latest_revision_id, arg_last_revision_id,
        );
        bail!(Error::new(
            format!(
                "last revision verification failed, actual last revision ID {}, but user passed in ID {}",
                latest_revision_id, arg_last_revision_id,
            ),
            ErrorType::NotLatestRevisionId,
        ));
    }

    Ok(())
}

fn raise_if_revision_insert_conflict(
    error: ExnError,
    arg_last_revision_id: i64,
    conflict_type: ErrorType,
) -> ExnError {
    fn is_revision_insert_conflict(frame: &Frame) -> bool {
        frame
            .error()
            .downcast_ref::<DbErr>()
            .is_some_and(|db_error| match db_error.sql_err() {
                Some(SqlErr::UniqueConstraintViolation(message)) => {
                    message.contains("page_revision_page_id_site_id_revision_number_key")
                }
                _ => db_error.to_string().contains("deadlock detected"),
            })
            || frame.children().iter().any(is_revision_insert_conflict)
    }

    if is_revision_insert_conflict(error.frame()) {
        error.raise(Error::new(
            format!(
                "last revision verification failed, a revision newer than ID {} was created concurrently",
                arg_last_revision_id,
            ),
            conflict_type,
        ))
    } else {
        error
    }
}

fn assert_latest_revision(page: &PageModel) {
    assert!(
        page.latest_revision_id.is_some(),
        "Page ID {} (slug '{}', site ID {}) has a NULL latest_revision_id column!",
        page.page_id,
        page.slug,
        page.site_id,
    );
}

pub(crate) fn validate_empty_page_policy(
    wikitext: &str,
    deny_empty_pages: bool,
    confirm_empty: bool,
    is_existing_page: bool,
    can_delete_page: bool,
) -> Result<()> {
    if !wikitext.trim().is_empty() {
        return Ok(());
    }
    if deny_empty_pages {
        let message = if is_existing_page && can_delete_page {
            "this site does not allow blank pages; use page deletion to remove this page instead"
        } else {
            "this site does not allow creating or saving empty pages"
        };
        bail!(Error::new(message, ErrorType::PageEmptyDenied));
    }
    if !confirm_empty {
        let message = if is_existing_page && can_delete_page {
            "saving a blank page requires explicit confirmation; if you intend to remove this page, use page deletion instead"
        } else {
            "saving a blank page requires explicit confirmation"
        };
        bail!(Error::new(
            message,
            ErrorType::PageEmptyConfirmationRequired
        ));
    }
    Ok(())
}

pub(crate) fn build_user_page_history_entry(
    page_id: i64,
    site_id: i64,
    slug: String,
    title: String,
    created_at: OffsetDateTime,
    deleted_at: Option<OffsetDateTime>,
) -> UserPageHistoryEntry {
    let is_deleted = deleted_at.is_some();
    UserPageHistoryEntry {
        page_id,
        site_id,
        slug,
        title,
        created_at,
        deleted_at,
        is_deleted,
        link_valid: !is_deleted,
    }
}

#[cfg(test)]
mod create_edit_tests;
#[cfg(test)]
mod lease_tests;
#[cfg(test)]
mod tests {
    use super::{
        CheckDuplicateTitles, DeletePage, DeletePageOutput, EditPage, EditPageBody,
        GetPageBotAccess, GetPageLengthExtension, GetPageLicense, IpAddr,
        ListUserPageHistory, MAX_PAGE_SOURCE_LENGTH, MatchedTitleField, PageModel,
        PageService, SetPageBotAccess, SetPageLayout, SetPageLengthExtension,
        SetPageLicense, SetPageRatingDisabled, SetPageRestrictions, SetPageTheme,
        SetPageVisibilityPolicy, build_user_page_history_entry, check_page_source_length,
        validate_empty_page_policy,
    };
    use crate::constants::SYSTEM_USER_ID;
    use crate::error::{ErrorType, Result, exn_any_error};
    use crate::models::{
        category_policy, page_category, page_hold, page_revision, relation, site,
    };
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{
        inserted_id_row, sample_category, sample_page, sample_revision,
        state_with_database,
    };
    use crate::services::render::LintCode;
    use crate::services::view::{CategoryRedirectPolicy, RedirectPolicy};
    use crate::services::{RequestContext, ServiceContext, ThemeSetting};
    use crate::types::{
        AccessPolicy, Action, BotAccessMode, License, PageMilestoneSort, PageOrder,
        PageVisibilityPolicy, Reference,
    };
    use sea_orm::{
        DatabaseConnection, DatabaseTransaction, DbBackend, DbErr, MockDatabase,
        MockExecResult, TransactionTrait, Value,
    };
    use std::collections::BTreeMap;
    use std::net::Ipv4Addr;
    use time::OffsetDateTime;

    #[test]
    fn page_source_length_at_max_is_accepted() {
        let source = "x".repeat(MAX_PAGE_SOURCE_LENGTH);
        assert!(check_page_source_length(&source).is_ok());
    }

    #[test]
    fn page_source_length_over_max_is_rejected() {
        let source = "x".repeat(MAX_PAGE_SOURCE_LENGTH + 1);
        assert!(check_page_source_length(&source).is_err());
    }

    #[test]
    fn page_source_length_counts_characters_not_bytes() {
        let source = "\u{3042}".repeat(MAX_PAGE_SOURCE_LENGTH);
        assert!(check_page_source_length(&source).is_ok());
        let source = "\u{3042}".repeat(MAX_PAGE_SOURCE_LENGTH + 1);
        assert!(check_page_source_length(&source).is_err());
    }

    #[test]
    fn page_length_extension_allows_approved_limit_and_enforces_ceiling() {
        use super::{
            MAX_EXTENDED_PAGE_SOURCE_LENGTH, check_page_source_length_with_limit,
            effective_max_page_source_length, validate_page_length_extension,
        };

        assert_eq!(
            effective_max_page_source_length(None),
            MAX_PAGE_SOURCE_LENGTH
        );
        assert_eq!(effective_max_page_source_length(Some(400_000)), 400_000);
        assert_eq!(
            effective_max_page_source_length(Some(9_999_999)),
            MAX_EXTENDED_PAGE_SOURCE_LENGTH
        );

        assert_eq!(validate_page_length_extension(None).unwrap(), None);
        assert_eq!(
            validate_page_length_extension(Some(500_000)).unwrap(),
            Some(500_000)
        );
        assert!(validate_page_length_extension(Some(0)).is_err());
        assert!(validate_page_length_extension(Some(100_000)).is_err());
        assert!(
            validate_page_length_extension(Some(
                (MAX_EXTENDED_PAGE_SOURCE_LENGTH + 1) as i32
            ))
            .is_err()
        );

        let extended_source = "a".repeat(MAX_PAGE_SOURCE_LENGTH + 500);
        assert!(check_page_source_length(&extended_source).is_err());
        assert!(
            check_page_source_length_with_limit(
                &extended_source,
                effective_max_page_source_length(Some(250_000))
            )
            .is_ok()
        );
    }

    #[test]
    fn empty_page_policy_denies_or_requires_confirmation() {
        assert!(validate_empty_page_policy("hello", true, false, false, false).is_ok());

        let denied = validate_empty_page_policy("   \n\t ", true, true, false, false)
            .expect_err("deny_empty_pages should reject even with confirmation");
        assert!(crate::error::exn_any_error(&denied, |err| {
            matches!(err.error_type, ErrorType::PageEmptyDenied)
        }));

        let confirm = validate_empty_page_policy("", false, false, true, true)
            .expect_err("blank page without confirmation should error");
        assert!(crate::error::exn_any_error(&confirm, |err| {
            matches!(err.error_type, ErrorType::PageEmptyConfirmationRequired)
        }));

        assert!(validate_empty_page_policy("", false, true, false, false).is_ok());
    }

    #[test]
    fn user_page_history_entry_marks_deleted_pages_with_invalid_links() {
        let active = build_user_page_history_entry(
            1,
            10,
            str!("scp-001"),
            str!("SCP-001"),
            OffsetDateTime::UNIX_EPOCH,
            None,
        );
        assert!(!active.is_deleted);
        assert!(active.link_valid);

        let deleted = build_user_page_history_entry(
            2,
            10,
            str!("scp-002"),
            str!("SCP-002"),
            OffsetDateTime::UNIX_EPOCH,
            Some(OffsetDateTime::UNIX_EPOCH),
        );
        assert!(deleted.is_deleted);
        assert!(!deleted.link_valid);
    }

    fn test_page() -> PageModel {
        sample_page()
    }

    fn audit_row() -> BTreeMap<String, Value> {
        BTreeMap::from([(str!("event_id"), Value::BigInt(Some(1)))])
    }

    fn empty<M>() -> Vec<M> {
        Vec::new()
    }

    async fn harness(
        db: MockDatabase,
    ) -> (ServerState, DatabaseTransaction, DatabaseConnection) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction, database)
    }

    fn transaction_statements(database: DatabaseConnection) -> Vec<String> {
        database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect()
    }

    fn site_model(
        deny_empty_pages: bool,
        restrict_new_category_creation: bool,
    ) -> site::Model {
        site::Model {
            site_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: str!("test-site"),
            name: str!("Test Site"),
            tagline: String::new(),
            description: String::new(),
            locale: str!("en"),
            default_page: str!("start"),
            top_bar_page: str!("nav:top"),
            side_bar_page: str!("nav:side"),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: str!("system:welcome"),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: false,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: false,
            forum_signatures_enabled: false,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: false,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: false,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id: Some(1),
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    fn duplicate_row(
        site_id: i64,
        page_id: i64,
        title: &str,
        alt_title: Option<&str>,
        secondary_title: Option<&str>,
    ) -> BTreeMap<String, Value> {
        BTreeMap::from([
            (str!("site_id"), Value::BigInt(Some(site_id))),
            (
                str!("site_slug"),
                Value::String(Some(format!("site-{site_id}"))),
            ),
            (
                str!("site_name"),
                Value::String(Some(format!("Site {site_id}"))),
            ),
            (str!("page_id"), Value::BigInt(Some(page_id))),
            (str!("slug"), Value::String(Some(format!("page-{page_id}")))),
            (str!("title"), Value::String(Some(str!(title)))),
            (
                str!("alt_title"),
                Value::String(alt_title.map(str::to_owned)),
            ),
            (
                str!("secondary_title"),
                Value::String(secondary_title.map(str::to_owned)),
            ),
        ])
    }

    fn layout_test_page(
        layout: Option<&str>,
        latest_revision_id: Option<i64>,
    ) -> PageModel {
        PageModel {
            page_id: 10,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            site_id: 1,
            latest_revision_id,
            page_category_id: 5,
            slug: str!("sample"),
            discussion_thread_id: None,
            layout: layout.map(str::to_owned),
            theme_kind: str!("inherit"),
            theme_builtin_id: None,
            theme_external_url: None,
            theme_custom_css: None,
            rating_disabled: false,
            source_restricted: false,
            history_restricted: false,
            visibility_policy: crate::types::PageVisibilityPolicy::Default,
            license: None,
            license_other: None,
            bot_access: None,
            base_theme_page_id: None,
            source_revision_count: None,
            history_import_mode: str!("none"),
            watchers_imported_at: None,
            max_source_length_override: None,
        }
    }

    /// Drives `PageService::set_layout` against a mock database and returns
    /// its result with every SQL statement it issued.
    ///
    /// The mock answers, in order: the page lookup, the layout update's
    /// RETURNING row, and then either the latest-revision lookup the
    /// re-render starts with (an empty result, so the re-render fails with
    /// "revision not found") or the audit insert's RETURNING row when no
    /// re-render is expected.
    async fn run_set_layout(
        page: PageModel,
        new_layout: Option<ftml::layout::Layout>,
        expect_rerender: bool,
    ) -> (crate::error::Result<()>, Vec<String>) {
        use crate::services::ServiceContext;
        use crate::services::context::test_state::state_with_database;
        use sea_orm::{DbBackend, MockDatabase, TransactionTrait};
        use std::collections::BTreeMap;

        let mut updated = page.clone();
        updated.layout = new_layout.map(|layout| str!(layout.value()));

        let mut database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page.clone()], [updated]]);
        if expect_rerender {
            database = database.append_query_results([Vec::<
                crate::models::page_revision::Model,
            >::new()]);
        } else {
            let audit_row = BTreeMap::from([("event_id", sea_orm::Value::from(1i64))]);
            database = database.append_query_results([[audit_row]]);
        }
        let database = database.into_connection();

        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result = PageService::set_layout(
            &ctx,
            SetPageLayout {
                site_id: page.site_id,
                page_id: page.page_id,
                layout: new_layout,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();

        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect();
        (result, statements)
    }

    #[tokio::test]
    async fn set_layout_rerenders_the_latest_revision_when_the_layout_changes() {
        let page = layout_test_page(Some("wikidot"), Some(20));
        let (result, statements) =
            run_set_layout(page, Some(ftml::layout::Layout::Wikijump), true).await;

        // The mock holds no revision row for the re-render to load, so the
        // re-render surfaces as an error; what matters here is that
        // set_layout attempted it, which the revision lookup proves.
        assert!(result.is_err(), "the re-render should have been attempted");
        assert!(
            statements
                .iter()
                .any(|sql| sql.contains("\"page_revision\"")),
            "expected a latest-revision lookup after the layout update: {statements:?}",
        );
    }

    #[tokio::test]
    async fn set_layout_skips_the_rerender_when_the_layout_is_unchanged() {
        let page = layout_test_page(Some("wikijump"), Some(20));
        let (result, statements) =
            run_set_layout(page, Some(ftml::layout::Layout::Wikijump), false).await;

        assert!(result.is_ok(), "set_layout should succeed");
        assert!(
            !statements
                .iter()
                .any(|sql| sql.contains("\"page_revision\"")),
            "no re-render should run when the layout does not change: {statements:?}",
        );
    }

    #[tokio::test]
    async fn set_layout_skips_the_rerender_without_a_revision() {
        let page = layout_test_page(Some("wikidot"), None);
        let (result, statements) =
            run_set_layout(page, Some(ftml::layout::Layout::Wikijump), false).await;

        assert!(result.is_ok(), "set_layout should succeed");
        assert!(
            !statements
                .iter()
                .any(|sql| sql.contains("\"page_revision\"")),
            "no re-render should run when the page has no revision: {statements:?}",
        );
    }

    #[tokio::test]
    async fn set_rating_disabled_updates_and_audits() {
        let page = test_page();
        let mut updated = page.clone();
        updated.rating_disabled = true;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        PageService::set_rating_disabled(
            &ctx,
            SetPageRatingDisabled {
                site_id: 1,
                page_id: 10,
                rating_disabled: true,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();

        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements
                .iter()
                .any(|sql| sql.contains("UPDATE \"page\"")
                    && sql.contains("rating_disabled")),
            "expected a rating update: {statements:?}",
        );
        assert!(
            statements
                .iter()
                .any(|sql| sql.contains("INSERT INTO \"audit_log\"")),
            "expected an audit insert: {statements:?}",
        );
    }

    #[tokio::test]
    async fn set_restrictions_outdates_only_when_a_restriction_changes() {
        let page = test_page();
        let mut updated = page.clone();
        updated.source_restricted = true;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page.clone()], [updated]])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([[audit_row()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        PageService::set_restrictions(
            &ctx,
            SetPageRestrictions {
                site_id: 1,
                page_id: 10,
                source_restricted: true,
                history_restricted: false,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements
                .iter()
                .any(|sql| sql.contains("\"page_connection\"")),
            "changed restrictions should look for include consumers: {statements:?}",
        );

        let mut restricted = test_page();
        restricted.source_restricted = true;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[restricted.clone()], [restricted]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        PageService::set_restrictions(
            &ctx,
            SetPageRestrictions {
                site_id: 1,
                page_id: 10,
                source_restricted: true,
                history_restricted: false,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            !statements
                .iter()
                .any(|sql| sql.contains("\"page_connection\"")),
            "unchanged restrictions should not outdate includes: {statements:?}",
        );
    }

    #[tokio::test]
    async fn set_visibility_policy_outdates_only_when_the_policy_changes() {
        let page = test_page();
        let mut updated = page.clone();
        updated.visibility_policy = PageVisibilityPolicy::MembersOnly;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([empty::<BTreeMap<String, Value>>()]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let policy = PageService::set_visibility_policy(
            &ctx,
            SetPageVisibilityPolicy {
                site_id: 1,
                page_id: 10,
                visibility_policy: PageVisibilityPolicy::MembersOnly,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        assert_eq!(policy, PageVisibilityPolicy::MembersOnly);
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements
                .iter()
                .any(|sql| sql.contains("\"page_connection\"")),
            "changed visibility should look for include consumers: {statements:?}",
        );

        let mut members_only = test_page();
        members_only.visibility_policy = PageVisibilityPolicy::MembersOnly;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[members_only.clone()], [members_only]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        PageService::set_visibility_policy(
            &ctx,
            SetPageVisibilityPolicy {
                site_id: 1,
                page_id: 10,
                visibility_policy: PageVisibilityPolicy::MembersOnly,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            !statements
                .iter()
                .any(|sql| sql.contains("\"page_connection\"")),
            "unchanged visibility should not outdate includes: {statements:?}",
        );
    }

    #[tokio::test]
    async fn metadata_setters_report_a_missing_page() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_rating_disabled(
            &ctx,
            SetPageRatingDisabled {
                site_id: 1,
                page_id: 99,
                rating_disabled: true,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to set rating disabled"));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_restrictions(
            &ctx,
            SetPageRestrictions {
                site_id: 1,
                page_id: 99,
                source_restricted: true,
                history_restricted: false,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to set restrictions"));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_visibility_policy(
            &ctx,
            SetPageVisibilityPolicy {
                site_id: 1,
                page_id: 99,
                visibility_policy: PageVisibilityPolicy::StaffOnly,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to set visibility policy")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_license(
            &ctx,
            SetPageLicense {
                site_id: 1,
                page_id: 99,
                license: Some(str!("copyright")),
                license_other: None,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to set license"));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_theme(
            &ctx,
            SetPageTheme {
                site_id: 1,
                page_id: 99,
                theme: ThemeSetting::Inherit,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to set theme"));
    }

    #[tokio::test]
    async fn bot_access_get_parses_stored_policy_and_rejects_invalid_storage() {
        let mut page = test_page();
        page.bot_access = Some(str!("nobots tagfixer/*,archiver"));
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[page]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::get_bot_access(
            &ctx,
            GetPageBotAccess {
                site_id: 1,
                page_id: 10,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.page_id, 10);
        assert_eq!(
            output.bot_access.as_deref(),
            Some("nobots tagfixer/*,archiver"),
        );
        let policy = output.policy.expect("stored policy should parse");
        assert_eq!(policy.mode, BotAccessMode::Deny);
        assert_eq!(policy.patterns, vec!["tagfixer/*", "archiver"]);

        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[test_page()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::get_bot_access(
            &ctx,
            GetPageBotAccess {
                site_id: 1,
                page_id: 10,
            },
        )
        .await
        .unwrap();
        assert!(output.bot_access.is_none());
        assert!(output.policy.is_none());

        let mut invalid = test_page();
        invalid.bot_access = Some(str!("sometimes"));
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[invalid]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::get_bot_access(
            &ctx,
            GetPageBotAccess {
                site_id: 1,
                page_id: 10,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to get bot access"));
    }

    #[tokio::test]
    async fn bot_access_set_canonicalizes_clears_and_rejects_invalid_input() {
        let page = test_page();
        let mut updated = page.clone();
        updated.bot_access = Some(str!("nobots tagfixer/*,archiver"));
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::set_bot_access(
            &ctx,
            SetPageBotAccess {
                site_id: 1,
                page_id: 10,
                bot_access: Some(str!(" NoBots tagfixer/*, archiver ")),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            output.bot_access.as_deref(),
            Some("nobots tagfixer/*,archiver"),
        );
        assert_eq!(
            output.policy.expect("policy should be returned").mode,
            BotAccessMode::Deny,
        );

        let mut page = test_page();
        page.bot_access = Some(str!("nobots *"));
        let mut updated = page.clone();
        updated.bot_access = None;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::set_bot_access(
            &ctx,
            SetPageBotAccess {
                site_id: 1,
                page_id: 10,
                bot_access: Some(str!("   ")),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        assert!(output.bot_access.is_none());
        assert!(output.policy.is_none());

        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_bot_access(
            &ctx,
            SetPageBotAccess {
                site_id: 1,
                page_id: 10,
                bot_access: Some(str!("sometimes")),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("invalid bot access directive"));
    }

    #[tokio::test]
    async fn length_extension_get_and_set_report_the_effective_limit() {
        let mut page = test_page();
        page.max_source_length_override = Some(400_000);
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[page]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::get_length_extension(
            &ctx,
            GetPageLengthExtension {
                site_id: 1,
                page_id: 10,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.page_id, 10);
        assert_eq!(output.default_max_source_length, MAX_PAGE_SOURCE_LENGTH);
        assert_eq!(output.max_source_length_override, Some(400_000));
        assert_eq!(output.effective_max_source_length, 400_000);

        let page = test_page();
        let mut updated = page.clone();
        updated.max_source_length_override = Some(500_000);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::set_length_extension(
            &ctx,
            SetPageLengthExtension {
                site_id: 1,
                page_id: 10,
                max_source_length_override: Some(500_000),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.max_source_length_override, Some(500_000));
        assert_eq!(output.effective_max_source_length, 500_000);

        let mut page = test_page();
        page.max_source_length_override = Some(500_000);
        let mut updated = page.clone();
        updated.max_source_length_override = None;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::set_length_extension(
            &ctx,
            SetPageLengthExtension {
                site_id: 1,
                page_id: 10,
                max_source_length_override: None,
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.max_source_length_override, None);
        assert_eq!(output.effective_max_source_length, MAX_PAGE_SOURCE_LENGTH,);

        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_length_extension(
            &ctx,
            SetPageLengthExtension {
                site_id: 1,
                page_id: 10,
                max_source_length_override: Some(100_000),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("page length extension"));
    }

    #[tokio::test]
    async fn license_get_and_set_round_trip_a_custom_override() {
        let mut page = test_page();
        page.license = Some(str!("other"));
        page.license_other = Some(str!("Custom terms"));
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[page]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::get_license(
            &ctx,
            GetPageLicense {
                site_id: 1,
                page_id: 10,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.page_id, 10);
        assert_eq!(output.license.as_deref(), Some("other"));
        assert_eq!(output.license_other.as_deref(), Some("Custom terms"));

        let page = test_page();
        let mut updated = page.clone();
        updated.license = Some(str!("other"));
        updated.license_other = Some(str!("Custom terms"));
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::set_license(
            &ctx,
            SetPageLicense {
                site_id: 1,
                page_id: 10,
                license: Some(str!("other")),
                license_other: Some(str!("Custom terms")),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();

        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_license(
            &ctx,
            SetPageLicense {
                site_id: 1,
                page_id: 10,
                license: None,
                license_other: Some(str!("orphaned description")),
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to set license"));
    }

    #[tokio::test]
    async fn set_theme_updates_storage_and_rejects_an_invalid_theme() {
        let page = test_page();
        let mut updated = page.clone();
        updated.theme_kind = str!("external");
        updated.theme_external_url = Some(str!("https://example.com/theme.css"));
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page], [updated]])
            .append_query_results([[audit_row()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        PageService::set_theme(
            &ctx,
            SetPageTheme {
                site_id: 1,
                page_id: 10,
                theme: ThemeSetting::External {
                    url: str!("https://example.com/theme.css"),
                },
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements
                .iter()
                .any(|sql| sql.contains("UPDATE \"page\"") && sql.contains("theme_kind")),
            "expected a theme update: {statements:?}",
        );

        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::set_theme(
            &ctx,
            SetPageTheme {
                site_id: 1,
                page_id: 10,
                theme: ThemeSetting::BuiltIn { id: 0 },
                user_id: crate::constants::SYSTEM_USER_ID,
                ip_address: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("invalid theme setting"));
    }

    #[tokio::test]
    async fn list_user_page_history_filters_pages_and_paginates() {
        let mut alpha_rev = sample_revision();
        alpha_rev.page_id = 10;
        alpha_rev.title = str!("Alpha");
        let mut beta_rev = sample_revision();
        beta_rev.revision_id = 21;
        beta_rev.page_id = 11;
        beta_rev.title = str!("Beta");
        let mut gamma_rev = sample_revision();
        gamma_rev.revision_id = 22;
        gamma_rev.page_id = 12;
        gamma_rev.title = str!("Gamma");
        let mut missing_rev = sample_revision();
        missing_rev.revision_id = 23;
        missing_rev.page_id = 99;
        missing_rev.title = str!("Missing");

        let alpha = test_page();
        let mut beta = test_page();
        beta.page_id = 11;
        beta.slug = str!("beta");
        beta.deleted_at = Some(OffsetDateTime::UNIX_EPOCH);
        let mut gamma = test_page();
        gamma.page_id = 12;
        gamma.slug = str!("gamma");

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                alpha_rev.clone(),
                beta_rev.clone(),
                gamma_rev.clone(),
                missing_rev.clone(),
            ]])
            .append_query_results([[alpha.clone(), beta.clone(), gamma.clone()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::list_user_page_history(
            &ctx,
            ListUserPageHistory {
                user_id: 7,
                site_id: None,
                include_deleted: false,
                limit: Some(1),
                offset: Some(1),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.user_id, 7);
        assert_eq!(output.total_count, 2);
        assert_eq!(output.entries.len(), 1);
        assert_eq!(output.entries[0].page_id, 12);
        assert_eq!(output.entries[0].slug, "gamma");
        assert_eq!(output.entries[0].title, "Gamma");
        assert!(output.entries[0].link_valid);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[alpha_rev, beta_rev, gamma_rev, missing_rev]])
            .append_query_results([[alpha, beta, gamma]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::list_user_page_history(
            &ctx,
            ListUserPageHistory {
                user_id: 7,
                site_id: Some(1),
                include_deleted: true,
                limit: Some(0),
                offset: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.total_count, 3);
        assert_eq!(output.entries.len(), 1);
        assert_eq!(output.entries[0].title, "Alpha");
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements[1].contains("\"site_id\""),
            "site filter should reach the revision query: {statements:?}",
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<crate::models::page_revision::Model>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::list_user_page_history(
            &ctx,
            ListUserPageHistory {
                user_id: 7,
                site_id: None,
                include_deleted: true,
                limit: None,
                offset: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.total_count, 0);
        assert!(output.entries.is_empty());
    }

    #[tokio::test]
    async fn check_empty_page_policy_uses_site_and_existing_page_state() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::check_empty_page_policy(&ctx, 1, None, 7, "content", false)
            .await
            .unwrap();

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(true, false)]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::check_empty_page_policy(&ctx, 1, None, 7, "  ", true)
            .await
            .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::PageEmptyDenied)
        }));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false, false)]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::check_empty_page_policy(&ctx, 1, None, 7, "", false)
            .await
            .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::PageEmptyConfirmationRequired)
        }));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false, false)]])
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::check_empty_page_policy(&ctx, 1, Some(99), 7, "", false)
            .await
            .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::PageEmptyConfirmationRequired)
        }));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false, false)]])
            .append_query_results([[test_page()]])
            .append_query_results([
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
            ]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::check_empty_page_policy(&ctx, 1, Some(10), 7, "", true)
            .await
            .unwrap();
    }

    #[test]
    fn empty_page_policy_points_delete_capable_authors_to_deletion() {
        let denied = validate_empty_page_policy("", true, true, true, true)
            .expect_err("denied empty page should error");
        assert!(denied.to_string().contains("use page deletion"));

        let confirm = validate_empty_page_policy("", false, false, true, true)
            .expect_err("unconfirmed empty page should error");
        assert!(confirm.to_string().contains("use page deletion instead"));
    }

    #[tokio::test]
    async fn page_lookups_cover_deleted_milestones_ids_and_locked_reads() {
        let mut deleted = test_page();
        deleted.deleted_at = Some(OffsetDateTime::UNIX_EPOCH);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted.clone()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let pages = PageService::get_deleted_by_slug(&ctx, 1, "sample")
            .await
            .unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].page_id, 10);

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[test_page(), deleted.clone()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let pages =
            PageService::get_milestones(&ctx, 1, "sample", PageMilestoneSort::Deletion)
                .await
                .unwrap();
        assert_eq!(pages.len(), 2);
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements[1].contains("wikidot_page_snapshot"),
            "milestones should exclude foreign snapshots: {statements:?}",
        );

        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert_eq!(
            PageService::get_id(&ctx, 1, Reference::Id(42))
                .await
                .unwrap(),
            42,
        );

        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[test_page()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert_eq!(
            PageService::get_id(&ctx, 1, Reference::Slug(cow!("sample")))
                .await
                .unwrap(),
            10,
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[deleted.clone()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page = PageService::get_direct_optional_for_update(&ctx, 10, false)
            .await
            .unwrap();
        assert!(page.is_none());
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements[1].contains("FOR UPDATE"),
            "locked read should request a row lock: {statements:?}",
        );

        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[test_page()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page = PageService::get_direct_optional_for_update(&ctx, 10, false)
            .await
            .unwrap()
            .expect("active page should be returned");
        assert_eq!(page.page_id, 10);
    }

    #[tokio::test]
    async fn get_pages_and_get_all_apply_reference_category_and_deleted_filters() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            PageService::get_pages(&ctx, 1, &[])
                .await
                .unwrap()
                .is_empty()
        );

        let mut other = test_page();
        other.page_id = 11;
        other.slug = str!("other");
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[test_page(), other]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let pages = PageService::get_pages(
            &ctx,
            1,
            &[Reference::Id(10), Reference::Slug(cow!("other"))],
        )
        .await
        .unwrap();
        assert_eq!(pages.len(), 2);
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements[1].contains("\"page_id\" IN")
                && statements[1].contains("\"slug\" IN"),
            "mixed references should filter by ID and slug: {statements:?}",
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_category("scp")]])
            .append_query_results([[test_page()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let pages = PageService::get_all(
            &ctx,
            1,
            Some(Reference::Slug(cow!("scp"))),
            Some(true),
            PageOrder::default(),
        )
        .await
        .unwrap();
        assert_eq!(pages.len(), 1);
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements[2].contains("\"page_category_id\"")
                && statements[2].contains("\"deleted_at\" IS NOT NULL"),
            "category and deleted filters should reach the page query: {statements:?}",
        );

        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[test_page()]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::get_all(&ctx, 1, None, None, PageOrder::default())
            .await
            .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            !statements[1].contains("\"deleted_at\" IS"),
            "unspecified deleted state should not filter: {statements:?}",
        );
    }

    #[tokio::test]
    async fn check_conflicts_rejects_empty_and_existing_slugs() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::check_conflicts(&ctx, 1, "", "create")
            .await
            .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::PageSlugEmpty)
        }));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::check_conflicts(&ctx, 1, "new-page", "create")
            .await
            .unwrap();

        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[test_page()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::check_conflicts(&ctx, 1, "sample", "create")
            .await
            .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::PageExists)
        }));
        assert!(error.to_string().contains("another page (ID 10)"));
    }

    #[tokio::test]
    async fn ensure_category_creation_allowed_applies_site_restriction() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::ensure_category_creation_allowed(&ctx, 1, "_default", 7)
            .await
            .unwrap();

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_category("scp")]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::ensure_category_creation_allowed(&ctx, 1, "scp", 7)
            .await
            .unwrap();

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_category::Model>()])
            .append_query_results([[site_model(false, false)]])
            .append_query_results([
                empty::<category_policy::Model>(),
                empty::<category_policy::Model>(),
            ]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::ensure_category_creation_allowed(&ctx, 1, "new-category", 7)
            .await
            .unwrap();

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_category::Model>()])
            .append_query_results([[site_model(false, true)]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PageService::ensure_category_creation_allowed(
            &ctx,
            1,
            "new-category",
            crate::constants::SYSTEM_USER_ID,
        )
        .await
        .unwrap();

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<page_category::Model>()])
            .append_query_results([[site_model(false, true)]])
            .append_query_results([
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
            ]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error =
            PageService::ensure_category_creation_allowed(&ctx, 1, "new-category", 7)
                .await
                .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::PageCategoryCreationRestricted)
        }));
    }

    #[tokio::test]
    async fn site_domains_and_actor_roles_load_policy_rows() {
        let domain =
            BTreeMap::from([(str!("domain"), Value::String(Some(str!("example.com"))))]);
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[domain]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert_eq!(
            PageService::site_domains_for_policy(&ctx, 1).await.unwrap(),
            vec!["example.com"],
        );

        let role = BTreeMap::from([(str!("role_id"), Value::BigInt(Some(9)))]);
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[role]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert_eq!(
            PageService::actor_role_ids_for_site(&ctx, 1, 7)
                .await
                .unwrap(),
            vec![9],
        );
    }

    #[tokio::test]
    async fn enforce_page_policies_checks_images_and_redirect_decisions() {
        let mut site = site_model(false, false);
        site.max_image_width = Some(100);
        let domain =
            BTreeMap::from([(str!("domain"), Value::String(Some(str!("example.com"))))]);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site.clone()]])
            .append_query_results([[domain.clone()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let domains = PageService::enforce_page_image_and_redirect_policies(
            &ctx,
            1,
            &CategoryRedirectPolicy::default(),
            "sample",
            "[[image photo.jpg width=\"50\"]]",
            crate::constants::SYSTEM_USER_ID,
            false,
            false,
        )
        .await
        .unwrap();
        assert_eq!(domains, vec!["example.com"]);

        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[site]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::enforce_page_image_and_redirect_policies(
            &ctx,
            1,
            &CategoryRedirectPolicy::default(),
            "sample",
            "[[image photo.jpg width=\"200\"]]",
            crate::constants::SYSTEM_USER_ID,
            false,
            false,
        )
        .await
        .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(err.error_type, ErrorType::ImageSizeLimitExceeded { .. })
        }));

        let role = BTreeMap::from([(str!("role_id"), Value::BigInt(Some(9)))]);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false, false)]])
            .append_query_results([[domain.clone()]])
            .append_query_results([[role.clone()]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::enforce_page_image_and_redirect_policies(
            &ctx,
            1,
            &CategoryRedirectPolicy {
                policy: RedirectPolicy::DisableAll,
                ..Default::default()
            },
            "sample",
            "[[module Redirect destination=\"target\"]]",
            crate::constants::SYSTEM_USER_ID,
            false,
            false,
        )
        .await
        .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(
                err.error_type,
                ErrorType::RedirectRestricted { is_offsite: false }
            )
        }));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false, false)]])
            .append_query_results([[domain]])
            .append_query_results([[role]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PageService::enforce_page_image_and_redirect_policies(
            &ctx,
            1,
            &CategoryRedirectPolicy {
                require_redirect_confirmation: true,
                ..Default::default()
            },
            "sample",
            "[[module Redirect destination=\"target\"]]",
            crate::constants::SYSTEM_USER_ID,
            false,
            false,
        )
        .await
        .unwrap_err();
        assert!(crate::error::exn_any_error(&error, |err| {
            matches!(
                err.error_type,
                ErrorType::RedirectConfirmationRequired { .. }
            )
        }));
    }

    #[tokio::test]
    async fn lint_wikitext_uses_the_site_domains() {
        let domain = BTreeMap::from([(
            str!("domain"),
            Value::String(Some(str!("scp-wiki.wikidot.com"))),
        )]);
        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[domain]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let diagnostics = PageService::lint_wikitext(
            &ctx,
            1,
            "Read [https://scp-wiki.wikidot.com/scp-173 The Sculpture] now.",
        )
        .await
        .unwrap();

        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, LintCode::ExternalLinkToSameSite);
        assert_eq!(
            diagnostics[0].suggestion.as_deref(),
            Some("[[[scp-173 | The Sculpture]]]"),
        );
    }

    #[tokio::test]
    async fn check_duplicate_titles_classifies_matches_by_site_and_field() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::check_duplicate_titles(
            &ctx,
            CheckDuplicateTitles {
                site_id: 1,
                title: str!("  "),
                alt_title: None,
                secondary_title: None,
                exclude_page_id: None,
                include_other_sites: true,
            },
        )
        .await
        .unwrap();
        assert!(output.same_site_matches.is_empty());
        assert!(output.other_site_matches.is_empty());

        let db = MockDatabase::new(DbBackend::Postgres).append_query_results([[
            duplicate_row(1, 10, " Alpha ", None, None),
            duplicate_row(2, 11, "Other", Some("beta"), None),
            duplicate_row(1, 12, "Other", None, Some("Gamma")),
            duplicate_row(1, 13, "Alpha", None, None),
        ]]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::check_duplicate_titles(
            &ctx,
            CheckDuplicateTitles {
                site_id: 1,
                title: str!("Alpha"),
                alt_title: Some(str!("Beta")),
                secondary_title: Some(str!("Gamma")),
                exclude_page_id: Some(13),
                include_other_sites: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.same_site_matches.len(), 2);
        assert_eq!(
            output.same_site_matches[0].matched_field,
            MatchedTitleField::Title,
        );
        assert_eq!(
            output.same_site_matches[1].matched_field,
            MatchedTitleField::SecondaryTitle,
        );
        assert_eq!(output.other_site_matches.len(), 1);
        assert_eq!(
            output.other_site_matches[0].matched_field,
            MatchedTitleField::AltTitle,
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[duplicate_row(1, 10, "Alpha", None, None)]]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::check_duplicate_titles(
            &ctx,
            CheckDuplicateTitles {
                site_id: 1,
                title: str!("Alpha"),
                alt_title: None,
                secondary_title: None,
                exclude_page_id: None,
                include_other_sites: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(output.same_site_matches.len(), 1);
        assert!(output.other_site_matches.is_empty());
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = transaction_statements(database);
        assert!(
            statements[1].contains("p.site_id = 1"),
            "same-site duplicate check should filter by site: {statements:?}",
        );
    }

    #[tokio::test]
    async fn check_user_permission_uses_request_page_and_site() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[test_page()]])
            .append_query_results([
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
            ]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            !PageService::check_user_permission_for_page(
                &ctx,
                1,
                Reference::Id(10),
                Action::Edit,
            )
            .await
            .unwrap()
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[test_page()]])
            .append_query_results([
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
                empty::<BTreeMap<String, Value>>(),
            ]);
        let (state, transaction, _) = harness(db).await;
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                session: None,
                user_id: Some(7),
                site_id: Some(1),
                page_reference: Some(Reference::Id(10)),
            });
        assert!(
            !PageService::check_user_permission(&ctx, Action::Edit)
                .await
                .unwrap()
        );
    }

    fn fragment(page_id: i64, slug: &str) -> PageModel {
        PageModel {
            page_id,
            slug: slug.to_owned(),
            ..test_page()
        }
    }

    fn revision_of(page: &PageModel, revision_id: i64) -> page_revision::Model {
        page_revision::Model {
            page_id: page.page_id,
            slug: page.slug.clone(),
            revision_id,
            ..sample_revision()
        }
    }

    /// Answers every query of a fragment cascade up to the fragments' row lock.
    fn cascade_until_fragment_locks(fragments: &[PageModel]) -> MockDatabase {
        let mut db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[test_page()]])
            .append_query_results([[site_model(false, false)]])
            .append_query_results([fragments.to_vec()]);
        if !fragments.is_empty() {
            db = db.append_query_results([empty::<PageModel>()]);
        }
        db.append_query_results([[revision_of(&test_page(), 20)]])
            .append_query_results([[test_page()]])
            .append_query_results([empty::<page_hold::Model>()])
            .append_query_results([[test_page()]])
            .append_query_results([empty::<relation::Model>()])
    }

    /// Answers the queries that write one page's deletion.
    fn append_deletion(db: MockDatabase, page: &PageModel) -> MockDatabase {
        let deleted = PageModel {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..page.clone()
        };
        db.append_query_results([empty::<PageModel>(), empty()])
            .append_query_results([[revision_of(page, 30)]])
            .append_query_results([[deleted]])
            .append_query_results([[audit_row()]])
            .append_query_results([empty::<PageModel>()])
    }

    async fn delete_with_fragments(
        db: MockDatabase,
    ) -> (Result<DeletePageOutput>, Vec<String>) {
        let done = MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        };
        let db = db.append_exec_results(vec![done; 10]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PageService::delete_with_fragment_override(
            &ctx,
            DeletePage {
                site_id: 1,
                page: Reference::Id(10),
                last_revision_id: 20,
                revision_comments: String::new(),
                user_id: SYSTEM_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                deletion_message: None,
            },
            Some(true),
        )
        .await;
        drop(ctx);
        drop(transaction);
        (output, transaction_statements(database))
    }

    #[tokio::test]
    async fn deleting_a_page_loads_and_clears_its_fragments_in_batches() {
        let fragments = [
            fragment(11, "fragment:a"),
            fragment(12, "fragment:b"),
            fragment(13, "fragment:deleted-meanwhile"),
        ];
        let mut db = cascade_until_fragment_locks(&fragments)
            .append_query_results([fragments[..2].to_vec()])
            .append_query_results([empty::<page_hold::Model>()])
            .append_query_results([[inserted_id_row("page_id", 12)]]);
        for page in &fragments[..2] {
            db = db
                .append_query_results([[page.clone()]])
                .append_query_results([empty::<relation::Model>()]);
        }
        db = db.append_query_results([[revision_of(&test_page(), 20)]]);
        db = append_deletion(db, &test_page())
            .append_query_results([empty::<relation::Model>()])
            .append_query_results([[
                revision_of(&fragments[0], 21),
                revision_of(&fragments[1], 22),
            ]]);
        for page in &fragments[..2] {
            db = append_deletion(db, page);
        }

        let (output, statements) = delete_with_fragments(db).await;
        let output = output.unwrap_or_else(|error| panic!("{error:?}\n{statements:#?}"));
        assert_eq!(output.deleted_fragment_page_ids, [11, 12]);
        for table in [
            "page_hold",
            "page_lock",
            "page_deletion_approval",
            "page_edit_lock",
        ] {
            let batched = statements
                .iter()
                .filter(|sql| {
                    sql.contains(&format!("\"{table}\"")) && sql.contains("IN (11, 12)")
                })
                .count();
            assert_eq!(batched, 1, "{table}: {statements:#?}");
        }
        let revision_batches = statements
            .iter()
            .filter(|sql| {
                sql.contains("DISTINCT ON") && sql.contains("\"page_revision\"")
            })
            .count();
        assert_eq!(revision_batches, 1, "{statements:#?}");
    }

    #[tokio::test]
    async fn deleting_a_page_without_fragments_skips_the_fragment_checks() {
        let db = cascade_until_fragment_locks(&[]);
        let db = append_deletion(
            db.append_query_results([[revision_of(&test_page(), 20)]]),
            &test_page(),
        )
        .append_query_results([empty::<relation::Model>()]);
        let (output, statements) = delete_with_fragments(db).await;
        let output = output.unwrap_or_else(|error| panic!("{error:?}\n{statements:#?}"));
        assert!(output.deleted_fragment_page_ids.is_empty());
        let holds = statements
            .iter()
            .filter(|sql| sql.contains("\"page_hold\""))
            .count();
        assert_eq!(holds, 1, "{statements:#?}");
    }

    #[tokio::test]
    async fn a_held_fragment_stops_the_cascade() {
        let fragments = [fragment(11, "fragment:a")];
        let hold = page_hold::Model {
            page_hold_id: 1,
            page_id: 11,
            site_id: 1,
            user_id: 5,
            reason: str!("review"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            lifted_at: None,
            lifted_by_user_id: None,
        };
        let db = cascade_until_fragment_locks(&fragments)
            .append_query_results([fragments.to_vec()])
            .append_query_results([[hold]])
            .append_query_results([empty::<PageModel>()]);
        let (output, statements) = delete_with_fragments(db).await;
        let error = output.expect_err("a held fragment must not be deleted");
        assert!(
            matches!(
                error.error_type,
                ErrorType::PageHoldActive {
                    page_hold_id: 1,
                    ..
                }
            ),
            "{error:?}\n{statements:#?}",
        );
    }

    #[tokio::test]
    async fn a_fragment_without_revisions_stops_the_cascade() {
        let fragments = [fragment(11, "fragment:a")];
        let db = cascade_until_fragment_locks(&fragments)
            .append_query_results([fragments.to_vec()])
            .append_query_results([empty::<page_hold::Model>()])
            .append_query_results([empty::<PageModel>()])
            .append_query_results([fragments.to_vec()])
            .append_query_results([empty::<relation::Model>()])
            .append_query_results([[revision_of(&test_page(), 20)]]);
        let db = append_deletion(db, &test_page())
            .append_query_results([empty::<relation::Model>()])
            .append_query_results([empty::<page_revision::Model>()]);
        let (output, statements) = delete_with_fragments(db).await;
        let error = output.expect_err("a fragment without revisions cannot be deleted");
        assert!(
            exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::PageRevisionNotFound)
            }),
            "{error:?}\n{statements:#?}",
        );
    }

    #[tokio::test]
    async fn edit_checks_the_lock_of_the_page_it_already_loaded() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![test_page()]])
            .append_query_errors([DbErr::Custom(str!("lock query failed"))])
            .append_query_results([empty::<PageModel>()]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let edit = || {
            PageService::edit(
                &ctx,
                EditPage {
                    site_id: 1,
                    page: Reference::Id(10),
                    last_revision_id: 20,
                    revision_comments: String::new(),
                    user_id: 5,
                    body: EditPageBody::default(),
                    ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    bypass_filter: false,
                    confirm_redirect: false,
                    lease: None,
                    system_writer: false,
                },
            )
        };

        edit().await.expect_err("a failed lock check stops an edit");
        let error = edit().await.expect_err("a missing page cannot be edited");
        assert_eq!(error.error_type, ErrorType::Page);
        drop(ctx);
        drop(transaction);
        let page_loads = transaction_statements(database)
            .iter()
            .filter(|sql| sql.contains("FROM \"page\" "))
            .count();
        assert_eq!(page_loads, 2);
    }
}
