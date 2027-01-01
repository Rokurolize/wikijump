/*
 * services/view/service.rs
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

use super::article_cache::{ArticlePageCache, ArticlePageCacheMetadataInput};
use super::iframe_sandbox::apply_noredirect_iframe_sandbox;
use super::module_arguments::PageModuleArguments;
use super::module_render::{
    RenderBodyForModuleArgumentsInput, render_body_for_module_arguments,
};
use super::options::{PageOptions, has_noredirect_argument};
use super::random_helper::{find_random_helper_selector, resolve_random_helper_redirect};
use super::reading_time::{
    ReadingTimeOptions, estimate_reading_time_from_wikitext_segments,
};
use super::redirect::{
    wikidot_redirect_location_for_options, wikidot_redirect_module_active,
    wikidot_redirect_module_allowed, wikidot_redirect_notice_body_html,
    wikidot_redirect_same_page_module,
};
use super::structs::{
    GetAdminView, GetAdminViewOutput, GetArticleViewCacheMetadataOutput,
    GetArticleViewOutput, GetPagePreviewView, GetPageRedirectStatus, GetPageView,
    GetPageViewOutput, GetPreloadView, GetPreloadViewOutput, GetUserView,
    GetUserViewOutput, PagePreviewHtmlOutput, PageRedirectKind, PageRedirectStatusOutput,
    PageRoute, PageTemplateSummary, PromotedSiteView, UserSession, UserSiteBanView,
    UserSiteMembershipView, Viewer, ViewerLicenseKind, WikidotPageBreadcrumbView,
    WikidotPageSnapshotView, compute_ban_duration_days, is_reserved_admin_slug,
};
use crate::constants::{ADMIN_USER_ID, ANONYMOUS_USER_ID};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::license::LicenseExt;
use crate::license::WikidotLicense;
use crate::models::page::Model as PageModel;
use crate::models::page_revision::Model as PageRevisionModel;
use crate::models::site::{self, Entity as Site};
use crate::services::ServiceContext;
use crate::services::blueprint::{BlueprintPageType, GetBlueprintPageOutput};
use crate::services::content_warning::ContentWarningPreferenceService;
use crate::services::data_form::{
    load_data_form_definitions, load_wikidot_data_form_pagepaths,
    parse_observed_wikidot_data_form_values,
    render_wikidot_data_form_table_with_runtime_html,
    resolve_wikidot_data_form_pagepath_display_values,
};
use crate::services::membership::{
    JoinActorState, MembershipBrowserAction, MembershipPolicy, MembershipService,
};
use crate::services::page_meta_tag::PageMetaTag;
use crate::services::page_revision::RerenderType;
use crate::services::permission::{
    CheckPermissionContext, PermissionService, PermissionTarget,
};
use crate::services::public_cache::PublicContentCache;
use crate::services::relation::{
    GetPageAttributions, GetSiteBan, PageAttribution, RelationService,
};
use crate::services::render::{
    LegacyActionRegistry, MembershipActionRegistry, RateActionPolicy, RenderOutput,
    RenderService, ViewablePageRef, apply_theme_previewer, compiled_generator_is_current,
    format_score_value_with_easter_egg, has_theme_previewer_no_ui,
    localized_runtime_module_label, render_disabled_rate_module,
    render_manage_site_page_html, replace_rate_modules_with_disabled,
    view_decisions_for_scanned_pages, wikitext_has_manage_site_page_takeover,
};
use crate::services::settings::{
    NavigationPageHtml, PageRatingSettings, PageRatingType, SettingsService,
};
use crate::services::user::UserOutput;
use crate::services::view::ViewType;
use crate::services::vote::GetVote;
use crate::services::{
    BlueprintPageService, CategoryService, DataFormEditor, DomainService,
    PageLockService, PageMetaTagService, PageRevisionService, PageService, ScoreService,
    SessionService, SiteService, TextService, UserService, VoteService,
};
use crate::types::Reference;
use crate::types::{Action, PageId, PageOrder, Permission, RerenderDepth, Resource};
use crate::utils::{
    get_category_name, locale_for_ftml, observed_wikidot_page_url_alias, parse_locales,
    split_category, validate_locale,
};
use ftml::layout::Layout;
use ftml::prelude::{PageInfo, ScoreValue};
use ftml::render::html::HtmlOutput;
use ref_map::OptionRefMap;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter,
    QueryOrder, QuerySelect, Statement,
};
use std::borrow::Cow;
use std::collections::BTreeMap;
use time::OffsetDateTime;
use unic_langid::LanguageIdentifier;
use wikidot_normalize::normalize;

const RATE_WIDGET_SCORE_SPAN_OPEN: &str = "<span class=\"number prw54353\">";

fn replace_rate_widget_score_text(html: &str, formatted_score: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find(RATE_WIDGET_SCORE_SPAN_OPEN) {
        let after_open = &rest[start + RATE_WIDGET_SCORE_SPAN_OPEN.len()..];
        let Some(close) = after_open.find("</span>") else {
            break;
        };
        output.push_str(&rest[..start + RATE_WIDGET_SCORE_SPAN_OPEN.len()]);
        output.push_str(formatted_score);
        rest = &after_open[close..];
    }
    output.push_str(rest);
    output
}

struct PageBrowserActionInput<'a> {
    page: &'a PageModel,
    page_revision: &'a PageRevisionModel,
    wikitext: &'a str,
    compiled_body_html: &'a str,
    viewer_user_id: Option<i64>,
}

async fn rate_browser_actions_for_page(
    ctx: &ServiceContext<'_>,
    input: &PageBrowserActionInput<'_>,
    page_rating: PageRatingSettings,
    page_is_locked: bool,
) -> Result<Option<crate::services::render::RateBrowserActionRegistry>> {
    let PageBrowserActionInput {
        page,
        page_revision,
        wikitext,
        compiled_body_html,
        viewer_user_id,
    } = *input;
    let Some(registry) = RateActionPolicy {
        enabled: page_rating.enabled,
        rating_disabled: page.rating_disabled,
        locked: page_is_locked,
        rating_type: page_rating.rating_type,
    }
    .authored_registry(wikitext) else {
        return Ok(None);
    };

    let current_value = match viewer_user_id {
        Some(user_id) => VoteService::get_optional(
            ctx,
            GetVote {
                page_id: page.page_id,
                user_id,
            },
            page_rating.rating_type.vote_store_key(),
        )
        .await?
        .map(|vote| vote.value),
        None => None,
    };
    Ok(registry.browser_registry_for_wikidot_html(
        compiled_body_html,
        page.site_id,
        page.page_id,
        page_revision.revision_id,
        current_value,
    ))
}

async fn membership_browser_actions_for_page(
    ctx: &ServiceContext<'_>,
    input: &PageBrowserActionInput<'_>,
) -> Result<Vec<MembershipBrowserAction>> {
    let PageBrowserActionInput {
        page,
        page_revision,
        wikitext,
        compiled_body_html,
        viewer_user_id,
    } = *input;
    let Some(user_id) = viewer_user_id else {
        return Ok(Vec::new());
    };
    let site = SiteService::get(ctx, Reference::Id(page.site_id)).await?;
    let join_enabled = MembershipService::policy(&site) == MembershipPolicy::Open
        && MembershipService::actor_state(ctx, page.site_id, Some(user_id)).await?
            == JoinActorState::Eligible;
    let mut actions = MembershipActionRegistry::from_wikidot_source(wikitext)
        .browser_actions_for_saved_wikidot_html(
            compiled_body_html,
            page.page_id,
            page_revision.revision_id,
        );
    actions.retain(|action| match action {
        MembershipBrowserAction::Join { .. } => join_enabled,
        MembershipBrowserAction::Application { .. }
        | MembershipBrowserAction::Password { .. }
        | MembershipBrowserAction::Invitation { .. } => true,
    });
    Ok(actions)
}

async fn render_wikidot_data_form_wiki_values(
    ctx: &ServiceContext<'_>,
    data_form: &DataFormEditor,
    page_info: &PageInfo<'_>,
    page_id: PageId,
) -> Result<BTreeMap<String, String>> {
    tokio::time::timeout(ctx.config().render_timeout, async {
        let mut rendered = BTreeMap::new();
        for field in &data_form.definition.fields {
            if !matches!(field.field_type.as_deref(), Some("wiki" | "static")) {
                continue;
            }
            let source = if field.field_type.as_deref() == Some("static") {
                field.configured_value.clone().unwrap_or_default()
            } else {
                data_form
                    .values
                    .get(&field.name)
                    .cloned()
                    .unwrap_or_default()
            };
            let output = RenderService::render_wikidot_fragment_for_page(
                ctx, source, page_info, page_id,
            )
            .await?;
            rendered.insert(field.name.clone(), output.html_output.body);
        }
        Ok(rendered)
    })
    .await
    .or_raise(|| {
        Error::new(
            "failed to render data-form wiki values due to timeout",
            ErrorType::RenderTimeout,
        )
    })?
}

/// One row of a page breadcrumb chain, ordered from the page itself
/// (depth 0) up to the root ancestor. Produced either from the live
/// `page_parent` relations or from the import-time snapshot chain.
#[derive(FromQueryResult, Debug)]
struct BreadcrumbChainRow {
    slug: String,
    title_shown: Option<String>,
    page_category_id: Option<i64>,
    incomplete: bool,
}

#[derive(Debug)]
pub struct ViewService;

impl ViewService {
    const PROMOTED_SITE_CANDIDATE_SCAN_LIMIT: u64 = 64;
    const PROMOTED_SITE_OUTPUT_LIMIT: usize = 4;

    async fn promoted_sites(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
    ) -> Result<Vec<PromotedSiteView>> {
        let candidates = Site::find()
            .filter(site::Column::DeletedAt.is_null())
            .filter(site::Column::FromWikidot.eq(true))
            .filter(site::Column::PromoteOnOtherSites.eq(true))
            .filter(site::Column::SiteId.ne(current_site_id))
            .order_by_asc(site::Column::SiteId)
            .limit(Self::PROMOTED_SITE_CANDIDATE_SCAN_LIMIT)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to resolve promoted Wikidot sites", ErrorType::Site)
            })?;

        let mut promoted = Vec::with_capacity(Self::PROMOTED_SITE_OUTPUT_LIMIT);
        for candidate in candidates {
            let visible = PermissionService::check_user_can(
                ctx,
                &CheckPermissionContext {
                    user_id: None,
                    site_id: candidate.site_id,
                    page_reference: None,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: None,
                    action: Action::View,
                },
            )
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to evaluate anonymous promotion visibility for site ID {}",
                        candidate.site_id,
                    ),
                    ErrorType::Permission,
                )
            })?;
            if !visible {
                continue;
            }

            promoted.push(PromotedSiteView {
                slug: candidate.slug,
                name: candidate.name,
                description: candidate.description,
            });
            if promoted.len() == Self::PROMOTED_SITE_OUTPUT_LIMIT {
                break;
            }
        }
        Ok(promoted)
    }

    pub async fn page_redirect_status(
        ctx: &ServiceContext<'_>,
        input: GetPageRedirectStatus<'_>,
    ) -> Result<PageRedirectStatusOutput> {
        let Some(page) =
            PageService::get_optional(ctx, input.site_id, input.page).await?
        else {
            return Ok(PageRedirectStatusOutput { effective: false });
        };
        let can_view = PermissionService::check_user_can_view_page(
            ctx,
            ctx.request().user_id,
            &page,
        )
        .await?;
        if !can_view {
            return Err(Error::new(
                "user does not have permission to view this page",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        let page_revision =
            PageRevisionService::get_latest(ctx, input.site_id, page.page_id).await?;
        let wikitext = TextService::get(ctx, &page_revision.wikitext_hash).await?;
        let layout =
            SettingsService::get_layout(ctx, input.site_id, Some(page.page_id)).await?;
        let effective = wikidot_redirect_module_allowed(layout)
            && wikidot_redirect_module_active(&wikitext, &page.slug);
        Ok(PageRedirectStatusOutput { effective })
    }

    pub async fn get_page_preview(
        ctx: &ServiceContext<'_>,
        input: GetPagePreviewView<'_>,
    ) -> Result<PagePreviewHtmlOutput> {
        let page = PageService::get(ctx, input.site_id, input.page).await?;
        let can_view = PermissionService::check_user_can_view_page(
            ctx,
            ctx.request().user_id,
            &page,
        )
        .await?;
        if !can_view {
            return Err(Error::new(
                "user does not have permission to view this page",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        let page_revision =
            PageRevisionService::get_latest(ctx, input.site_id, page.page_id).await?;
        let wikitext = TextService::get(ctx, &page_revision.wikitext_hash).await?;
        let explicit_html =
            crate::services::render::extract_preview_module_html(&wikitext);
        let has_explicit_preview = explicit_html.is_some();
        let preview_html = explicit_html.unwrap_or_default();

        Ok(PagePreviewHtmlOutput {
            slug: page.slug,
            title: page_revision.title,
            preview_html,
            has_explicit_preview,
        })
    }

    pub async fn article(
        ctx: &ServiceContext<'_>,
        mut input: GetPageView,
    ) -> Result<GetArticleViewOutput> {
        let public_content_cache_fence =
            if matches!(input.session_token.as_deref(), None | Some("")) {
                PublicContentCache::cache_fence(ctx, input.site_id).await?
            } else {
                String::new()
            };
        let mut preload = Self::preload(
            ctx,
            GetPreloadView {
                site_id: input.site_id,
                session_token: input.session_token.clone(),
                locales: input.locales.clone(),
            },
        )
        .await?;
        if let Some(user_session) = &preload.viewer.user_session {
            let mut locales = user_session.user.locales.clone();
            locales.extend(
                input
                    .locales
                    .iter()
                    .filter(|locale| !user_session.user.locales.contains(locale))
                    .cloned(),
            );
            input.locales = locales;
        }
        if !input.locales.contains(&preload.viewer.site.locale) {
            input.locales.push(preload.viewer.site.locale.clone());
        }
        Self::apply_article_category_license(ctx, &mut preload.viewer, &input).await?;
        let response_cache_eligible = !preload.viewer.site_settings.toolbars.bottom;
        let cache_metadata = ArticlePageCache::metadata(
            ctx,
            ArticlePageCacheMetadataInput {
                page_view: &input,
                public_content_cache_fence: Some(public_content_cache_fence),
            },
        )
        .await?;
        if let Some(cache_key) =
            cache_metadata.as_ref().map(|metadata| &metadata.cache_key)
            && let Some(mut page) = ArticlePageCache::get(ctx, cache_key).await?
            && Self::cached_article_page_visible_to_viewer(ctx, &preload.viewer, &input)
                .await?
            && Self::cached_article_page_is_current(&page)
        {
            if let GetPageViewOutput::Found {
                page: page_model,
                wikidot_breadcrumbs,
                page_lock_status,
                ..
            } = &mut page
            {
                *wikidot_breadcrumbs = Self::get_wikidot_breadcrumbs(
                    ctx,
                    page_model.site_id,
                    preload
                        .viewer
                        .user_session
                        .as_ref()
                        .map(|session| session.user.user_id),
                    page_model.page_id,
                )
                .await?;
                *page_lock_status = Some(
                    PageLockService::get_status(
                        ctx,
                        page_model.as_ref(),
                        preload
                            .viewer
                            .user_session
                            .as_ref()
                            .map(|session| session.user.user_id)
                            .unwrap_or(ANONYMOUS_USER_ID),
                    )
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to refresh page lock status for cached article view",
                            ErrorType::PageLock,
                        )
                    })?,
                );
            }

            Self::refresh_rate_widget_score(ctx, &mut page).await?;
            apply_noredirect_iframe_sandbox(&mut page);
            if let GetPageViewOutput::Found {
                page: page_model, ..
            } = &page
            {
                Self::apply_page_license_override(
                    ctx,
                    &mut preload.viewer,
                    page_model,
                    &input.locales,
                )
                .await?;
            }

            return Ok(GetArticleViewOutput {
                viewer: preload.viewer,
                page,
                article_page_cache_key: response_cache_eligible
                    .then(|| cache_key.clone()),
                public_content_cache_fence: response_cache_eligible.then(|| {
                    cache_metadata
                        .as_ref()
                        .expect("cached article page requires cache metadata")
                        .public_content_cache_fence
                        .clone()
                }),
                anonymous_permission_cache_fence: response_cache_eligible.then(|| {
                    cache_metadata
                        .as_ref()
                        .expect("cached article page requires cache metadata")
                        .anonymous_permission_cache_fence
                        .clone()
                }),
            });
        }

        let locales = input.locales.clone();
        let mut page_view =
            Self::page_with_session(ctx, input, preload.viewer.user_session.clone())
                .await?;
        if let (
            Some(cache_metadata),
            GetPageViewOutput::Found {
                page,
                redirect_kind,
                ..
            },
        ) = (cache_metadata.as_ref(), &page_view)
            && page.from_wikidot
            && !matches!(redirect_kind, Some(PageRedirectKind::RandomHelper))
        {
            // A cache write is an optimization: when it fails, serve the
            // view we already generated instead of failing the request. This
            // also makes a full cache (Valkey `noeviction` at `maxmemory`)
            // degrade to a cache miss rather than an error.
            if let Err(error) = ArticlePageCache::set(
                ctx,
                &cache_metadata.cache_key,
                &page_view,
                cache_metadata.ttl_seconds,
            )
            .await
            {
                warn!("Failed to cache anonymous article view: {error}");
            }
        }

        Self::refresh_rate_widget_score(ctx, &mut page_view).await?;
        if let GetPageViewOutput::Found {
            page: page_model, ..
        } = &page_view
        {
            Self::apply_page_license_override(
                ctx,
                &mut preload.viewer,
                page_model,
                &locales,
            )
            .await?;
        }

        Ok(GetArticleViewOutput {
            viewer: preload.viewer,
            page: page_view,
            article_page_cache_key: response_cache_eligible
                .then(|| {
                    cache_metadata
                        .as_ref()
                        .map(|metadata| metadata.cache_key.clone())
                })
                .flatten(),
            public_content_cache_fence: response_cache_eligible
                .then(|| {
                    cache_metadata
                        .as_ref()
                        .map(|metadata| metadata.public_content_cache_fence.clone())
                })
                .flatten(),
            anonymous_permission_cache_fence: response_cache_eligible
                .then(|| {
                    cache_metadata
                        .as_ref()
                        .map(|metadata| metadata.anonymous_permission_cache_fence.clone())
                })
                .flatten(),
        })
    }

    pub async fn refresh_rate_widget_score(
        ctx: &ServiceContext<'_>,
        output: &mut GetPageViewOutput,
    ) -> Result<()> {
        let GetPageViewOutput::Found {
            page,
            page_rating,
            rate_actions,
            compiled_body_html,
            ..
        } = output
        else {
            return Ok(());
        };
        if !page_rating.enabled
            || !matches!(
                page_rating.rating_type,
                PageRatingType::Plus | PageRatingType::PlusMinus
            )
            || rate_actions.is_none()
            || !compiled_body_html.contains(RATE_WIDGET_SCORE_SPAN_OPEN)
        {
            return Ok(());
        }
        let reported = ScoreService::reported_score(ctx, page.page_id).await?;
        let formatted = if reported.score_hidden {
            str!("hidden")
        } else {
            format_score_value_with_easter_egg(
                reported.score.unwrap_or(ScoreValue::Integer(0)),
                page_rating.nice_score_easter_egg,
            )
        };
        *compiled_body_html =
            replace_rate_widget_score_text(compiled_body_html, &formatted);
        Ok(())
    }

    fn cached_article_page_is_current(page: &GetPageViewOutput) -> bool {
        match page {
            GetPageViewOutput::Found { page_revision, .. } => {
                compiled_generator_is_current(&page_revision.compiled_generator)
            }
            GetPageViewOutput::Missing { .. } | GetPageViewOutput::Permissions { .. } => {
                true
            }
        }
    }

    fn license_translation_locales<'a>(
        from_wikidot: bool,
        site_locale: &str,
        request_locales: &'a [LanguageIdentifier],
    ) -> Cow<'a, [LanguageIdentifier]> {
        if from_wikidot
            && let Ok(locale) = validate_locale(site_locale)
            && locale.language.as_str() == "en"
        {
            return Cow::Owned(vec![locale]);
        }
        Cow::Borrowed(request_locales)
    }

    fn apply_wikidot_license_to_viewer(
        ctx: &ServiceContext<'_>,
        viewer: &mut Viewer,
        license: WikidotLicense,
        locales: &[unic_langid::LanguageIdentifier],
    ) -> Result<()> {
        let locales = Self::license_translation_locales(
            viewer.site.from_wikidot,
            &viewer.site.locale,
            locales,
        );
        match license {
            WikidotLicense::Standard(license) => {
                viewer.license_name =
                    license.translate(ctx.localization(), locales.as_ref())?;
                viewer.license_url = license.url();
                viewer.license_kind = ViewerLicenseKind::Standard;
                viewer.license_html = None;
            }
            WikidotLicense::Other(html) => {
                viewer.license_name.clear();
                viewer.license_url = "";
                viewer.license_kind = ViewerLicenseKind::Other;
                viewer.license_html =
                    Some(html.replace(
                        "%%year%%",
                        &OffsetDateTime::now_utc().year().to_string(),
                    ));
            }
            WikidotLicense::Copyright => {
                viewer.license_name.clear();
                viewer.license_url = "";
                viewer.license_kind = ViewerLicenseKind::Copyright;
                viewer.license_html = Some(String::new());
            }
        }
        Ok(())
    }

    async fn apply_article_category_license(
        ctx: &ServiceContext<'_>,
        viewer: &mut Viewer,
        input: &GetPageView,
    ) -> Result<()> {
        let page_full_slug = input
            .route
            .as_ref()
            .map_or(viewer.site.default_page.as_str(), |route| {
                route.slug.as_str()
            });
        let (category_slug, _) = split_category(page_full_slug);
        let category_slug = category_slug.unwrap_or("_default");
        let category_id =
            Self::get_category_id(ctx, viewer.site.site_id, Some(category_slug)).await?;
        let license = SettingsService::get_license(
            ctx,
            viewer.site.site_id,
            category_id,
            None,
            None,
        )
        .await?;
        let locales = parse_locales(&input.locales)?;
        Self::apply_wikidot_license_to_viewer(ctx, viewer, license, &locales)
    }

    async fn apply_page_license_override(
        ctx: &ServiceContext<'_>,
        viewer: &mut Viewer,
        page: &PageModel,
        locales: &[String],
    ) -> Result<()> {
        let Some(license) = page.license.as_deref() else {
            return Ok(());
        };
        let license =
            WikidotLicense::from_storage(license, page.license_other.as_deref())?;
        let locales = parse_locales(locales)?;
        Self::apply_wikidot_license_to_viewer(ctx, viewer, license, &locales)
    }

    pub async fn article_cache_metadata(
        ctx: &ServiceContext<'_>,
        mut input: GetPageView,
    ) -> Result<GetArticleViewCacheMetadataOutput> {
        if !matches!(input.session_token.as_deref(), None | Some("")) {
            return Ok(GetArticleViewCacheMetadataOutput {
                article_page_cache_key: None,
                public_content_cache_fence: None,
                anonymous_permission_cache_fence: None,
            });
        }

        let locales = parse_locales(&input.locales)?;
        if locales.is_empty() {
            bail!(Error::new(
                "no locales are specified in the user's settings or their Accept-Language header",
                ErrorType::NoLocalesSpecified,
            ));
        }

        let site = SiteService::get(ctx, Reference::Id(input.site_id)).await?;
        if SettingsService::site_settings(&site).toolbars.bottom {
            return Ok(GetArticleViewCacheMetadataOutput {
                article_page_cache_key: None,
                public_content_cache_fence: None,
                anonymous_permission_cache_fence: None,
            });
        }
        if !input.locales.contains(&site.locale) {
            input.locales.push(site.locale);
        }

        let cache_metadata = ArticlePageCache::metadata(
            ctx,
            ArticlePageCacheMetadataInput {
                page_view: &input,
                public_content_cache_fence: None,
            },
        )
        .await?;

        Ok(GetArticleViewCacheMetadataOutput {
            article_page_cache_key: cache_metadata
                .as_ref()
                .map(|metadata| metadata.cache_key.clone()),
            public_content_cache_fence: cache_metadata
                .as_ref()
                .map(|metadata| metadata.public_content_cache_fence.clone()),
            anonymous_permission_cache_fence: cache_metadata
                .as_ref()
                .map(|metadata| metadata.anonymous_permission_cache_fence.clone()),
        })
    }

    async fn cached_article_page_visible_to_viewer(
        ctx: &ServiceContext<'_>,
        viewer: &Viewer,
        input: &GetPageView,
    ) -> Result<bool> {
        let page_full_slug = input
            .route
            .as_ref()
            .map_or(viewer.site.default_page.as_str(), |route| {
                route.slug.as_str()
            });
        if is_reserved_admin_slug(page_full_slug) {
            return PermissionService::check_user_can_access_admin(
                ctx,
                viewer
                    .user_session
                    .as_ref()
                    .map(|session| session.user.user_id),
                viewer.site.site_id,
            )
            .await;
        }
        let (category_slug, _) = split_category(page_full_slug);
        let category_id =
            Self::get_category_id(ctx, viewer.site.site_id, category_slug).await?;

        PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: viewer
                    .user_session
                    .as_ref()
                    .map(|session| session.user.user_id),
                site_id: viewer.site.site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::Page,
                resource_category: category_id.map(Reference::Id),
                action: Action::View,
            },
        )
        .await
    }

    pub async fn preload(
        ctx: &ServiceContext<'_>,
        GetPreloadView {
            site_id,
            locales: locales_str,
            session_token,
        }: GetPreloadView,
    ) -> Result<GetPreloadViewOutput> {
        info!("Getting preload data for site ID {site_id}, locales '{locales_str:?}'");

        let make_error = || {
            Error::new(
                format!(
                    "failed to get preload data for site ID {}, locales '{:?}'",
                    site_id, locales_str,
                ),
                ErrorType::GetView(ViewType::Preload),
            )
        };

        let locales = parse_locales(&locales_str)?;
        let viewer = Self::get_viewer(
            ctx,
            locales,
            site_id,
            session_token.ref_map(|s| s.as_str()),
            ViewType::Preload,
        )
        .await
        .or_raise(make_error)?;

        Ok(GetPreloadViewOutput { viewer })
    }

    pub async fn page(
        ctx: &ServiceContext<'_>,
        input: GetPageView,
    ) -> Result<GetPageViewOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to generate page view for site ID {}, route '{:?}', locales '{:?}'",
                    input.site_id, input.route, input.locales,
                ),
                ErrorType::GetView(ViewType::Page),
            )
        };
        let user_session =
            Self::get_session(ctx, input.session_token.ref_map(|s| s.as_str()))
                .await
                .or_raise(make_error)?;

        Self::page_with_session(ctx, input, user_session).await
    }

    async fn page_with_session(
        ctx: &ServiceContext<'_>,
        GetPageView {
            site_id,
            locales: locales_str,
            route,
            session_token: _,
        }: GetPageView,
        user_session: Option<UserSession>,
    ) -> Result<GetPageViewOutput> {
        info!(
            "Getting page view data for site ID {site_id}, route '{route:?}', locales '{locales_str:?}'"
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to generate page view for site ID {}, route '{:?}', locales '{:?}'",
                    site_id, route, locales_str,
                ),
                ErrorType::GetView(ViewType::Page),
            )
        };

        let locales = parse_locales(&locales_str)?;
        let config = ctx.config();

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;

        let (page_full_slug, page_extra): (&str, &str) = match &route {
            None => (&site.default_page, ""),
            Some(PageRoute { slug, extra }) => (slug, extra),
        };

        let page_lookup_alias = observed_wikidot_page_url_alias(page_full_slug);
        let exact_page_exists = if page_lookup_alias.is_some() {
            PageService::get_optional(ctx, site_id, Reference::Slug(cow!(page_full_slug)))
                .await
                .or_raise(make_error)?
                .is_some()
        } else {
            false
        };
        let page_lookup_slug = if exact_page_exists {
            page_full_slug
        } else {
            page_lookup_alias.as_deref().unwrap_or(page_full_slug)
        };
        let redirect_page = if exact_page_exists {
            None
        } else {
            Self::should_redirect_page(page_full_slug)
        };
        let mut options = PageOptions::parse(page_extra);
        if !has_noredirect_argument(page_extra) {
            options.no_redirect = user_session
                .as_ref()
                .is_some_and(|session| session.user.no_redirect);
        }
        let module_arguments = PageModuleArguments::parse(page_extra);

        let (category_slug, page_only_slug) = split_category(page_lookup_slug);
        let category_id = Self::get_category_id(ctx, site_id, category_slug)
            .await
            .or_raise(make_error)?;
        let page_info = PageInfo {
            page: cow!(page_only_slug),
            category: cow_opt!(category_slug),
            site: cow!(&site.slug),
            title: cow!(page_only_slug),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: vec![],
            language: cow!(locale_for_ftml(&site.locale)),
        };

        if is_reserved_admin_slug(page_full_slug) {
            let can_access_admin = PermissionService::check_user_can_access_admin(
                ctx,
                user_session.as_ref().map(|session| session.user.user_id),
                site_id,
            )
            .await
            .or_raise(make_error)?;
            if !can_access_admin {
                let GetBlueprintPageOutput { render_output, .. } =
                    BlueprintPageService::get(
                        ctx,
                        &site,
                        BlueprintPageType::Unauthorized,
                        &locales,
                        config.default_page_layout,
                        page_info,
                        user_session.as_ref().map(|session| session.user.user_id),
                    )
                    .await
                    .or_raise(make_error)?;
                let RenderOutput {
                    html_output:
                        HtmlOutput {
                            body: compiled_body_html,
                            styles: compiled_body_styles,
                            ..
                        },
                    ..
                } = render_output;
                let theme = SettingsService::get_theme(ctx, site_id, category_id, None)
                    .await
                    .or_raise(make_error)?;

                let mut output = GetPageViewOutput::Permissions {
                    options: Box::new(options),
                    redirect_page: None,
                    redirect_kind: None,
                    compiled_body_html,
                    compiled_body_styles,
                    compiled_top_bar_html: None,
                    compiled_side_bar_html: None,
                    theme,
                    banned: false,
                };
                apply_noredirect_iframe_sandbox(&mut output);
                return Ok(output);
            }
        }

        #[derive(Debug)]
        enum PageStatus {
            Found {
                page: Box<PageModel>,
                page_revision: Box<PageRevisionModel>,
                wikidot_snapshot: Option<WikidotPageSnapshotView>,
                wikidot_breadcrumbs: Vec<WikidotPageBreadcrumbView>,
                attributions: Vec<PageAttribution>,
                theme_previewer_blank: bool,
                theme_previewer_url: Option<String>,
                compiled_stylesheet_links:
                    Vec<crate::services::render::PageStylesheetLink>,
            },
            Missing,
            Private,
            Banned,
        }

        #[derive(Debug)]
        struct PageReturn {
            page_status: PageStatus,
            wikitext: String,
            output_wikitext: String,
            can_view_source: bool,
            can_view_history: bool,
            new_page_wikitext: Option<String>,
            page_templates: Vec<PageTemplateSummary>,
            selected_template_page_id: Option<i64>,
            data_form: Option<DataFormEditor>,
            can_create: bool,
            missing_template: bool,
            compiled_body_html: String,
            compiled_body_styles: Vec<String>,
            compiled_top_bar_html: Option<String>,
            compiled_side_bar_html: Option<String>,
        }

        let PageReturn {
            page_status,
            wikitext,
            mut output_wikitext,
            can_view_source,
            can_view_history,
            new_page_wikitext,
            page_templates,
            selected_template_page_id,
            mut data_form,
            can_create,
            missing_template,
            mut compiled_body_html,
            compiled_body_styles,
            compiled_top_bar_html,
            compiled_side_bar_html,
        } = match PageService::get_optional(
            ctx,
            site.site_id,
            Reference::Slug(cow!(page_lookup_slug)),
        )
        .await
        .or_raise(make_error)?
        {
            Some(page) => {
                let mut page_revision =
                    PageRevisionService::get_latest(ctx, site.site_id, page.page_id)
                        .await
                        .or_raise(make_error)?;

                let session_user_id =
                    user_session.as_ref().map(|session| session.user.user_id);
                let [user_can_access_page, user_can_edit_page] =
                    PermissionService::batch_check_user_can(
                        ctx,
                        &CheckPermissionContext {
                            user_id: session_user_id,
                            site_id,
                            page_reference: Some(Reference::Id(page.page_id)),
                        },
                        [
                            Permission {
                                resource_type: Resource::Page,
                                resource_category: Some(Reference::Id(
                                    page.page_category_id,
                                )),
                                action: Action::View,
                            },
                            Permission {
                                resource_type: Resource::Page,
                                resource_category: Some(Reference::Id(
                                    page.page_category_id,
                                )),
                                action: Action::Edit,
                            },
                        ],
                    )
                    .await
                    .or_raise(make_error)?;

                if user_can_access_page {
                    debug!("User has page access, return text data");

                    let compiled_artifact_is_stale =
                        !compiled_generator_is_current(&page_revision.compiled_generator);
                    let can_request_render = user_session.is_some() && user_can_edit_page;
                    if compiled_artifact_is_stale
                        || options.rerender && can_request_render
                    {
                        let id = PageId::from_page_model(&page);
                        if can_request_render {
                            PageRevisionService::rerender(
                                ctx,
                                id,
                                RerenderDepth::default(),
                                RerenderType::Full,
                            )
                            .await
                            .or_raise(make_error)?;
                        } else if local_mirror_refresh_allowed(
                            &config.main_domain_no_dot,
                            site.from_wikidot,
                            page.from_wikidot,
                        ) {
                            PageRevisionService::refresh_local_mirror_artifact(ctx, id)
                                .await
                                .or_raise(make_error)?;
                        } else {
                            bail!(make_error());
                        }
                        page_revision = PageRevisionService::get_latest(
                            ctx,
                            site.site_id,
                            page.page_id,
                        )
                        .await
                        .or_raise(make_error)?;
                        if !compiled_generator_is_current(
                            &page_revision.compiled_generator,
                        ) {
                            bail!(make_error());
                        }
                    }

                    let (
                        wikitext,
                        compiled_body_html,
                        [
                            compiled_body_styles,
                            compiled_top_bar_html,
                            compiled_side_bar_html,
                        ],
                    ) = load_revision_texts(ctx, &page_revision)
                        .await
                        .or_raise(make_error)?;

                    let (compiled_body_html, live_body_styles) =
                        render_body_for_module_arguments(
                            RenderBodyForModuleArgumentsInput {
                                ctx,
                                module_arguments: &module_arguments,
                                wikitext: &wikitext,
                                page: &page,
                                page_revision: &page_revision,
                                site: &site,
                                viewer_user_id: user_session
                                    .as_ref()
                                    .map(|session| session.user.user_id),
                                stored_body_html: compiled_body_html,
                                parent_render_cost_budget: None,
                            },
                        )
                        .await
                        .or_raise(make_error)?;

                    let compiled_body_styles = compiled_body_styles
                        .map(|styles| {
                            crate::services::render::compiled_styles::decode(&styles)
                        })
                        .transpose()
                        .or_raise(make_error)?
                        .unwrap_or_default();

                    let compiled_body_styles = match live_body_styles {
                        Some(mut live) => {
                            let mut nav = compiled_body_styles.styles;
                            nav.truncate(compiled_body_styles.nav_style_count);
                            nav.append(&mut live.styles);
                            live.styles = nav;
                            live
                        }
                        None => compiled_body_styles,
                    };
                    let theme_previewer_blank =
                        compiled_body_styles.theme_previewer_blank;
                    let theme_previewer_url =
                        compiled_body_styles.theme_previewer_url.clone();
                    let compiled_stylesheet_links =
                        compiled_body_styles.stylesheet_links.clone();
                    let compiled_body_styles = compiled_body_styles.styles;
                    let attributions = RelationService::get_page_attributions(
                        ctx,
                        GetPageAttributions {
                            site_id: page.site_id,
                            page: Reference::Id(page.page_id),
                        },
                    )
                    .await
                    .or_raise(make_error)?;

                    let wikidot_snapshot =
                        Self::get_wikidot_snapshot_page_info(ctx, page.page_id)
                            .await
                            .or_raise(make_error)?;
                    let wikidot_breadcrumbs = Self::get_wikidot_breadcrumbs(
                        ctx,
                        site_id,
                        user_session.as_ref().map(|s| s.user.user_id),
                        page.page_id,
                    )
                    .await
                    .or_raise(make_error)?;
                    let viewer_user_id =
                        user_session.as_ref().map(|session| session.user.user_id);
                    let can_view_source =
                        PermissionService::check_user_can_view_page_source(
                            ctx,
                            viewer_user_id,
                            &page,
                        )
                        .await
                        .or_raise(make_error)?;
                    let can_view_history =
                        PermissionService::check_user_can_view_page_history(
                            ctx,
                            viewer_user_id,
                            &page,
                        )
                        .await
                        .or_raise(make_error)?;
                    let output_wikitext = if can_view_source {
                        wikitext.clone()
                    } else {
                        String::new()
                    };
                    let data_form = {
                        let category = CategoryService::get_optional(
                            ctx,
                            site_id,
                            Reference::Id(page.page_category_id),
                        )
                        .await
                        .or_raise(make_error)?;
                        let definition_and_values = match category {
                            Some(category)
                                if category.template_page_id != Some(page.page_id) =>
                            {
                                load_data_form_definitions(
                                    ctx,
                                    std::slice::from_ref(&category),
                                )
                                .await
                                .or_raise(make_error)?
                                .remove(&category.category_id)
                                .filter(|definition| {
                                    definition.supports_observed_create_edit()
                                })
                                .and_then(|definition| {
                                    parse_observed_wikidot_data_form_values(
                                        &definition,
                                        &wikitext,
                                    )
                                    .map(|values| (definition, values))
                                })
                            }
                            None => None,
                            Some(_) => None,
                        };
                        match definition_and_values {
                            Some((definition, values)) => {
                                let pagepaths = load_wikidot_data_form_pagepaths(
                                    ctx,
                                    site_id,
                                    &definition,
                                    viewer_user_id,
                                )
                                .await
                                .or_raise(make_error)?;
                                Some(DataFormEditor {
                                    definition,
                                    values,
                                    pagepaths,
                                })
                            }
                            None => None,
                        }
                    };
                    let compiled_body_html = if let Some(data_form) =
                        data_form.as_ref().filter(|data_form| {
                            page_extra.is_empty() && data_form.definition.default_layout
                        }) {
                        let rendered_wiki_values = render_wikidot_data_form_wiki_values(
                            ctx,
                            data_form,
                            &page_info,
                            PageId {
                                site_id: page.site_id,
                                category_id: page.page_category_id,
                                page_id: page.page_id,
                            },
                        )
                        .await
                        .or_raise(make_error)?;
                        let pagepath_display_values =
                            resolve_wikidot_data_form_pagepath_display_values(
                                ctx,
                                site_id,
                                &data_form.definition,
                                &data_form.values,
                                viewer_user_id,
                            )
                            .await
                            .or_raise(make_error)?;
                        render_wikidot_data_form_table_with_runtime_html(
                            &data_form.definition,
                            &data_form.values,
                            &rendered_wiki_values,
                            &pagepath_display_values,
                        )
                    } else {
                        compiled_body_html
                    };
                    let data_form = data_form.filter(|_| {
                        options.edit && user_can_edit_page && can_view_source
                    });

                    PageReturn {
                        page_status: PageStatus::Found {
                            page: Box::new(page),
                            page_revision: Box::new(page_revision),
                            wikidot_snapshot,
                            wikidot_breadcrumbs,
                            attributions,
                            theme_previewer_blank,
                            theme_previewer_url,
                            compiled_stylesheet_links,
                        },
                        wikitext,
                        output_wikitext,
                        can_view_source,
                        can_view_history,
                        new_page_wikitext: None,
                        page_templates: Vec::new(),
                        selected_template_page_id: None,
                        can_create: false,
                        missing_template: false,
                        data_form,
                        compiled_body_html,
                        compiled_body_styles,
                        compiled_top_bar_html,
                        compiled_side_bar_html,
                    }
                } else {
                    warn!("User doesn't have page access, returning permission page");

                    let user_is_banned = match user_session {
                        Some(ref session) => RelationService::active_site_ban_exists(
                            ctx,
                            GetSiteBan {
                                site_id,
                                user_id: session.user.user_id,
                            },
                        )
                        .await
                        .or_raise(make_error)?,

                        None => false,
                    };

                    let (page_status, page_type) = if user_is_banned {
                        (PageStatus::Banned, BlueprintPageType::Banned)
                    } else {
                        (PageStatus::Private, BlueprintPageType::Private)
                    };

                    let GetBlueprintPageOutput {
                        wikitext,
                        from_site_page: _,
                        render_output,
                    } = BlueprintPageService::get(
                        ctx,
                        &site,
                        page_type,
                        &locales,
                        config.default_page_layout,
                        page_info,
                        user_session.as_ref().map(|session| session.user.user_id),
                    )
                    .await
                    .or_raise(make_error)?;

                    let RenderOutput {
                        html_output:
                            HtmlOutput {
                                body: compiled_body_html,
                                styles: compiled_body_styles,
                                ..
                            },
                        ..
                    } = render_output;

                    let (compiled_top_bar_result, compiled_side_bar_result) = join!(
                        TextService::get_option(
                            ctx,
                            &page_revision.compiled_top_bar_html_hash,
                        ),
                        TextService::get_option(
                            ctx,
                            &page_revision.compiled_side_bar_html_hash,
                        ),
                    );
                    let (compiled_top_bar_html, compiled_side_bar_html) = raise_multiple!(compiled_top_bar_result, compiled_side_bar_result; make_error);

                    PageReturn {
                        page_status,
                        output_wikitext: wikitext.clone(),
                        wikitext,
                        can_view_source: false,
                        can_view_history: false,
                        new_page_wikitext: None,
                        page_templates: Vec::new(),
                        selected_template_page_id: None,
                        can_create: false,
                        missing_template: false,
                        data_form: None,
                        compiled_body_html,
                        compiled_body_styles,
                        compiled_top_bar_html,
                        compiled_side_bar_html,
                    }
                }
            }
            None => {
                let user_can_access_page = PermissionService::check_user_can(
                    ctx,
                    &CheckPermissionContext {
                        user_id: user_session
                            .as_ref()
                            .map(|session| session.user.user_id),
                        site_id,
                        page_reference: None,
                    },
                    Permission {
                        resource_type: Resource::Page,
                        resource_category: category_id.map(Reference::Id),
                        action: Action::View,
                    },
                )
                .await
                .or_raise(make_error)?;

                if !user_can_access_page {
                    warn!(
                        "User doesn't have missing-page category access, returning permission page"
                    );

                    let user_is_banned = match user_session {
                        Some(ref session) => RelationService::active_site_ban_exists(
                            ctx,
                            GetSiteBan {
                                site_id,
                                user_id: session.user.user_id,
                            },
                        )
                        .await
                        .or_raise(make_error)?,
                        None => false,
                    };
                    let (page_status, page_type) = if user_is_banned {
                        (PageStatus::Banned, BlueprintPageType::Banned)
                    } else {
                        (PageStatus::Private, BlueprintPageType::Private)
                    };
                    let GetBlueprintPageOutput {
                        wikitext,
                        from_site_page: _,
                        render_output,
                    } = BlueprintPageService::get(
                        ctx,
                        &site,
                        page_type,
                        &locales,
                        config.default_page_layout,
                        page_info,
                        user_session.as_ref().map(|session| session.user.user_id),
                    )
                    .await
                    .or_raise(make_error)?;
                    let RenderOutput {
                        html_output:
                            HtmlOutput {
                                body: compiled_body_html,
                                styles: compiled_body_styles,
                                ..
                            },
                        ..
                    } = render_output;
                    let NavigationPageHtml {
                        compiled_top_bar_html,
                        compiled_side_bar_html,
                    } = SettingsService::get_nav_page_html(ctx, site_id, category_id)
                        .await
                        .or_raise(make_error)?;

                    PageReturn {
                        page_status,
                        output_wikitext: wikitext.clone(),
                        wikitext,
                        can_view_source: false,
                        can_view_history: false,
                        new_page_wikitext: None,
                        page_templates: Vec::new(),
                        selected_template_page_id: None,
                        can_create: false,
                        missing_template: false,
                        data_form: None,
                        compiled_body_html,
                        compiled_body_styles,
                        compiled_top_bar_html,
                        compiled_side_bar_html,
                    }
                } else {
                    let GetBlueprintPageOutput {
                        wikitext,
                        from_site_page,
                        render_output,
                    } = BlueprintPageService::get(
                        ctx,
                        &site,
                        BlueprintPageType::Missing,
                        &locales,
                        config.default_page_layout,
                        page_info,
                        user_session.as_ref().map(|session| session.user.user_id),
                    )
                    .await
                    .or_raise(make_error)?;

                    let RenderOutput {
                        html_output:
                            HtmlOutput {
                                body: compiled_body_html,
                                styles: compiled_body_styles,
                                ..
                            },
                        ..
                    } = render_output;

                    let NavigationPageHtml {
                        compiled_top_bar_html,
                        compiled_side_bar_html,
                    } = SettingsService::get_nav_page_html(ctx, site_id, category_id)
                        .await
                        .or_raise(make_error)?;
                    let create_category = CategoryService::get_optional(
                        ctx,
                        site_id,
                        Reference::Slug(cow!(get_category_name(page_full_slug))),
                    )
                    .await
                    .or_raise(make_error)?;
                    let user_can_create_page = match user_session.as_ref() {
                        Some(session) => PermissionService::check_user_can(
                            ctx,
                            &CheckPermissionContext {
                                user_id: Some(session.user.user_id),
                                site_id,
                                page_reference: None,
                            },
                            Permission {
                                resource_type: Resource::Page,
                                resource_category: create_category
                                    .as_ref()
                                    .map(|category| Reference::Id(category.category_id)),
                                action: Action::Create,
                            },
                        )
                        .await
                        .or_raise(make_error)?,
                        None => false,
                    };

                    let mut default_content = None;
                    let (page_templates, category_template_page_id, data_form) =
                        if options.edit && user_can_create_page {
                            let category_template =
                                BlueprintPageService::get_page_template(
                                    ctx,
                                    site_id,
                                    category_slug,
                                    page_only_slug,
                                )
                                .await
                                .or_raise(make_error)?;
                            default_content = category_template
                                .as_deref()
                                .and_then(BlueprintPageService::template_default_content)
                                .map(str::to_owned);
                            let data_form = match create_category.as_ref() {
                                Some(category) => {
                                    let definition = load_data_form_definitions(
                                        ctx,
                                        std::slice::from_ref(category),
                                    )
                                    .await
                                    .or_raise(make_error)?
                                    .remove(&category.category_id)
                                    .filter(|definition| {
                                        definition.supports_observed_editor()
                                    });
                                    match definition {
                                        Some(definition) => {
                                            let pagepaths =
                                                load_wikidot_data_form_pagepaths(
                                                    ctx,
                                                    site_id,
                                                    &definition,
                                                    user_session.as_ref().map(
                                                        |session| session.user.user_id,
                                                    ),
                                                )
                                                .await
                                                .or_raise(make_error)?;
                                            Some(DataFormEditor {
                                                definition,
                                                values: Default::default(),
                                                pagepaths,
                                            })
                                        }
                                        None => None,
                                    }
                                }
                                None => None,
                            };
                            (
                                Self::get_page_templates(
                                    ctx,
                                    site_id,
                                    user_session
                                        .as_ref()
                                        .map(|session| session.user.user_id),
                                )
                                .await
                                .or_raise(make_error)?,
                                create_category
                                    .and_then(|category| category.template_page_id),
                                data_form,
                            )
                        } else {
                            (Vec::new(), None, None)
                        };
                    let (page_templates, selected_template_page_id, new_page_wikitext) =
                        if let Some(default_content) = default_content {
                            (Vec::new(), None, Some(default_content))
                        } else {
                            let selected_template_page_id = options
                                .template
                                .filter(|page_id| {
                                    page_templates
                                        .iter()
                                        .any(|template| template.page_id == *page_id)
                                })
                                .or_else(|| {
                                    category_template_page_id.filter(|page_id| {
                                        page_templates
                                            .iter()
                                            .any(|template| template.page_id == *page_id)
                                    })
                                });
                            let new_page_wikitext =
                                selected_template_page_id.and_then(|page_id| {
                                    page_templates
                                        .iter()
                                        .find(|template| template.page_id == page_id)
                                        .map(|template| template.wikitext.clone())
                                });
                            (page_templates, selected_template_page_id, new_page_wikitext)
                        };

                    PageReturn {
                        page_status: PageStatus::Missing,
                        output_wikitext: wikitext.clone(),
                        wikitext,
                        can_view_source: true,
                        can_view_history: true,
                        new_page_wikitext,
                        page_templates,
                        selected_template_page_id,
                        data_form,
                        can_create: user_can_create_page,
                        missing_template: from_site_page,
                        compiled_body_html,
                        compiled_body_styles,
                        compiled_top_bar_html,
                        compiled_side_bar_html,
                    }
                }
            }
        };

        let page_layout = match &page_status {
            PageStatus::Found { page, .. } => Some(
                SettingsService::get_layout(ctx, site_id, Some(page.page_id))
                    .await
                    .or_raise(make_error)?,
            ),
            _ => None,
        };
        let redirect_module_allowed =
            page_layout.is_some_and(wikidot_redirect_module_allowed);

        if matches!(&page_status, PageStatus::Found { .. })
            && redirect_module_allowed
            && (options.no_redirect
                || wikidot_redirect_same_page_module(&wikitext, page_full_slug))
        {
            compiled_body_html = wikidot_redirect_notice_body_html(
                &wikitext,
                page_full_slug,
                compiled_body_html,
            );
        }

        let (mut redirect_page, mut redirect_kind) = if let Some(redirect_page) =
            redirect_page
        {
            (Some(redirect_page), None)
        } else if let PageStatus::Found { page, .. } = &page_status
            && !options.no_redirect
            && is_legacy_comments_show_route(page_extra)
        {
            let discussion_thread = crate::models::forum_thread::Entity::find()
                .filter(crate::models::forum_thread::Column::PageId.eq(page.page_id))
                .filter(crate::models::forum_thread::Column::DeletedAt.is_null())
                .one(ctx.transaction())
                .await
                .or_raise(make_error)?;
            let redirect_target = discussion_thread.map(|thread| {
                crate::services::render::canonical_forum_post_path(
                    thread.forum_thread_id,
                    &thread.title,
                    Some(&page.slug),
                    None,
                )
            });
            (redirect_target, None)
        } else if let PageStatus::Found { .. } = &page_status
            && redirect_module_allowed
            && let Some(redirect_page) =
                wikidot_redirect_location_for_options(&wikitext, page_full_slug, &options)
        {
            (Some(redirect_page), Some(PageRedirectKind::WikidotModule))
        } else if let PageStatus::Found { page, .. } = &page_status
            && page_extra.is_empty()
        {
            let (category_slug, _) = split_category(page_full_slug);
            let redirect_page = match find_random_helper_selector(
                &wikitext,
                category_slug.unwrap_or("_default"),
            ) {
                Some(selector) => resolve_random_helper_redirect(
                    ctx,
                    site_id,
                    user_session.as_ref().map(|session| session.user.user_id),
                    page.page_id,
                    page_full_slug,
                    &selector,
                )
                .await
                .or_raise(make_error)?,
                None => None,
            };
            let redirect_kind = redirect_page
                .as_ref()
                .map(|_| PageRedirectKind::RandomHelper);
            (redirect_page, redirect_kind)
        } else {
            (None, None)
        };

        let manage_site_takeover = page_layout == Some(Layout::Wikidot)
            && matches!(&page_status, PageStatus::Found { .. })
            && wikitext_has_manage_site_page_takeover(&wikitext);
        if manage_site_takeover {
            compiled_body_html = render_manage_site_page_html(
                ctx,
                site_id,
                user_session.as_ref().map(|session| session.user.user_id),
            )
            .await
            .or_raise(make_error)?;
        }

        let theme_page_id = match &page_status {
            PageStatus::Found { page, .. } => Some(page.page_id),
            _ => None,
        };
        let theme = SettingsService::get_theme(ctx, site_id, category_id, theme_page_id)
            .await
            .or_raise(make_error)?;
        let mut output = match page_status {
            PageStatus::Found {
                page,
                page_revision,
                wikidot_snapshot,
                wikidot_breadcrumbs,
                attributions,
                theme_previewer_blank,
                theme_previewer_url,
                compiled_stylesheet_links,
            } => {
                let mut theme = theme;
                apply_theme_previewer(
                    &mut compiled_body_html,
                    &mut theme,
                    &module_arguments.path_arguments,
                );
                let theme_previewer_no_ui = has_theme_previewer_no_ui(&wikitext);
                let legacy_actions = LegacyActionRegistry::from_wikidot_source_bounded(
                    wikitext.clone(),
                    ctx.config().render_timeout,
                )
                .await
                .ok_or_else(|| {
                    Error::new(
                        "failed to build legacy actions due to timeout",
                        ErrorType::RenderTimeout,
                    )
                })?
                .browser_actions_for_wikidot_html(&compiled_body_html)
                .unwrap_or_default();
                let membership_actions = membership_browser_actions_for_page(
                    ctx,
                    &PageBrowserActionInput {
                        page: &page,
                        page_revision: &page_revision,
                        wikitext: &wikitext,
                        compiled_body_html: &compiled_body_html,
                        viewer_user_id: user_session
                            .as_ref()
                            .map(|session| session.user.user_id),
                    },
                )
                .await
                .or_raise(make_error)?;
                let page_rating = SettingsService::get_page_rating_settings(
                    ctx,
                    page.site_id,
                    page.page_category_id,
                )
                .await
                .or_raise(make_error)?;
                let rating_enabled = page_rating.enabled && !page.rating_disabled;
                let mut compiled_body_html = if rating_enabled {
                    compiled_body_html
                } else {
                    let message = localized_runtime_module_label(
                        ctx,
                        locale_for_ftml(&site.locale),
                        "wiki-page-module-rate-disabled",
                        "Rating is disabled for this page.",
                    );
                    replace_rate_modules_with_disabled(
                        &compiled_body_html,
                        &render_disabled_rate_module(&message),
                    )
                };
                let page_lock_status = PageLockService::get_status(
                    ctx,
                    &page,
                    user_session
                        .as_ref()
                        .map(|session| session.user.user_id)
                        .unwrap_or(ANONYMOUS_USER_ID),
                )
                .await
                .or_raise(make_error)?;
                let rate_actions = rate_browser_actions_for_page(
                    ctx,
                    &PageBrowserActionInput {
                        page: &page,
                        page_revision: &page_revision,
                        wikitext: &wikitext,
                        compiled_body_html: &compiled_body_html,
                        viewer_user_id: user_session
                            .as_ref()
                            .map(|session| session.user.user_id),
                    },
                    page_rating.clone(),
                    page_lock_status.bypass.lock_present,
                )
                .await
                .or_raise(make_error)?;
                let page_discussion = SettingsService::get_page_discussion_settings(
                    ctx,
                    page.site_id,
                    page.page_category_id,
                )
                .await
                .or_raise(make_error)?;
                let mut meta_tags =
                    PageMetaTagService::effective(ctx, page.site_id, page.page_id)
                        .await
                        .or_raise(make_error)?;
                if let Some(description) = &page_revision.override_description {
                    let position = meta_tags
                        .iter()
                        .position(|tag| tag.name == "description")
                        .unwrap_or(meta_tags.len());
                    meta_tags.retain(|tag| tag.name != "description");
                    meta_tags.insert(
                        position,
                        PageMetaTag {
                            name: str!("description"),
                            content: description.clone(),
                            all_pages: false,
                        },
                    );
                }
                if page_revision.override_noindex {
                    apply_noindex_meta_tag(&mut meta_tags);
                }
                if let Some((primary_image, is_explicit_override)) =
                    crate::services::render::primary_image::resolve_primary_image(
                        page_revision.override_primary_image.as_deref(),
                        &compiled_body_html,
                    )
                {
                    crate::services::render::primary_image::apply_primary_image_meta_tags(
                        &mut meta_tags,
                        &primary_image,
                        is_explicit_override,
                    );
                }
                if let Some(secondary_title) = page_revision
                    .secondary_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    meta_tags.push(PageMetaTag {
                        name: str!("wikijump:secondary-title"),
                        content: secondary_title.to_owned(),
                        all_pages: false,
                    });
                }
                let has_inline_title_block =
                    crate::services::render::body_has_inline_title_block(
                        &compiled_body_html,
                    );
                let viewer_user_id =
                    user_session.as_ref().map(|session| session.user.user_id);
                let viewer_is_member = match viewer_user_id {
                    Some(uid) => match crate::services::RelationService::get_site_member(
                        ctx,
                        crate::services::relation::GetSiteMember {
                            site_id,
                            user_id: uid,
                        },
                    )
                    .await
                    {
                        Ok(_) => true,
                        Err(err) if err.error_type == ErrorType::RelationNotFound => {
                            false
                        }
                        Err(err) => return Err(err).or_raise(make_error),
                    },
                    None => false,
                };
                let content_gate =
                    crate::services::ContentGateService::evaluate_for_page(
                        ctx,
                        site_id,
                        page.page_id,
                        viewer_user_id,
                        viewer_is_member,
                    )
                    .await
                    .or_raise(make_error)?;
                if let Some(gate_eval) = content_gate.as_ref()
                    && gate_eval.protects_content()
                {
                    output_wikitext.clear();
                    data_form = None;
                    compiled_body_html = String::from(
                        "<div class=\"content-gate-blocked error-block\">This page is restricted by content gating rules.</div>",
                    );
                    redirect_page = None;
                    redirect_kind = None;
                }
                if redirect_page.is_some()
                    && redirect_kind == Some(PageRedirectKind::WikidotModule)
                    && let Ok(category_model) = CategoryService::get(
                        ctx,
                        site_id,
                        Reference::Id(page.page_category_id),
                    )
                    .await
                {
                    let policy = super::redirect::RedirectPolicy::from_db(
                        &category_model.redirect_policy,
                    );
                    let should_block_redirect = match policy {
                        super::redirect::RedirectPolicy::DisableAll => true,
                        super::redirect::RedirectPolicy::RestrictOffsite => {
                            let target = redirect_page.as_deref().unwrap_or("");
                            super::redirect::is_offsite_redirect_location(target, &[])
                                && category_model
                                    .offsite_redirect_allowed_role_ids
                                    .is_empty()
                        }
                        super::redirect::RedirectPolicy::RestrictAll => {
                            category_model.redirect_allowed_role_ids.is_empty()
                        }
                        super::redirect::RedirectPolicy::AllowAll => false,
                    };
                    if should_block_redirect {
                        compiled_body_html =
                            super::redirect::wikidot_redirect_restricted_body_html(
                                &output_wikitext,
                                &page_revision.slug,
                                compiled_body_html,
                                "Redirects are restricted in this category.",
                            );
                        redirect_page = None;
                        redirect_kind = None;
                    }
                }
                let content_warning_matches =
                    ContentWarningPreferenceService::page_matches(
                        ctx,
                        user_session.as_ref().map(|session| session.user.user_id),
                        &page_revision.tags,
                    )
                    .await
                    .or_raise(make_error)?;
                let reading_time = Some(
                    crate::services::render::estimate_article_length(&compiled_body_html),
                );
                let viewer_user_id =
                    user_session.as_ref().map(|session| session.user.user_id);
                let attribution_user_ids: Vec<i64> =
                    attributions.iter().map(|attr| attr.user_id).collect();
                let viewer_is_site_staff = match viewer_user_id {
                    Some(uid) => PermissionService::check_user_can(
                        ctx,
                        &crate::services::permission::CheckPermissionContext {
                            user_id: Some(uid),
                            site_id,
                            page_reference: None,
                        },
                        crate::types::Permission {
                            resource_type: crate::types::Resource::Site,
                            resource_category: None,
                            action: crate::types::Action::Edit,
                        },
                    )
                    .await
                    .unwrap_or(false),
                    None => false,
                };
                let component_deprecations =
                    if crate::services::component_deprecation::should_show_deprecation_notice(
                        viewer_user_id,
                        Some(page_revision.user_id),
                        &attribution_user_ids,
                        viewer_is_site_staff,
                    ) {
                        crate::services::ComponentDeprecationService::list_for_page(
                            ctx,
                            crate::services::component_deprecation::ListPageComponentDeprecationsInput {
                                site_id,
                                page_id: page.page_id,
                            },
                        )
                        .await
                        .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                let authorship = Self::build_authorship_for_page(
                    ctx,
                    site.site_id,
                    page.page_id,
                    &attributions,
                )
                .await
                .or_raise(make_error)?;
                let page_reading_time = estimate_reading_time_from_wikitext_segments(
                    &[&wikitext],
                    ReadingTimeOptions::default(),
                );
                GetPageViewOutput::Found {
                    options: Box::new(options),
                    page,
                    page_revision,
                    wikidot_snapshot,
                    wikidot_breadcrumbs,
                    attributions,
                    authorship: Some(authorship),
                    page_reading_time: Some(page_reading_time),
                    meta_tags,
                    page_rating,
                    page_discussion,
                    data_form,
                    legacy_actions,
                    rate_actions,
                    membership_actions,
                    content_warning_matches,
                    reading_time,
                    component_deprecations,
                    content_gate,
                    has_inline_title_block,
                    page_lock_status: Some(page_lock_status),
                    can_view_source,
                    can_view_history,
                    theme_previewer_no_ui,
                    theme_previewer_blank,
                    theme_previewer_url,
                    compiled_stylesheet_links,
                    manage_site_takeover,
                    redirect_page,
                    redirect_kind,
                    wikitext: output_wikitext,
                    compiled_body_html,
                    compiled_body_styles,
                    compiled_top_bar_html,
                    compiled_side_bar_html,
                    theme,
                }
            }
            PageStatus::Missing => GetPageViewOutput::Missing {
                options: Box::new(options),
                redirect_page,
                redirect_kind,
                wikitext: output_wikitext,
                new_page_wikitext,
                page_templates,
                selected_template_page_id,
                data_form,
                can_create,
                missing_template,
                compiled_body_html,
                compiled_body_styles,
                compiled_top_bar_html,
                compiled_side_bar_html,
                theme,
            },
            PageStatus::Private => GetPageViewOutput::Permissions {
                options: Box::new(options),
                redirect_page,
                redirect_kind,
                compiled_body_html,
                compiled_body_styles,
                compiled_top_bar_html,
                compiled_side_bar_html,
                theme,
                banned: false,
            },
            PageStatus::Banned => GetPageViewOutput::Permissions {
                options: Box::new(options),
                redirect_page,
                redirect_kind,
                compiled_body_html,
                compiled_body_styles,
                compiled_top_bar_html,
                compiled_side_bar_html,
                theme,
                banned: true,
            },
        };

        apply_noredirect_iframe_sandbox(&mut output);
        Ok(output)
    }

    async fn get_wikidot_snapshot_page_info(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Option<WikidotPageSnapshotView>> {
        #[derive(FromQueryResult, Debug)]
        struct WikidotSnapshotRow {
            source_site: String,
            source_revision_count: Option<i32>,
            source_updated_at: Option<OffsetDateTime>,
            imported_rating: Option<i64>,
            comments: Option<i32>,
        }

        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "SELECT source_site, source_revision_count, source_updated_at, imported_rating, comments FROM wikidot_page_snapshot WHERE page_id = {}",
                page_id,
            ),
        );

        let row = WikidotSnapshotRow::find_by_statement(statement)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load imported Wikidot page snapshot",
                    ErrorType::GetView(ViewType::Page),
                )
            })?;

        Ok(row.and_then(
            |WikidotSnapshotRow {
                 source_site,
                 source_revision_count,
                 source_updated_at,
                 imported_rating,
                 comments,
             }| {
                Some(WikidotPageSnapshotView {
                    source_site,
                    source_revision_count: source_revision_count?,
                    source_updated_at: source_updated_at?,
                    imported_rating,
                    comments,
                })
            },
        ))
    }

    async fn get_wikidot_breadcrumbs(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
        page_id: i64,
    ) -> Result<Vec<WikidotPageBreadcrumbView>> {
        // Breadcrumbs are a live navigation element, so the current
        // `page_parent` relations are authoritative: a parent set (or
        // changed) through the parent service shows up here, as it does
        // on Wikidot. The import-time snapshot chain remains as a
        // fallback for pages with no live parent relation at all.
        if let Some(breadcrumbs) =
            Self::get_live_page_breadcrumbs(ctx, site_id, user_id, page_id).await?
        {
            return Ok(breadcrumbs);
        }

        Self::get_wikidot_snapshot_breadcrumbs(ctx, site_id, user_id, page_id).await
    }

    /// Builds the breadcrumb chain from the live `page_parent` relations.
    ///
    /// Returns `Ok(None)` when the page has no live parent relation, so
    /// the caller falls back to the snapshot chain. A live chain that is
    /// cyclic or deeper than the depth cap yields an empty chain instead:
    /// the live relations govern, and no stale snapshot ancestry is
    /// resurrected for a page whose parent was changed after import.
    async fn get_live_page_breadcrumbs(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
        page_id: i64,
    ) -> Result<Option<Vec<WikidotPageBreadcrumbView>>> {
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                r#"
WITH RECURSIVE
breadcrumb_chain(
  depth, page_id, visited_page_ids, cycle_detected
) AS (
  SELECT
    0, page.page_id, ARRAY[page.page_id], false
  FROM page
  WHERE page.page_id = {page_id}
    AND page.site_id = {site_id}
    AND page.deleted_at IS NULL
  UNION ALL
  SELECT
    breadcrumb_chain.depth + 1,
    next_parent.parent_page_id,
    breadcrumb_chain.visited_page_ids || next_parent.parent_page_id,
    next_parent.parent_page_id = ANY(breadcrumb_chain.visited_page_ids)
  FROM breadcrumb_chain
  JOIN LATERAL (
    SELECT page_parent.parent_page_id
    FROM page_parent
    JOIN page parent_page
      ON parent_page.page_id = page_parent.parent_page_id
     AND parent_page.deleted_at IS NULL
     AND parent_page.site_id = {site_id}
    WHERE page_parent.child_page_id = breadcrumb_chain.page_id
    ORDER BY page_parent.created_at ASC, page_parent.parent_page_id ASC
    LIMIT 1
  ) AS next_parent ON true
  WHERE breadcrumb_chain.depth < 12
    AND NOT breadcrumb_chain.cycle_detected
)
SELECT
  page.slug,
  page_revision.title AS title_shown,
  page.page_category_id,
  breadcrumb_chain.cycle_detected OR (
    breadcrumb_chain.depth = 12
    AND EXISTS (
      SELECT 1
      FROM page_parent
      JOIN page parent_page
        ON parent_page.page_id = page_parent.parent_page_id
       AND parent_page.deleted_at IS NULL
       AND parent_page.site_id = {site_id}
      WHERE page_parent.child_page_id = breadcrumb_chain.page_id
    )
  ) AS incomplete
FROM breadcrumb_chain
JOIN page
  ON page.page_id = breadcrumb_chain.page_id
LEFT JOIN page_revision
  ON page_revision.revision_id = page.latest_revision_id
ORDER BY breadcrumb_chain.depth ASC
"#,
            ),
        );

        let rows = BreadcrumbChainRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load page breadcrumb chain",
                    ErrorType::GetView(ViewType::Page),
                )
            })?;

        // The anchor row on its own means the page has no live parent
        // relation; let the snapshot chain serve as the fallback.
        if rows.len() <= 1 {
            return Ok(None);
        }

        let breadcrumbs = Self::build_breadcrumbs(ctx, site_id, user_id, rows).await?;

        Ok(Some(breadcrumbs))
    }

    async fn get_wikidot_snapshot_breadcrumbs(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
        page_id: i64,
    ) -> Result<Vec<WikidotPageBreadcrumbView>> {
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                r#"
WITH RECURSIVE
breadcrumb_chain(
  depth, page_id, source_site, source_fullname, title_shown,
  parent_fullname, visited_page_ids, cycle_detected
) AS (
  SELECT
    0, page_id, source_site, source_fullname, title_shown,
    parent_fullname, ARRAY[page_id], false
  FROM wikidot_page_snapshot
  WHERE page_id = {page_id}
  UNION ALL
  SELECT
    breadcrumb_chain.depth + 1,
    parent.page_id,
    parent.source_site,
    parent.source_fullname,
    parent.title_shown,
    parent.parent_fullname,
    breadcrumb_chain.visited_page_ids || parent.page_id,
    parent.page_id = ANY(breadcrumb_chain.visited_page_ids)
  FROM breadcrumb_chain
  JOIN wikidot_page_snapshot parent
    ON parent.source_site = breadcrumb_chain.source_site
   AND parent.source_fullname = breadcrumb_chain.parent_fullname
  WHERE breadcrumb_chain.parent_fullname IS NOT NULL
    AND breadcrumb_chain.depth < 12
    AND NOT breadcrumb_chain.cycle_detected
)
SELECT
  breadcrumb_chain.source_fullname AS slug,
  breadcrumb_chain.title_shown,
  page.page_category_id,
  breadcrumb_chain.cycle_detected OR (
    breadcrumb_chain.depth = 12
    AND breadcrumb_chain.parent_fullname IS NOT NULL
  ) AS incomplete
FROM breadcrumb_chain
LEFT JOIN page
  ON page.page_id = breadcrumb_chain.page_id
 AND page.deleted_at IS NULL
ORDER BY breadcrumb_chain.depth ASC
"#,
            ),
        );

        let rows = BreadcrumbChainRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load imported Wikidot page breadcrumb chain",
                    ErrorType::GetView(ViewType::Page),
                )
            })?;

        Self::build_breadcrumbs(ctx, site_id, user_id, rows).await
    }

    async fn build_breadcrumbs(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
        rows: Vec<BreadcrumbChainRow>,
    ) -> Result<Vec<WikidotPageBreadcrumbView>> {
        if rows.iter().any(|row| row.incomplete) {
            return Ok(Vec::new());
        }

        let mut breadcrumbs = Vec::new();
        for BreadcrumbChainRow {
            slug,
            title_shown,
            page_category_id,
            incomplete: _,
        } in rows
        {
            let Some(page_category_id) = page_category_id else {
                break;
            };
            let user_can_view_ancestor = PermissionService::check_user_can(
                ctx,
                &CheckPermissionContext {
                    user_id,
                    site_id,
                    page_reference: None,
                },
                Permission {
                    resource_type: Resource::Page,
                    resource_category: Some(Reference::Id(page_category_id)),
                    action: Action::View,
                },
            )
            .await?;

            if !user_can_view_ancestor {
                break;
            }

            breadcrumbs.push(WikidotPageBreadcrumbView {
                title: title_shown.unwrap_or_else(|| slug.clone()),
                slug,
            });
        }

        breadcrumbs.reverse();

        if breadcrumbs.len() <= 1 {
            breadcrumbs.clear();
        }

        Ok(breadcrumbs)
    }

    pub async fn user(
        ctx: &ServiceContext<'_>,
        GetUserView {
            site_id,
            locales: locales_str,
            user: user_ref,
            session_token,
        }: GetUserView<'_>,
    ) -> Result<GetUserViewOutput> {
        info!(
            "Getting user view data for site ID {site_id}, user '{user_ref:?}', locales '{locales_str:?}'"
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to generate user view for site ID {}, user '{:?}', locales '{:?}'",
                    site_id, user_ref, locales_str,
                ),
                ErrorType::GetView(ViewType::User),
            )
        };

        let user_session = Self::get_session(ctx, session_token.ref_map(|s| s.as_str()))
            .await
            .or_raise(make_error)?;

        let karma_enabled = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .map(|site| site.karma_enabled)
            .unwrap_or(true);

        let viewer_user_id = user_session.as_ref().map(|session| session.user.user_id);

        let output = match user_ref {
            Some(ref user_ref) => {
                match UserService::get_optional(ctx, user_ref.borrow())
                    .await
                    .or_raise(make_error)?
                {
                    Some(user) => {
                        let target_user_id = match &user {
                            crate::services::user::User::Wikijump(u) => u.user_id,
                            crate::services::user::User::Wikidot(u) => {
                                i64::from(u.user_id)
                            }
                        };
                        let (sites, site_bans) =
                            Self::load_user_site_memberships_and_bans(
                                ctx,
                                target_user_id,
                            )
                            .await
                            .or_raise(make_error)?;
                        let staff_positions =
                            crate::services::role::RoleService::get_staff_positions_for_user(
                                ctx,
                                site_id,
                                target_user_id,
                            )
                            .await
                            .unwrap_or_default();
                        GetUserViewOutput::UserFound {
                            user: Box::new(UserOutput::new(user, viewer_user_id)),
                            sites,
                            site_bans,
                            staff_positions,
                            karma_enabled,
                        }
                    }
                    None => GetUserViewOutput::UserMissing,
                }
            }

            None => match user_session {
                Some(session) => {
                    let target_user_id = session.user.user_id;
                    let (sites, site_bans) =
                        Self::load_user_site_memberships_and_bans(ctx, target_user_id)
                            .await
                            .or_raise(make_error)?;
                    let staff_positions =
                        crate::services::role::RoleService::get_staff_positions_for_user(
                            ctx,
                            site_id,
                            target_user_id,
                        )
                        .await
                        .unwrap_or_default();
                    GetUserViewOutput::UserFound {
                        user: Box::new(UserOutput::Wikijump(session.user)),
                        sites,
                        site_bans,
                        staff_positions,
                        karma_enabled,
                    }
                }
                None => GetUserViewOutput::UserMissing,
            },
        };

        Ok(output)
    }

    async fn load_user_site_memberships_and_bans(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<(Vec<UserSiteMembershipView>, Vec<UserSiteBanView>)> {
        let member_rels =
            RelationService::list_active_site_memberships_for_user(ctx, user_id).await?;
        let ban_rels =
            RelationService::list_active_site_bans_for_user(ctx, user_id).await?;

        let mut site_ids = std::collections::BTreeSet::new();
        for rel in &member_rels {
            site_ids.insert(rel.dest_id);
        }
        for rel in &ban_rels {
            site_ids.insert(rel.dest_id);
        }
        if site_ids.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }

        let sites_map = Site::find()
            .filter(
                Condition::all()
                    .add(site::Column::SiteId.is_in(site_ids))
                    .add(site::Column::DeletedAt.is_null()),
            )
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load sites for user view",
                    ErrorType::DatabaseQuery,
                )
            })?
            .into_iter()
            .map(|site| (site.site_id, site))
            .collect::<BTreeMap<_, _>>();

        let mut sites = Vec::with_capacity(member_rels.len());
        for rel in member_rels {
            let Some(site) = sites_map.get(&rel.dest_id) else {
                continue;
            };
            let Ok(meta) = serde_json::from_value::<
                crate::services::relation::SiteMemberStoredMetadata,
            >(rel.metadata) else {
                continue;
            };
            sites.push(UserSiteMembershipView {
                site_id: site.site_id,
                site_slug: site.slug.clone(),
                site_name: site.name.clone(),
                accepted: meta.accepted,
                joined_at: rel.created_at,
            });
        }

        let today = crate::utils::now().date();
        let mut site_bans = Vec::with_capacity(ban_rels.len());
        for rel in ban_rels {
            let Some(site) = sites_map.get(&rel.dest_id) else {
                continue;
            };
            let Ok(meta) = serde_json::from_value::<crate::services::relation::SiteBanData>(
                rel.metadata,
            ) else {
                continue;
            };
            if meta
                .banned_until
                .is_some_and(|banned_until| banned_until < today)
            {
                continue;
            }
            site_bans.push(UserSiteBanView {
                site_id: site.site_id,
                site_slug: site.slug.clone(),
                site_name: site.name.clone(),
                banned_at: rel.created_at,
                banned_until: meta.banned_until,
                duration_days: compute_ban_duration_days(
                    rel.created_at,
                    meta.banned_until,
                ),
                public_reason: meta.public_reason,
            });
        }

        Ok((sites, site_bans))
    }

    async fn get_page_templates(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
    ) -> Result<Vec<PageTemplateSummary>> {
        let Some(_template_category) =
            CategoryService::get_optional(ctx, site_id, Reference::from("template"))
                .await?
        else {
            return Ok(Vec::new());
        };

        let mut pages = PageService::get_all(
            ctx,
            site_id,
            Some(Reference::from("template")),
            Some(false),
            PageOrder::default(),
        )
        .await?;
        pages.sort_by(|left, right| left.slug.cmp(&right.slug));

        let scanned = pages
            .iter()
            .map(|page| ViewablePageRef {
                page_id: page.page_id,
                site_id: page.site_id,
                page_category_id: Some(page.page_category_id),
                slug: Some(page.slug.clone()),
            })
            .collect::<Vec<_>>();
        let viewable = view_decisions_for_scanned_pages(
            ctx,
            user_id,
            &scanned,
            &mut BTreeMap::new(),
        )
        .await?;
        let visible_page_ids = pages
            .iter()
            .zip(&viewable)
            .filter(|(_, can_view)| **can_view)
            .map(|(page, _)| page.page_id)
            .collect::<Vec<_>>();
        let mut summaries = PageRevisionService::get_latest_title_and_wikitext_batch(
            ctx,
            site_id,
            &visible_page_ids,
        )
        .await?;

        let mut templates = Vec::with_capacity(pages.len());
        for (page, user_can_view_template) in pages.into_iter().zip(viewable) {
            if !user_can_view_template {
                continue;
            }

            let Some(Some((title, wikitext))) = summaries.remove(&page.page_id) else {
                return Err(Error::new(
                    format!("template page ID {} has no latest revision", page.page_id,),
                    ErrorType::PageRevision,
                )
                .into());
            };
            templates.push(PageTemplateSummary {
                page_id: page.page_id,
                slug: page.slug,
                title,
                wikitext,
            });
        }

        Ok(templates)
    }

    pub async fn admin(
        ctx: &ServiceContext<'_>,
        GetAdminView {
            site_id,
            locales: locales_str,
            session_token,
        }: GetAdminView,
    ) -> Result<GetAdminViewOutput> {
        info!("Getting site view data for site ID {site_id}, locales '{locales_str:?}'");

        let make_error = || {
            Error::new(
                format!(
                    "failed to generate admin view for site ID {}, locales '{:?}'",
                    site_id, locales_str,
                ),
                ErrorType::GetView(ViewType::Admin),
            )
        };

        let locales = parse_locales(&locales_str)?;
        let config = ctx.config();

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;

        let user_session = Self::get_session(ctx, session_token.ref_map(|s| s.as_str()))
            .await
            .or_raise(make_error)?;

        let page_info = PageInfo {
            page: cow!(""),
            category: cow_opt!(Some("admin")),
            title: cow!(""),
            alt_title: None,
            site: cow!(site.slug),
            score: ScoreValue::Integer(0),
            tags: vec![],
            language: Cow::Owned(locale_for_ftml(&site.locale).to_owned()),
        };

        let GetBlueprintPageOutput {
            wikitext: _,
            from_site_page: _,
            render_output,
        } = BlueprintPageService::get(
            ctx,
            &site,
            BlueprintPageType::Unauthorized,
            &locales,
            config.default_page_layout,
            page_info,
            user_session.as_ref().map(|session| session.user.user_id),
        )
        .await
        .or_raise(make_error)?;

        let RenderOutput {
            html_output:
                HtmlOutput {
                    body: compiled_html,
                    ..
                },
            ..
        } = render_output;

        if user_session.is_none() {
            debug!("No user for session, disallow admin access");
            return Ok(GetAdminViewOutput::AdminPermissions {
                html: compiled_html,
            });
        }

        let user_id = user_session.as_ref().map(|session| session.user.user_id);

        let user_can_access_admin = PermissionService::can_user_as(
            ctx,
            user_id,
            Some(site_id),
            Action::Edit,
            PermissionTarget::Site,
        )
        .await
        .or_raise(make_error)?;

        let output = if user_can_access_admin {
            debug!("User has admin access, return data");
            let categories = CategoryService::get_all(ctx, site_id)
                .await
                .or_raise(make_error)?;
            let page_templates = Self::get_page_templates(ctx, site_id, user_id)
                .await
                .or_raise(make_error)?;
            GetAdminViewOutput::SiteFound {
                categories,
                page_templates,
                is_master_admin: site.master_admin_user_id == user_id,
                is_platform_staff: user_id == Some(ADMIN_USER_ID),
            }
        } else {
            warn!("User doesn't have admin access, returning permission page");

            GetAdminViewOutput::AdminPermissions {
                html: compiled_html,
            }
        };

        Ok(output)
    }

    pub async fn get_viewer(
        ctx: &ServiceContext<'_>,
        mut locales: Vec<LanguageIdentifier>,
        site_id: i64,
        session_token: Option<&str>,
        view_type: ViewType,
    ) -> Result<Viewer> {
        info!("Getting viewer data site ID {site_id} and session token");

        let config = ctx.config();
        let make_error = || {
            Error::new(
                format!("failed to get common viewer for site ID {}", site_id),
                ErrorType::GetView(view_type),
            )
        };

        let user_session = match session_token {
            Some("") | None => None,
            Some(token) => {
                let session =
                    SessionService::get(ctx, token).await.or_raise(make_error)?;

                let user = UserService::get_real(ctx, Reference::Id(session.user_id))
                    .await
                    .or_raise(make_error)?;

                {
                    let mut user_locales =
                        parse_locales(&user.locales).or_raise(make_error)?;
                    user_locales.append(&mut locales);
                    locales = user_locales;
                }

                Some(UserSession::new(session, user))
            }
        };

        if locales.is_empty() {
            error!("No locales specified in user settings or Accept-Language header");
            bail!(Error::new(
                "no locales are specified in the user's settings or their Accept-Language header",
                ErrorType::NoLocalesSpecified
            ));
        }

        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let site_settings = SettingsService::site_settings(&site);

        let promoted_sites = if site_settings.toolbars.bottom {
            Self::promoted_sites(ctx, site.site_id)
                .await
                .or_raise(make_error)?
        } else {
            Vec::new()
        };
        let site_file_domain = DomainService::get_files_authority(config, &site.slug);
        let license_locales =
            Self::license_translation_locales(site.from_wikidot, &site.locale, &locales);
        let license_name = site
            .license
            .translate(ctx.localization(), license_locales.as_ref())?;
        let license_url = site.license.url();

        Ok(Viewer {
            site,
            site_settings,
            promoted_sites,
            site_file_domain,
            license_name,
            license_url,
            license_kind: ViewerLicenseKind::Standard,
            license_html: None,
            user_session,
        })
    }

    async fn get_session(
        ctx: &ServiceContext<'_>,
        session_token: Option<&str>,
    ) -> Result<Option<UserSession>> {
        let make_error = || Error::new("failed to get user session", ErrorType::Session);

        let user_session = match session_token {
            Some("") | None => None,
            Some(token) => {
                let session =
                    SessionService::get(ctx, token).await.or_raise(make_error)?;

                let user = UserService::get_real(ctx, Reference::Id(session.user_id))
                    .await
                    .or_raise(make_error)?;

                Some(UserSession::new(session, user))
            }
        };

        Ok(user_session)
    }

    fn should_redirect_page(slug: &str) -> Option<String> {
        // Fix typos in the page slug.
        // See https://scuttle.atlassian.net/browse/WJ-330
        let mut target = slug.replace(';', ":");

        normalize(&mut target);

        if slug == target { None } else { Some(target) }
    }

    async fn get_category_id(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category_slug: Option<&str>,
    ) -> Result<Option<i64>> {
        match category_slug {
            Some(category_slug) => {
                let category = CategoryService::get_optional(
                    ctx,
                    site_id,
                    Reference::Slug(cow!(category_slug)),
                )
                .await
                .or_raise(|| {
                    Error::new(
                        format!("faild to get category ID for '{}'", category_slug),
                        ErrorType::PageCategory,
                    )
                })?;

                Ok(category.map(|cat| cat.category_id))
            }
            None => Ok(None),
        }
    }
}

async fn load_revision_texts(
    ctx: &ServiceContext<'_>,
    revision: &PageRevisionModel,
) -> Result<(String, String, [Option<String>; 3])> {
    let [wikitext, body, styles, top_bar, side_bar] = TextService::get_many(
        ctx,
        [
            Some(&revision.wikitext_hash),
            Some(&revision.compiled_body_html_hash),
            revision.compiled_body_styles_hash.as_deref(),
            revision.compiled_top_bar_html_hash.as_deref(),
            revision.compiled_side_bar_html_hash.as_deref(),
        ],
    )
    .await?;
    Ok((
        wikitext.expect("a requested text is loaded"),
        body.expect("a requested text is loaded"),
        [styles, top_bar, side_bar],
    ))
}

fn local_mirror_refresh_allowed(
    domain: &str,
    imported_site: bool,
    imported_page: bool,
) -> bool {
    (imported_site || imported_page)
        && (domain == "localhost" || domain.ends_with(".localhost"))
}

#[cfg(test)]
mod session_page_tests;
#[cfg(test)]
mod mirror_refresh_tests {
    use super::local_mirror_refresh_allowed;

    #[test]
    fn automatic_recompilation_is_limited_to_local_imports() {
        for domain in ["localhost", "wikijump.localhost", "wikijump.dev.localhost"] {
            assert!(local_mirror_refresh_allowed(domain, true, false));
            assert!(local_mirror_refresh_allowed(domain, false, true));
            assert!(!local_mirror_refresh_allowed(domain, false, false));
        }
        for domain in [
            "wikijump.com",
            "wikijump.dev",
            "localhost.example",
            "notlocalhost",
        ] {
            assert!(!local_mirror_refresh_allowed(domain, true, true));
        }
    }
}

#[cfg(test)]
mod wikidot_redirect_module_allowed_tests {
    use super::*;

    #[test]
    fn allows_wikidot_layout_pages_regardless_of_import_provenance() {
        assert!(wikidot_redirect_module_allowed(Layout::Wikidot));
        assert!(!wikidot_redirect_module_allowed(Layout::Wikijump));
    }
}

#[cfg(test)]
mod rate_widget_score_refresh_tests {
    use super::replace_rate_widget_score_text;

    const WIDGET: &str = concat!(
        "<div class=\"page-rate-widget-box\">",
        "<span class=\"rate-points\">Rating: ",
        "<span class=\"number prw54353\">+461</span>",
        "</span>",
        "</div>",
    );

    #[test]
    fn replaces_stale_score_with_live_score() {
        let refreshed = replace_rate_widget_score_text(WIDGET, "+466");
        assert!(refreshed.contains("<span class=\"number prw54353\">+466</span>"));
        assert!(!refreshed.contains("+461"));
    }

    #[test]
    fn replaces_every_widget_on_the_page() {
        let body = format!("{WIDGET}<p>text</p>{WIDGET}");
        let refreshed = replace_rate_widget_score_text(&body, "-6");
        assert_eq!(refreshed.matches(">-6</span>").count(), 2);
        assert_eq!(refreshed.matches("page-rate-widget-box").count(), 2);
    }

    #[test]
    fn leaves_bodies_without_widgets_unchanged() {
        let body = "<p>no rate module here</p>";
        assert_eq!(replace_rate_widget_score_text(body, "+1"), body);
    }

    #[test]
    fn leaves_unclosed_span_unchanged() {
        let body = "<span class=\"number prw54353\">+461";
        assert_eq!(replace_rate_widget_score_text(body, "+466"), body);
    }
}

#[cfg(test)]
mod imported_english_license_locale_tests {
    use super::ViewService;
    use crate::license::{License, LicenseExt};
    use crate::locales::Localizations;
    use crate::utils::parse_locales;
    use std::path::PathBuf;

    #[tokio::test]
    async fn imported_english_site_keeps_english_license_name_for_japanese_accept_language()
     {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../locales");
        let localizations = Localizations::open(&root).await.unwrap();
        let japanese_request = parse_locales(&["ja", "en"]).unwrap();

        let imported_english =
            ViewService::license_translation_locales(true, "en", &japanese_request);
        let name = License::CcBySa30
            .translate(&localizations, imported_english.as_ref())
            .unwrap();
        assert_eq!(name, "Creative Commons Attribution-ShareAlike 3.0");

        let corrections = ViewService::license_translation_locales(
            true,
            "en-corrections",
            &japanese_request,
        );
        let corrections_name = License::CcBySa30
            .translate(&localizations, corrections.as_ref())
            .unwrap();
        assert_eq!(
            corrections_name,
            "Creative Commons Attribution-ShareAlike 3.0"
        );

        let imported_japanese =
            ViewService::license_translation_locales(true, "ja", &japanese_request);
        let japanese_name = License::CcBySa30
            .translate(&localizations, imported_japanese.as_ref())
            .unwrap();
        assert_eq!(
            japanese_name,
            "クリエイティブ・コモンズ 表示 - 継承3.0ライセンス"
        );

        let english_request = parse_locales(&["en", "ja"]).unwrap();
        let japanese_site_english_request =
            ViewService::license_translation_locales(true, "ja", &english_request);
        let base_name = License::CcBySa30
            .translate(&localizations, japanese_site_english_request.as_ref())
            .unwrap();
        assert_eq!(base_name, "Creative Commons Attribution-ShareAlike 3.0");

        let japanese_corrections = ViewService::license_translation_locales(
            true,
            "ja-corrections",
            &japanese_request,
        );
        let japanese_corrections_name = License::CcBySa30
            .translate(&localizations, japanese_corrections.as_ref())
            .unwrap();
        assert_eq!(
            japanese_corrections_name,
            "クリエイティブ・コモンズ 表示 - 継承3.0ライセンス"
        );

        let native_english =
            ViewService::license_translation_locales(false, "en", &japanese_request);
        let native_name = License::CcBySa30
            .translate(&localizations, native_english.as_ref())
            .unwrap();
        assert_eq!(
            native_name,
            "クリエイティブ・コモンズ 表示 - 継承3.0ライセンス"
        );

        assert_eq!(
            License::CcBySa30.url(),
            "https://creativecommons.org/licenses/by-sa/3.0/"
        );
    }
}

fn apply_noindex_meta_tag(meta_tags: &mut Vec<PageMetaTag>) {
    let already_noindex = meta_tags
        .iter()
        .filter(|tag| tag.name.eq_ignore_ascii_case("robots"))
        .any(|tag| {
            tag.content
                .split(',')
                .any(|directive| directive.trim().eq_ignore_ascii_case("noindex"))
        });
    if already_noindex {
        return;
    }
    if let Some(tag) = meta_tags
        .iter_mut()
        .find(|tag| tag.name.eq_ignore_ascii_case("robots"))
    {
        if tag.content.trim().is_empty() {
            tag.content = str!("noindex");
        } else {
            tag.content = format!("noindex,{}", tag.content);
        }
    } else {
        meta_tags.push(PageMetaTag {
            name: str!("robots"),
            content: str!("noindex"),
            all_pages: false,
        });
    }
}

#[cfg(test)]
mod noindex_meta_tag_overlay_tests {
    use super::apply_noindex_meta_tag;
    use crate::services::page_meta_tag::PageMetaTag;
    use str_macro::str;

    fn tag(name: &str, content: &str) -> PageMetaTag {
        PageMetaTag {
            name: name.to_owned(),
            content: content.to_owned(),
            all_pages: false,
        }
    }

    #[test]
    fn adds_robots_noindex_when_missing_without_disturbing_other_tags() {
        let mut meta_tags = vec![tag("description", "Page summary")];
        apply_noindex_meta_tag(&mut meta_tags);

        assert_eq!(
            meta_tags,
            vec![tag("description", "Page summary"), tag("robots", "noindex"),]
        );
    }

    #[test]
    fn prepends_noindex_to_existing_robots_directives() {
        for (initial_name, initial_content, expected) in [
            ("robots", "max-snippet:2", "noindex,max-snippet:2"),
            ("robots", "nofollow", "noindex,nofollow"),
            ("Robots", "noarchive", "noindex,noarchive"),
            ("robots", "", "noindex"),
            ("robots", "   ", "noindex"),
        ] {
            let mut meta_tags = vec![tag(initial_name, initial_content)];
            apply_noindex_meta_tag(&mut meta_tags);

            assert_eq!(meta_tags.len(), 1, "{initial_content}");
            assert_eq!(meta_tags[0].name, initial_name, "{initial_content}");
            assert_eq!(meta_tags[0].content, expected, "{initial_content}");
        }
    }

    #[test]
    fn does_not_duplicate_existing_noindex_directive() {
        for existing in [
            "noindex",
            "NOINDEX",
            "noindex, nofollow",
            "follow, noindex",
            "max-snippet:2, NoIndex",
        ] {
            let mut meta_tags = vec![PageMetaTag {
                name: str!("robots"),
                content: existing.to_owned(),
                all_pages: false,
            }];
            apply_noindex_meta_tag(&mut meta_tags);

            assert_eq!(meta_tags.len(), 1, "{existing}");
            assert_eq!(meta_tags[0].content, existing, "{existing}");
        }
    }
}

pub(crate) fn is_legacy_comments_show_route(page_extra: &str) -> bool {
    let trimmed = page_extra.trim_matches('/');
    trimmed == "comments/show" || trimmed.starts_with("comments/show/")
}

#[cfg(test)]
mod legacy_comments_show_route_tests {
    use super::is_legacy_comments_show_route;

    #[test]
    fn legacy_comments_show_route_detection_matches_normalized_paths() {
        assert!(is_legacy_comments_show_route("/comments/show"));
        assert!(is_legacy_comments_show_route("comments/show"));
        assert!(is_legacy_comments_show_route("/comments/show/"));
        assert!(is_legacy_comments_show_route("/comments/show/p/2"));
        assert!(!is_legacy_comments_show_route(""));
        assert!(!is_legacy_comments_show_route("/comments"));
        assert!(!is_legacy_comments_show_route("/comments/showcase"));
        assert!(!is_legacy_comments_show_route("/noredirect/true"));
    }
}

#[cfg(test)]
pub(super) mod page_text_batch_tests {
    use super::ViewService;
    use crate::hash::k12_hash;
    use crate::models::text;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::{
        sample_page, sample_revision, state_with_redis_reply,
    };
    use crate::services::render::wikidot_site;
    use crate::services::view::{GetPageView, PageRoute};
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{DbBackend, MockDatabase, MockRow, TransactionTrait};
    use std::collections::HashSet;

    #[tokio::test]
    async fn a_page_view_loads_its_stored_texts_with_one_query() {
        let site = wikidot_site("sample-site", None);
        let texts = ["bar", "body", "source"].map(|contents| text::Model {
            hash: k12_hash(contents.as_bytes()).to_vec(),
            contents: contents.to_owned(),
        });
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_revision()]])
            .append_query_results([[site.clone()], [site.clone()]])
            .append_query_results([texts])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(1, &site);
        ctx.cache_category_scoped_permission(1, Resource::Page, 5, Action::Edit, false);
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );

        let _ = ViewService::page(
            &ctx,
            GetPageView {
                site_id: 1,
                session_token: None,
                route: Some(PageRoute {
                    slug: "sample".to_owned(),
                    extra: String::new(),
                }),
                locales: vec!["en".to_owned()],
            },
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();

        let log = database.into_transaction_log();
        let statements = log
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        let first = statements
            .iter()
            .position(|sql| sql.contains(r#"FROM "text""#))
            .expect("the page view loads its texts");
        assert!(statements[first].contains("= ANY("), "{statements:?}");
        assert!(
            statements[first + 1..]
                .iter()
                .any(|sql| sql.starts_with("SELECT")),
            "the view continues past the texts: {statements:?}",
        );
        assert!(
            statements[first + 1..]
                .iter()
                .all(|sql| !sql.contains(r#"FROM "text""#)),
            "{statements:?}",
        );
    }

    /// Runs `read` as an anonymous visitor of an open site, answering its
    /// queries with `results` in order, and returns its value with the SQL it
    /// sent.
    pub(in crate::services::view) async fn read_view<T>(
        results: impl IntoIterator<Item = Vec<MockRow>>,
        read: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, Vec<String>) {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results(results)
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(1, &wikidot_site("sample-site", None));
        ctx.cache_category_scoped_permission(1, Resource::Page, 5, Action::View, false);
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );
        let value = read(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect();
        (value, queries)
    }
}

#[cfg(test)]
mod article_session_reuse_tests {
    use super::ViewService;
    use crate::models::session;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::{
        sample_page, sample_revision, sample_user, state_with_redis_reply,
    };
    use crate::services::render::wikidot_site;
    use crate::services::view::{GetPageView, PageRoute};
    use crate::types::{Action, Permission, Resource};
    use sea_orm::prelude::IpNetwork;
    use sea_orm::{DbBackend, DbErr, MockDatabase, MockRow, TransactionTrait};
    use std::collections::HashSet;
    use std::net::{IpAddr, Ipv4Addr};
    use time::{Duration, OffsetDateTime};

    fn active_session(user_id: i64) -> session::Model {
        let now = OffsetDateTime::now_utc();
        session::Model {
            session_token: "valid-token".to_owned(),
            user_id,
            created_at: now,
            expires_at: now + Duration::days(30),
            ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))),
            user_agent: "unit-test".to_owned(),
            restricted: false,
            mfa_failed_attempts: 0,
        }
    }

    #[tokio::test]
    async fn anonymous_article_reads_the_public_fence_before_site_lookup() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("site lookup failed".to_owned())])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let error = ViewService::article(
            &ctx,
            GetPageView {
                site_id: 1,
                session_token: None,
                route: Some(PageRoute {
                    slug: "sample".to_owned(),
                    extra: String::new(),
                }),
                locales: vec!["en".to_owned()],
            },
        )
        .await
        .expect_err("the mocked site lookup should fail");

        drop(ctx);
        transaction.rollback().await.unwrap();
        assert!(error.to_string().contains("site"), "{error}");
    }

    fn statements_from(database: sea_orm::DatabaseConnection) -> Vec<String> {
        database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect()
    }

    #[tokio::test]
    async fn authenticated_article_reuses_preloaded_session_without_reloading() {
        let site = wikidot_site("sample-site", None);
        let user = sample_user(42);
        let session = active_session(42);
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[session]])
            .append_query_results([[user.clone()]])
            .append_query_results([[user]])
            .append_query_results([Vec::<MockRow>::new()])
            .append_query_results([Vec::<MockRow>::new()])
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_revision()]])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(1, &site);
        ctx.cache_user_permissions_without_page_roles(
            Some(42),
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );

        let _ = ViewService::article(
            &ctx,
            GetPageView {
                site_id: 1,
                session_token: Some("valid-token".to_owned()),
                route: Some(PageRoute {
                    slug: "sample".to_owned(),
                    extra: String::new(),
                }),
                locales: vec!["en".to_owned()],
            },
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();

        let statements = statements_from(database);
        assert_eq!(
            statements
                .iter()
                .filter(|sql| sql.contains(r#"FROM "session""#))
                .count(),
            1,
            "{statements:?}"
        );
        assert_eq!(
            statements
                .iter()
                .filter(|sql| sql.contains(r#"FROM "user""#))
                .count(),
            2,
            "{statements:?}"
        );
        assert!(
            statements.iter().any(|sql| sql.contains(r#"FROM "page""#)),
            "article should continue into page_with_session: {statements:?}"
        );
    }

    #[tokio::test]
    async fn page_loads_session_and_wraps_session_errors() {
        let site = wikidot_site("sample-site", None);
        let user = sample_user(42);
        let session = active_session(42);
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[session]])
            .append_query_results([[user.clone()]])
            .append_query_results([[user]])
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_revision()]])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(1, &site);

        let _ = ViewService::page(
            &ctx,
            GetPageView {
                site_id: 1,
                session_token: Some("valid-token".to_owned()),
                route: Some(PageRoute {
                    slug: "sample".to_owned(),
                    extra: String::new(),
                }),
                locales: vec!["en".to_owned()],
            },
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();

        let statements = statements_from(database);
        assert_eq!(
            statements
                .iter()
                .filter(|sql| sql.contains(r#"FROM "session""#))
                .count(),
            1,
            "{statements:?}"
        );
        assert!(
            statements.iter().any(|sql| sql.contains(r#"FROM "page""#)),
            "page should pass the loaded session into page_with_session: {statements:?}"
        );

        let err_db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("session db down".to_owned())])
            .into_connection();
        let err_state = state_with_redis_reply(err_db.clone(), b"$1\r\n1\r\n").await;
        let err_tx = err_db.begin().await.unwrap();
        let err_ctx = ServiceContext::new(&err_state, &err_tx);

        let err = ViewService::page(
            &err_ctx,
            GetPageView {
                site_id: 1,
                session_token: Some("broken-token".to_owned()),
                route: Some(PageRoute {
                    slug: "sample".to_owned(),
                    extra: String::new(),
                }),
                locales: vec!["en".to_owned()],
            },
        )
        .await
        .expect_err("session error should propagate");
        drop(err_ctx);
        err_tx.rollback().await.unwrap();

        assert!(
            err.to_string().contains("failed to generate page view"),
            "{err}"
        );
    }
}
