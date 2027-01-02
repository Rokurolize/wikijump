/*
 * services/render/render_options.rs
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

use super::diagnostics::{CorpusRenderScope, CorpusRenderTrace};
use super::include_mode::IncludeMode;
use super::list_pages::ListPagesPagerRoute;
use super::render_budget::SharedRenderCostBudget;
use super::runtime::SharedExpandedIncludeCache;
use super::url_arguments::UrlArguments;
use crate::error::prelude::{Error, ErrorType, Result, StdResult};
use std::collections::BTreeMap;
use std::future::Future;
use std::time::{Duration, Instant};
use tokio::time::timeout;

/// One absolute deadline for a whole render request.
///
/// Expansion, render-slot waits, parsing, rendering, embed-video
/// resolution, and post-render work all draw from the same budget instead
/// of each stage starting a fresh timeout, so the configured render
/// timeout bounds the request end to end. Blocking work abandoned at the
/// deadline keeps holding its render permit until the thread finishes.
#[derive(Clone, Copy)]
pub(super) struct RenderDeadline {
    started: Instant,
    expires_at: Instant,
}

impl RenderDeadline {
    pub(super) fn new(budget: Duration) -> Self {
        let started = Instant::now();
        Self {
            started,
            expires_at: started + budget,
        }
    }

    /// Widen the budget when a later stage learns the request qualifies
    /// for a longer allowance (dense compatibility pages); never shrink.
    pub(super) fn with_budget_at_least(mut self, budget: Duration) -> Self {
        self.expires_at = self.expires_at.max(self.started + budget);
        self
    }

    pub(super) fn remaining(self) -> Duration {
        self.expires_at.saturating_duration_since(Instant::now())
    }

    /// Fail with the render-timeout class when the budget is spent before
    /// a stage starts, instead of spawning work that cannot finish.
    pub(super) fn check(self, stage: &str) -> Result<()> {
        if self.remaining().is_zero() {
            return Err(Error::new(
                format!("render deadline exhausted before {stage}"),
                ErrorType::RenderTimeout,
            )
            .into());
        }
        Ok(())
    }

    /// Await a stage future, failing with `timeout_error` when the
    /// remaining budget runs out first.
    pub(super) async fn run<T, E>(
        self,
        timeout_error: E,
        future: impl Future<Output = StdResult<T, E>>,
    ) -> StdResult<T, E> {
        match timeout(self.remaining(), future).await {
            Ok(result) => result,
            Err(_) => Err(timeout_error),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RenderLifecycle {
    Standalone,
    SavedPage,
    AjaxModule,
    PagePreview,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RenderContext {
    pub(super) current_site_id: Option<i64>,
    pub(super) current_category_id: Option<i64>,
    pub(super) current_page_id: Option<i64>,
    pub(super) text_block_page_id: Option<i64>,
    pub(super) html_block_owner_slug: Option<String>,
    pub(super) lifecycle: RenderLifecycle,
    pub(super) suppress_nested_list_pages: bool,
}

#[derive(Clone, Debug)]
pub(super) struct RenderInnerOptions<'a> {
    pub(super) observed_user_info: Option<Vec<ftml::data::UserInfo<'static>>>,
    pub(super) render_context: RenderContext,
    pub(super) viewer_user_id: Option<i64>,
    pub(super) viewer_identity_is_actual: bool,
    pub(super) current_page_data_form_values: Option<BTreeMap<String, String>>,
    pub(super) inflight_include_wikitext: Option<String>,
    pub(super) max_include_expansions: usize,
    pub(super) include_mode: IncludeMode,
    pub(super) trusted_corpus_render: bool,
    pub(super) render_cost_budget: SharedRenderCostBudget,
    pub(super) expanded_include_cache: SharedExpandedIncludeCache,
    pub(super) trace: Option<(&'a CorpusRenderTrace, CorpusRenderScope)>,
    pub(super) persist_compiled_text: bool,

    pub(super) url: UrlArguments<'a>,
}

#[derive(Clone, Debug)]
pub(super) struct RenderPageOptions<'a> {
    pub(super) max_include_expansions: usize,
    pub(super) trusted_corpus_render: bool,
    pub(super) viewer_user_id: Option<i64>,
    pub(super) viewer_identity_is_actual: bool,
    pub(super) current_page_data_form_values: Option<BTreeMap<String, String>>,
    pub(super) inflight_include_wikitext: Option<String>,

    pub(super) persist_page_artifacts: bool,
    pub(super) parent_render_cost_budget: Option<SharedRenderCostBudget>,

    pub(super) url: UrlArguments<'a>,

    pub(super) trace: Option<&'a CorpusRenderTrace>,
}

#[derive(Clone, Debug)]
pub(super) struct RenderExpansionOptions<'a> {
    pub(super) current_site: Option<crate::models::site::Model>,
    pub(super) current_site_id: Option<i64>,
    pub(super) current_category_id: Option<i64>,
    pub(super) current_page_id: Option<i64>,
    pub(super) viewer_user_id: Option<i64>,
    pub(super) viewer_identity_is_actual: bool,
    pub(super) current_page_data_form_values: Option<BTreeMap<String, String>>,
    pub(super) inflight_include_wikitext: Option<String>,
    pub(super) max_include_expansions: usize,
    pub(super) include_mode: IncludeMode,
    pub(super) trusted_corpus_render: bool,
    pub(super) render_cost_budget: SharedRenderCostBudget,
    pub(super) expanded_include_cache: SharedExpandedIncludeCache,
    pub(super) trace: Option<(&'a CorpusRenderTrace, CorpusRenderScope)>,
    pub(super) url: UrlArguments<'a>,
    pub(super) list_pages_pager_route: ListPagesPagerRoute,
    pub(super) page_preview: bool,
    pub(super) allow_wikidot_styleframe: bool,
    pub(super) suppress_nested_list_pages: bool,
    pub(super) view_independent_compiled: bool,
}

impl RenderContext {
    pub(super) fn none() -> Self {
        Self {
            current_site_id: None,
            current_category_id: None,
            current_page_id: None,
            html_block_owner_slug: None,
            text_block_page_id: None,
            lifecycle: RenderLifecycle::Standalone,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn missing_page(site_id: i64, category_id: Option<i64>) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: category_id,
            current_page_id: None,
            html_block_owner_slug: None,
            text_block_page_id: None,
            lifecycle: RenderLifecycle::Standalone,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn page(site_id: i64, category_id: i64, page_id: i64) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: Some(category_id),
            current_page_id: Some(page_id),
            html_block_owner_slug: None,
            text_block_page_id: Some(page_id),
            lifecycle: RenderLifecycle::SavedPage,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn page_view(site_id: i64, category_id: i64, page_id: i64) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: Some(category_id),
            current_page_id: Some(page_id),
            html_block_owner_slug: None,
            text_block_page_id: None,
            lifecycle: RenderLifecycle::SavedPage,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn page_nav(
        site_id: i64,
        category_id: i64,
        current_page_id: i64,
        html_block_owner_slug: Option<String>,
    ) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: Some(category_id),
            current_page_id: Some(current_page_id),
            html_block_owner_slug,
            text_block_page_id: None,
            lifecycle: RenderLifecycle::SavedPage,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn ajax_module(site_id: i64) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: None,
            current_page_id: Some(0),
            html_block_owner_slug: None,
            text_block_page_id: None,
            lifecycle: RenderLifecycle::AjaxModule,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn page_preview_with_page(
        site_id: i64,
        current_page_id: Option<i64>,
    ) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: None,
            current_page_id,
            html_block_owner_slug: None,
            text_block_page_id: None,
            lifecycle: RenderLifecycle::PagePreview,
            suppress_nested_list_pages: false,
        }
    }

    pub(super) fn list_pages_default_summary(
        site_id: i64,
        category_id: i64,
        page_id: i64,
        page_preview: bool,
    ) -> Self {
        Self {
            current_site_id: Some(site_id),
            current_category_id: (!page_preview).then_some(category_id),
            current_page_id: (!page_preview).then_some(page_id),
            html_block_owner_slug: None,
            text_block_page_id: None,
            lifecycle: if page_preview {
                RenderLifecycle::PagePreview
            } else {
                RenderLifecycle::SavedPage
            },
            suppress_nested_list_pages: true,
        }
    }

    pub(super) fn list_pages_pager_route(&self) -> ListPagesPagerRoute {
        match self.lifecycle {
            RenderLifecycle::Standalone | RenderLifecycle::SavedPage => {
                ListPagesPagerRoute::SavedPage
            }
            RenderLifecycle::AjaxModule | RenderLifecycle::PagePreview => {
                ListPagesPagerRoute::AjaxModuleConnector
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_preview_has_site_state_without_saved_page_identity() {
        assert_eq!(
            RenderContext::page_preview_with_page(7, None),
            RenderContext {
                current_site_id: Some(7),
                current_category_id: None,
                current_page_id: None,
                html_block_owner_slug: None,
                text_block_page_id: None,
                lifecycle: RenderLifecycle::PagePreview,
                suppress_nested_list_pages: false,
            },
        );
        assert_eq!(
            RenderContext::page_preview_with_page(7, None).list_pages_pager_route(),
            ListPagesPagerRoute::AjaxModuleConnector,
        );
    }

    #[test]
    fn each_kind_of_render_knows_only_the_page_it_belongs_to() {
        let route = |context: &RenderContext| context.list_pages_pager_route();
        let saved = RenderContext {
            current_site_id: Some(1),
            current_category_id: Some(2),
            current_page_id: Some(3),
            text_block_page_id: None,
            html_block_owner_slug: None,
            lifecycle: RenderLifecycle::SavedPage,
            suppress_nested_list_pages: false,
        };
        let standalone = RenderContext {
            current_site_id: None,
            current_category_id: None,
            current_page_id: None,
            lifecycle: RenderLifecycle::Standalone,
            ..saved.clone()
        };
        for (context, expected, pager) in [
            (
                RenderContext::none(),
                standalone.clone(),
                ListPagesPagerRoute::SavedPage,
            ),
            (
                RenderContext::missing_page(1, Some(2)),
                RenderContext {
                    current_site_id: Some(1),
                    current_category_id: Some(2),
                    ..standalone
                },
                ListPagesPagerRoute::SavedPage,
            ),
            (
                RenderContext::page(1, 2, 3),
                RenderContext {
                    text_block_page_id: Some(3),
                    ..saved.clone()
                },
                ListPagesPagerRoute::SavedPage,
            ),
            (
                RenderContext::page_view(1, 2, 3),
                saved.clone(),
                ListPagesPagerRoute::SavedPage,
            ),
            (
                RenderContext::page_nav(1, 2, 3, Some("nav:top".to_owned())),
                RenderContext {
                    html_block_owner_slug: Some("nav:top".to_owned()),
                    ..saved.clone()
                },
                ListPagesPagerRoute::SavedPage,
            ),
            (
                RenderContext::ajax_module(1),
                RenderContext {
                    current_category_id: None,
                    current_page_id: Some(0),
                    lifecycle: RenderLifecycle::AjaxModule,
                    ..saved.clone()
                },
                ListPagesPagerRoute::AjaxModuleConnector,
            ),
            (
                RenderContext::list_pages_default_summary(1, 2, 3, false),
                RenderContext {
                    suppress_nested_list_pages: true,
                    ..saved.clone()
                },
                ListPagesPagerRoute::SavedPage,
            ),
            (
                RenderContext::list_pages_default_summary(1, 2, 3, true),
                RenderContext {
                    current_category_id: None,
                    current_page_id: None,
                    lifecycle: RenderLifecycle::PagePreview,
                    suppress_nested_list_pages: true,
                    ..saved
                },
                ListPagesPagerRoute::AjaxModuleConnector,
            ),
        ] {
            assert_eq!(context, expected);
            assert_eq!(route(&context), pager);
        }
    }
}
