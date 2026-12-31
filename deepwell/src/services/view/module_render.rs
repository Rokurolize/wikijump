/*
 * services/view/module_render.rs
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

use super::module_arguments::PageModuleArguments;
use super::service::ViewService;
use crate::error::exn_any_error;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::Model as PageModel;
use crate::models::page_revision::Model as PageRevisionModel;
use crate::models::site::Model as SiteModel;
use crate::services::blueprint::BlueprintPageService;
use crate::services::render::{
    RenderService, SharedRenderCostBudget, StoredBodyEligibilityInput, UrlArguments,
    compiled_generator_is_current, wikitext_has_visibility_sensitive_module,
    wikitext_may_compose_visibility_sensitive_module, wikitext_reads_url_arguments,
    wikitext_requires_runtime_render,
};
use crate::services::score::ScoreService;
use crate::services::settings::SettingsService;
use crate::services::{PageService, ServiceContext, SiteService, TextService};
use crate::types::{PageId, Reference};
use crate::utils::{locale_for_ftml, split_category};
use exn::{ErrorExt, Exn};
use ftml::data::PageInfo;
use ref_map::OptionRefMap;
use std::borrow::Cow;
use std::collections::BTreeSet;

tokio::task_local! {
    static VIEWER_SAFE_RENDER_ACTIVE_PAGES: BTreeSet<(i64, i64)>;
}

const MAX_VIEWER_SAFE_RENDER_DEPTH: usize = 8;

pub(super) struct RenderBodyForModuleArgumentsInput<'a, 'txn> {
    pub ctx: &'a ServiceContext<'txn>,
    pub module_arguments: &'a PageModuleArguments,
    pub wikitext: &'a str,
    pub page: &'a PageModel,
    pub page_revision: &'a PageRevisionModel,
    pub site: &'a SiteModel,
    pub viewer_user_id: Option<i64>,
    pub stored_body_html: String,
    pub parent_render_cost_budget: Option<SharedRenderCostBudget>,
}

pub(super) async fn render_body_for_module_arguments(
    input: RenderBodyForModuleArgumentsInput<'_, '_>,
) -> Result<(
    String,
    Option<crate::services::render::compiled_styles::CompiledStyles>,
)> {
    let RenderBodyForModuleArgumentsInput {
        ctx,
        module_arguments,
        wikitext,
        page,
        page_revision,
        site,
        viewer_user_id,
        stored_body_html,
        parent_render_cost_budget,
    } = input;
    let (category_slug, page_slug) = split_category(&page_revision.slug);
    let alt_title = page_revision.alt_title.ref_map(|title| title.as_str());
    let score = ScoreService::score(ctx, page.page_id).await?;
    let template_page_info = PageInfo {
        page: cow!(page_slug),
        category: cow_opt!(category_slug),
        site: cow!(&site.slug),
        title: cow!(&page_revision.title),
        alt_title: cow_opt!(alt_title),
        score,
        tags: page_revision.tags.iter().map(|tag| cow!(tag)).collect(),
        language: cow!(locale_for_ftml(&site.locale)),
    };
    let wikitext = BlueprintPageService::apply_page_template(
        ctx,
        page.site_id,
        page.page_id,
        &template_page_info,
        category_slug,
        page_slug,
        wikitext.to_owned(),
    )
    .await?;
    let is_direct_visibility_sensitive =
        wikitext_has_visibility_sensitive_module(&wikitext);
    let reads_request_arguments =
        !module_arguments.is_empty() && wikitext_reads_url_arguments(&wikitext);
    let requires_runtime_render = wikitext_requires_runtime_render(&wikitext);
    let layout =
        SettingsService::get_layout(ctx, page.site_id, Some(page.page_id)).await?;
    let is_visibility_sensitive = is_direct_visibility_sensitive
        || wikitext_may_compose_visibility_sensitive_module(&wikitext)
        || crate::services::render::may_compose_pinned_includes(&wikitext, layout);
    let base_page_info = PageInfo {
        page: cow!(page_slug),
        category: cow_opt!(category_slug),
        site: cow!(&site.slug),
        title: cow!(&page_revision.title),
        alt_title: cow_opt!(alt_title),
        score: ftml::data::ScoreValue::Integer(0),
        tags: page_revision.tags.iter().map(|tag| cow!(tag)).collect(),
        language: cow!(locale_for_ftml(&site.locale)),
    };
    if !is_direct_visibility_sensitive
        && !reads_request_arguments
        && !requires_runtime_render
        && compiled_generator_is_current(&page_revision.compiled_generator)
        && RenderService::included_wikitext_allows_stored_body(
            ctx,
            StoredBodyEligibilityInput {
                site,
                page_compiled_at: page_revision.compiled_at,
                page_info: &base_page_info,
                layout,
                wikitext: &wikitext,
                viewer_user_id,
                has_module_arguments: !module_arguments.is_empty(),
            },
        )
        .await?
    {
        if let Some(budget) = parent_render_cost_budget.as_ref() {
            budget
                .charge_expanded_bytes(stored_body_html.len(), "viewer-safe stored body")
                .map_err(|error| Error::new(error.to_string(), ErrorType::Render))?;
        }
        return Ok((stored_body_html, None));
    }

    let active_pages = VIEWER_SAFE_RENDER_ACTIVE_PAGES
        .try_with(|pages| pages.clone())
        .unwrap_or_default();
    let page_key = (page.site_id, page.page_id);
    if active_pages.contains(&page_key)
        || active_pages.len() >= MAX_VIEWER_SAFE_RENDER_DEPTH
    {
        warn!(
            "Serving a viewer-safe fallback for page ID {} because its render re-entered an in-progress render of the same page",
            page.page_id,
        );
        return Ok((
            timeout_fallback_body(is_visibility_sensitive, stored_body_html),
            is_visibility_sensitive.then(Default::default),
        ));
    }

    let id = PageId {
        site_id: page.site_id,
        category_id: page.page_category_id,
        page_id: page.page_id,
    };

    let page_info = PageInfo {
        score,
        ..base_page_info
    };

    let mut scoped_pages = active_pages;
    scoped_pages.insert(page_key);
    let output = VIEWER_SAFE_RENDER_ACTIVE_PAGES
        .scope(scoped_pages, async {
            RenderService::render_page_body_for_viewer_with_budget(
                ctx,
                wikitext,
                &page_info,
                layout,
                id,
                viewer_user_id,
                UrlArguments {
                    tag: module_arguments.tag.as_deref(),
                    page: module_arguments.page,
                    category: module_arguments.category.as_deref(),
                    offset: module_arguments.offset,
                    data: module_arguments.data.as_deref(),
                    path_arguments: &module_arguments.path_arguments,
                },
                parent_render_cost_budget,
            )
            .await
        })
        .await;

    match output {
        Ok((body, styles)) => Ok((body, Some(styles))),
        Err(error) if saved_render_answers_failed_render(module_arguments, &error) => {
            if is_visibility_sensitive {
                warn!(
                    "Serving a viewer-safe timeout fallback for page ID {} after the live render timed out",
                    page.page_id,
                );
            } else {
                warn!(
                    "Serving the saved render of page ID {} after the live render timed out",
                    page.page_id,
                );
            }
            Ok((
                timeout_fallback_body(is_visibility_sensitive, stored_body_html),
                is_visibility_sensitive.then(Default::default),
            ))
        }
        Err(error) => Err(error),
    }
}

impl ViewService {
    #[allow(clippy::too_many_arguments)]
    pub async fn viewer_safe_compiled_body(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        page_revision: &PageRevisionModel,
        wikitext: Option<&str>,
        viewer_user_id: Option<i64>,
        stored_body: String,
    ) -> Result<String> {
        viewer_safe_compiled_body(
            ctx,
            site_id,
            page_id,
            page_revision,
            wikitext,
            viewer_user_id,
            stored_body,
        )
        .await
    }
}

pub(crate) async fn viewer_safe_compiled_body(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    page_revision: &PageRevisionModel,
    wikitext: Option<&str>,
    viewer_user_id: Option<i64>,
    stored_body: String,
) -> Result<String> {
    viewer_safe_compiled_body_with_budget(
        ctx,
        site_id,
        page_id,
        page_revision,
        wikitext,
        viewer_user_id,
        stored_body,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn viewer_safe_compiled_body_with_budget(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    page_revision: &PageRevisionModel,
    wikitext: Option<&str>,
    viewer_user_id: Option<i64>,
    stored_body: String,
    parent_render_cost_budget: Option<SharedRenderCostBudget>,
) -> Result<String> {
    let wikitext = match wikitext {
        Some(wikitext) => Cow::Borrowed(wikitext),
        None => Cow::Owned(
            TextService::get(ctx, &page_revision.wikitext_hash)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load wikitext for viewer-safe body",
                        ErrorType::Page,
                    )
                })?,
        ),
    };
    let (page, site) = tokio::try_join!(
        PageService::get_direct(ctx, page_id, true),
        SiteService::get(ctx, Reference::Id(site_id)),
    )
    .or_raise(|| {
        Error::new("failed to load page for viewer-safe body", ErrorType::Page)
    })?;
    if page.site_id != site.site_id {
        return Err(Error::new("page does not exist", ErrorType::Page).raise());
    }
    let (body, _) = render_body_for_module_arguments(RenderBodyForModuleArgumentsInput {
        ctx,
        module_arguments: &PageModuleArguments::default(),
        wikitext: &wikitext,
        page: &page,
        page_revision,
        site: &site,
        viewer_user_id,
        stored_body_html: stored_body,
        parent_render_cost_budget,
    })
    .await?;
    Ok(body)
}

pub(crate) const VIEWER_SAFE_TIMEOUT_FALLBACK_HTML: &str = r#"<div class="wikidot-runtime-module" data-wikidot-module="visibility-sensitive-timeout"></div>"#;

fn timeout_fallback_body(
    is_visibility_sensitive: bool,
    stored_body_html: String,
) -> String {
    if is_visibility_sensitive {
        VIEWER_SAFE_TIMEOUT_FALLBACK_HTML.to_owned()
    } else {
        stored_body_html
    }
}

fn saved_render_answers_failed_render(
    module_arguments: &PageModuleArguments,
    error: &Exn<Error>,
) -> bool {
    module_arguments.is_empty()
        && exn_any_error(error, |error| {
            matches!(error.error_type, ErrorType::RenderTimeout)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::page;
    use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_revision, sample_site, sample_text,
    };
    use crate::services::render::render_budget::RenderCostBudget;
    use exn::{ErrorExt, ResultExt};
    use sea_orm::Value;
    use std::sync::Arc;
    use std::time::Duration;

    fn failed_render(error_type: ErrorType) -> Exn<Error> {
        Err::<(), _>(Error::new("inner render failure", error_type).raise())
            .or_raise(|| Error::new("failed to render page", ErrorType::Render))
            .unwrap_err()
    }

    #[test]
    fn saved_render_answers_only_a_timed_out_bare_url() {
        let bare = PageModuleArguments::default();
        assert!(bare.is_empty());
        assert!(saved_render_answers_failed_render(
            &bare,
            &failed_render(ErrorType::RenderTimeout),
        ));
        assert!(!saved_render_answers_failed_render(
            &bare,
            &failed_render(ErrorType::Render),
        ));

        let paged = PageModuleArguments {
            page: Some(2),
            ..PageModuleArguments::default()
        };
        assert!(!saved_render_answers_failed_render(
            &paged,
            &failed_render(ErrorType::RenderTimeout),
        ));
    }

    #[test]
    fn timeout_fallback_preserves_plain_and_gates_sensitive_pages() {
        let plain_html = String::from("<p>Plain body</p>");
        assert_eq!(
            timeout_fallback_body(
                wikitext_may_compose_visibility_sensitive_module("Plain body"),
                plain_html.clone(),
            ),
            plain_html,
        );

        let leaky_html = String::from("<p>LEAKED_GATED_SITE</p>");
        for wikitext in [
            "[[module PlatformActivity]]",
            "[[module PlatformSites]]",
            "[[module SiteChanges]]",
            "[[include component:activity]]",
            "[[module ListPages name=\"x\"]]\n%%preview%%\n[[/module]]",
        ] {
            let fallback = timeout_fallback_body(
                wikitext_may_compose_visibility_sensitive_module(wikitext),
                leaky_html.clone(),
            );
            assert_eq!(fallback, VIEWER_SAFE_TIMEOUT_FALLBACK_HTML);
            assert!(!fallback.contains("LEAKED_GATED_SITE"));
        }
    }

    const STORED: &str = "<p>stored</p>";

    fn wiki() -> TestDatabase {
        TestDatabase::new()
            .rows::<page::Model>(["FROM \"page\"", "_template'"], [])
            .rows::<page::Model>(["FROM \"page\"", "component:activity"], [])
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"site\"", [sample_site()])
            .rows("FROM \"page_category\"", [sample_category("_default")])
            .rows("FROM \"page_vote\"", [row([("sum", Value::from(5_i64))])])
            .rows("FROM \"text\"", [sample_text("Fresh words")])
    }

    fn revision_from_an_older_renderer() -> PageRevisionModel {
        PageRevisionModel {
            compiled_generator: "older".to_owned(),
            tags: vec!["scp".to_owned()],
            alt_title: Some("Other title".to_owned()),
            ..sample_revision()
        }
    }

    async fn body(
        ctx: &ServiceContext<'_>,
        revision: &PageRevisionModel,
        wikitext: Option<&str>,
    ) -> Result<String> {
        ViewService::viewer_safe_compiled_body(
            ctx,
            1,
            10,
            revision,
            wikitext,
            None,
            STORED.to_owned(),
        )
        .await
    }

    async fn wiki_without_render_time() -> TestRuntime {
        let mut runtime = wiki().start().await;
        let config = &mut Arc::get_mut(&mut runtime.state).unwrap().config;
        config.preprocess_timeout = Duration::ZERO;
        config.render_timeout = Duration::ZERO;
        runtime
    }

    #[tokio::test]
    async fn a_current_static_page_is_served_from_its_stored_body() {
        let runtime = wiki().start().await;
        let revision = sample_revision();
        let stored = async |ctx: &ServiceContext<'_>| body(ctx, &revision, None).await;
        assert_eq!(stored(&runtime.ctx()).await.unwrap(), STORED);
        assert_eq!(runtime.count("FROM \"text\""), 1);
        assert!(runtime.assert_every_failure_is_reported(stored).await >= 5);
    }

    #[tokio::test]
    async fn a_stored_body_is_charged_to_the_enclosing_render() {
        let runtime = wiki().start().await;
        for (limit, fits) in [(STORED.len(), true), (STORED.len() - 1, false)] {
            let budget = RenderCostBudget::with_expanded_byte_budget(1_024, limit);
            let result = viewer_safe_compiled_body_with_budget(
                &runtime.ctx(),
                1,
                10,
                &sample_revision(),
                Some("Plain words"),
                None,
                STORED.to_owned(),
                Some(budget),
            )
            .await;
            assert_eq!(result.is_ok(), fits, "limit {limit}");
        }
    }

    #[tokio::test]
    async fn a_page_from_an_older_renderer_is_rendered_again() {
        let runtime = wiki().start().await;
        let revision = revision_from_an_older_renderer();
        let html = body(&runtime.ctx(), &revision, None).await.unwrap();
        assert!(html.contains("Fresh words"), "{html}");
        assert!(!html.contains("stored"), "{html}");
    }

    #[tokio::test]
    async fn a_page_of_another_site_does_not_exist() {
        let runtime = TestDatabase::new()
            .rows(
                "FROM \"page\"",
                [page::Model {
                    site_id: 2,
                    ..sample_page()
                }],
            )
            .rows("FROM \"site\"", [sample_site()])
            .start()
            .await;
        let error = body(&runtime.ctx(), &sample_revision(), Some("Plain words"))
            .await
            .unwrap_err();
        assert!(format!("{error:?}").contains("page does not exist"));
        assert_eq!(runtime.count("FROM \"page_vote\""), 0);
    }

    #[tokio::test]
    async fn a_page_that_renders_itself_gets_its_stored_body() {
        let runtime = wiki().start().await;
        let revision = revision_from_an_older_renderer();
        let ctx = runtime.ctx();
        let too_deep = (0..MAX_VIEWER_SAFE_RENDER_DEPTH as i64)
            .map(|page_id| (2, page_id))
            .collect();
        for active_pages in [BTreeSet::from([(1, 10)]), too_deep] {
            let html = VIEWER_SAFE_RENDER_ACTIVE_PAGES
                .scope(active_pages, body(&ctx, &revision, Some("Fresh words")))
                .await
                .unwrap();
            assert_eq!(html, STORED);
        }
    }

    #[tokio::test]
    async fn a_timed_out_render_falls_back_without_leaking_gated_content() {
        let runtime = wiki_without_render_time().await;
        let revision = revision_from_an_older_renderer();
        for (wikitext, expected) in [
            ("Fresh words", STORED),
            (
                "[[include component:activity]]",
                VIEWER_SAFE_TIMEOUT_FALLBACK_HTML,
            ),
        ] {
            let html = body(&runtime.ctx(), &revision, Some(wikitext))
                .await
                .unwrap();
            assert_eq!(html, expected, "{wikitext}");
        }
    }

    #[tokio::test]
    async fn a_render_that_breaks_is_an_error_and_not_a_stale_page() {
        let runtime = wiki().start().await;
        runtime.state.render_permits.close();
        let error = body(
            &runtime.ctx(),
            &revision_from_an_older_renderer(),
            Some("Fresh words"),
        )
        .await
        .unwrap_err();
        assert!(!exn_any_error(&error, |error| matches!(
            error.error_type,
            ErrorType::RenderTimeout
        )));
    }
}
