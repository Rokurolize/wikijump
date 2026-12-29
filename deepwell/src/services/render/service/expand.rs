/*
 * services/render/service/expand.rs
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

use super::{
    BTreeMap, CompatHtmlFragments, CompatTextFragments, CorpusRenderDimension,
    CorpusRenderScope, CorpusRenderStage, Cow, Error, ErrorType,
    ExpandNextPreviousPageModulesArgs, ExpandPageIndexModulesArgs, InFlightIncludeSource,
    IncludeExpansion, IncludeExpansionBudget, IncludeExpansionOptions, IncludeMode,
    IncludeSourceCache, InnerPreparedRenderWikitext, Instant, Layout, ListPagesExpansion,
    ListPagesExpansionArgs, ListPagesExpansionOptions, NextPreviousPageExpansion,
    PageContextSnapshot, PageId, PageInfo, PageQueryService, PageRatingType, PageRef,
    RATE_MODULE_REGEX, RateModuleContext, Reference, RenderContextKind, RenderCostBudget,
    RenderExpansionOptions, RenderProtectionBundle, RenderProtectionParts, RenderService,
    Result, ResultExt, RootMetacomponentContext, RuntimeCssInsertion,
    RuntimeModuleExpansionState, ScoreService, SecondaryRuntimeModuleExpansionOptions,
    ServiceContext, SettingsService, SharedExpandedIncludeCache, SiteService, StageGuard,
    UnifiedConditionalContext, UrlArguments, WikidotCompatLinkTitleMap,
    WikidotWikipediaLink, WikitextSettings, collect_external_component_targets,
    corpus_include_expansion_limit, corpus_replay_syntax_features, elapsed_micros,
    expand_collapse_all_buttons, expand_figure_blocks, expand_page_index_modules,
    expand_plaintext_date_blocks, expand_url_data_tokens, expand_wikitext_components,
    extract_css_modules_with_runtime_insertions, extract_image_caption_attributes, ftml,
    inspect_unified_if_dependencies, neutralize_authored_markers,
    normalize_empty_date_blocks, protect_authored_runtime_marker_literals,
    protect_css_modules_before_first_list_pages,
    protect_generated_parser_function_comment_gates, remove_enclosed_iftags_markers,
    remove_unresolved_include_comment_branches, replace_recursive_list_pages_with_error,
    resolve_footnote_references, resolve_gate_bearing_div_heads,
    resolve_ifcontext_blocks, resolve_iflocked_blocks,
    resolve_page_variables_and_contexts, resolve_unified_conditionals,
    restore_unexpanded_include_openings, select_root_metacomponent_documentation,
    truncate_wikidot_heads_at_exhibited_gates, wikitext_has_components,
    wikitext_has_executable_ifcontext, wikitext_has_executable_iflocked,
    wikitext_has_page_contexts_or_variables,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CorpusReplayExpandedWikitext {
    pub wikitext: String,
    pub page_info: PageInfo<'static>,
    pub settings: WikitextSettings,
    pub id: PageId,
    pub included_pages: Vec<PageRef>,
    pub cumulative_expanded_bytes_charged: usize,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
}

impl CorpusReplayExpandedWikitext {
    #[inline]
    pub fn included_page_count(&self) -> usize {
        self.included_pages.len()
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct CorpusReplayStageTimings {
    pub normalization_us: u64,
    pub outer_protection_us: u64,
    pub fallback_check_us: u64,
    pub inner_protection_us: u64,
    pub preprocess_us: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct CorpusReplaySyntaxFeatures {
    pub bytes: usize,
    pub lines: usize,
    pub max_line_bytes: usize,
    pub block_markers: usize,
    pub quote_prefixed_lines: usize,
    pub ordered_list_lines: usize,
    pub unordered_list_lines: usize,
    pub table_lines: usize,
    pub inline_delimiter_markers: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CorpusReplayPreparationStage {
    Normalization,
    OuterProtection,
    FallbackCheck,
    InnerProtection,
    Preprocess,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CorpusReplayPreparedWikitext {
    pub wikitext: String,
    pub page_info: PageInfo<'static>,
    pub settings: WikitextSettings,
    pub id: PageId,
    pub included_pages: Vec<PageRef>,
    pub compatibility_fallback: bool,
    pub preprocessed: bool,
    pub timings: CorpusReplayStageTimings,
    pub features: CorpusReplaySyntaxFeatures,
    pub(in crate::services::render) wikidot_css_modules: Vec<String>,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
}

#[derive(Debug)]
pub(in crate::services::render) struct ExpandedRenderWikitext {
    pub(in crate::services::render) wikitext: String,
    pub(in crate::services::render) theme_previewer_blank: bool,
    pub(in crate::services::render) theme_previewer_url: Option<String>,
    pub(in crate::services::render) included_pages: Vec<PageRef>,
    pub(in crate::services::render) expanded_include_count: usize,
    pub(in crate::services::render) nested_list_pages_suppressed: bool,
    pub(in crate::services::render) url_offset_list_pages_content_bytes: usize,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    pub(in crate::services::render) runtime_css_insertions: Vec<RuntimeCssInsertion>,
}

#[derive(Debug)]
pub(in crate::services::render) struct OuterPreparedRenderWikitext {
    pub(in crate::services::render) wikitext: String,
    pub(in crate::services::render) included_pages: Vec<PageRef>,
    pub(in crate::services::render) url_offset_list_pages_content_bytes: usize,
    pub(in crate::services::render) protection: RenderProtectionBundle,
    pub(in crate::services::render) compatibility_fallback: bool,
    pub(in crate::services::render) timings: CorpusReplayStageTimings,
}

impl RenderService {
    pub(crate) async fn expand_corpus_replay_wikitext(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: PageInfo<'static>,
        settings: WikitextSettings,
        id: PageId,
    ) -> Result<CorpusReplayExpandedWikitext> {
        let render_cost_budget = RenderCostBudget::new_default();
        let expanded = Self::expand_render_wikitext(
            ctx,
            wikitext,
            &page_info,
            &settings,
            RenderExpansionOptions {
                current_site_id: Some(id.site_id),
                current_category_id: Some(id.category_id),
                current_page_id: Some(id.page_id),
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions: corpus_include_expansion_limit(ctx.config()),
                include_mode: IncludeMode::All,
                trusted_corpus_render: true,
                render_cost_budget: render_cost_budget.clone(),
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                url: UrlArguments::default(),
                list_pages_pager_route:
                    super::super::list_pages::ListPagesPagerRoute::SavedPage,
                page_preview: false,
                suppress_nested_list_pages: false,
                view_independent_compiled: false,
            },
        )
        .await?;

        Ok(CorpusReplayExpandedWikitext {
            wikitext: expanded.wikitext,
            page_info,
            settings,
            id,
            included_pages: expanded.included_pages,
            cumulative_expanded_bytes_charged: render_cost_budget
                .charged_expanded_bytes(),
            wikidot_compat_html: expanded.wikidot_compat_html,
            wikidot_compat_text: expanded.wikidot_compat_text,
        })
    }

    pub(crate) fn prepare_corpus_replay_wikitext_with_observer(
        input: CorpusReplayExpandedWikitext,
        mut observer: impl FnMut(CorpusReplayPreparationStage),
    ) -> CorpusReplayPreparedWikitext {
        let CorpusReplayExpandedWikitext {
            wikitext,
            page_info,
            settings,
            id,
            included_pages,
            cumulative_expanded_bytes_charged: _,
            wikidot_compat_html,
            wikidot_compat_text,
        } = input;
        let expanded = ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikitext,
            included_pages,
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            wikidot_compat_html,
            wikidot_compat_text,
            runtime_css_insertions: Vec::new(),
        };
        let outer = Self::prepare_outer_render_wikitext_observed(
            expanded,
            &page_info,
            &settings,
            &mut observer,
        );

        if outer.compatibility_fallback {
            let RenderProtectionParts {
                wikidot_css_modules,
                wikidot_compat_html,
                wikidot_compat_text,
                native_list_wikipedia_links,
                ..
            } = outer.protection.into_parts();
            let features = corpus_replay_syntax_features(&outer.wikitext);
            return CorpusReplayPreparedWikitext {
                wikitext: outer.wikitext,
                page_info,
                settings,
                id,
                included_pages: outer.included_pages,
                compatibility_fallback: true,
                preprocessed: false,
                timings: outer.timings,
                features,
                wikidot_css_modules,
                wikidot_compat_html,
                wikidot_compat_text,
                native_list_wikipedia_links,
            };
        }

        let inner =
            Self::prepare_inner_render_wikitext_observed(outer, &settings, &mut observer);
        let RenderProtectionParts {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            ..
        } = inner.protection.into_parts();
        let features = corpus_replay_syntax_features(&inner.wikitext);
        CorpusReplayPreparedWikitext {
            wikitext: inner.wikitext,
            page_info,
            settings,
            id,
            included_pages: inner.included_pages,
            compatibility_fallback: false,
            preprocessed: true,
            timings: inner.timings,
            features,
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
        }
    }

    pub(in crate::services::render) async fn expand_render_wikitext(
        ctx: &ServiceContext<'_>,
        mut wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        options: RenderExpansionOptions<'_>,
    ) -> Result<ExpandedRenderWikitext> {
        let RenderExpansionOptions {
            current_site_id,
            current_category_id,
            current_page_id,
            viewer_user_id,
            viewer_identity_is_actual,
            current_page_data_form_values,
            inflight_include_wikitext,
            max_include_expansions,
            include_mode,
            trusted_corpus_render,
            render_cost_budget,
            expanded_include_cache,
            trace,
            url,
            list_pages_pager_route,
            page_preview,
            suppress_nested_list_pages,
            view_independent_compiled,
        } = options;
        let backlinks_page_id = current_page_id;
        let next_previous_page_id = current_page_id;
        // A page preview with no context page (a new, unsaved page) has no
        // saved tags to resolve [[iftags]] against; live PagePreviewModule
        // omits both gate branches in that case. Previews of existing pages
        // resolve gates against the page's saved tags, like saved renders.
        let preview_omit_iftags = page_preview && current_page_id.is_none();
        let current_page_id = (!page_preview).then_some(current_page_id).flatten();
        let make_error =
            || Error::new("failed to perform render operation", ErrorType::Render);
        let mut include_budget =
            IncludeExpansionBudget::new(max_include_expansions, trusted_corpus_render);
        let initial_include_expansions = include_budget.remaining;
        let mut include_source_cache = IncludeSourceCache::default();
        include_source_cache.expanded_includes = expanded_include_cache;
        if let (Some(site_id), Some(page_id), Some(wikitext)) =
            (current_site_id, current_page_id, inflight_include_wikitext)
        {
            include_source_cache.inflight_include_source = Some(InFlightIncludeSource {
                site_id,
                page_id,
                wikitext: wikitext.into(),
            });
        }
        select_root_metacomponent_documentation(
            &mut wikitext,
            RootMetacomponentContext::from_root_tags(&page_info.tags),
        );
        if settings.layout.legacy() {
            Self::trim_wikidot_document_leading_whitespace(&mut wikitext);
        }
        if settings.enable_page_syntax {
            wikitext =
                super::super::preview_module::extract_preview_module_metadata(&wikitext)
                    .wikitext;
            wikitext = super::super::overrides_module::extract_metadata_override_modules(
                &wikitext,
            )
            .wikitext;
        }
        let enable_legacy_includes = match current_site_id {
            Some(site_id) => SiteService::get_optional(ctx, Reference::Id(site_id))
                .await?
                .map(|site| site.enable_legacy_includes)
                .unwrap_or(true),
            None => true,
        };
        let nav_cache = ctx.render_ahead_cache().filter(|_| {
            settings.mode == super::WikitextMode::PageNav
                && view_independent_compiled
                && !suppress_nested_list_pages
                && viewer_user_id.is_none()
        });
        let mut wikidot_compat_text = match nav_cache {
            Some(cache) => cache.nav_syntax.text_fragments(&wikitext),
            None => CompatTextFragments::new(&wikitext),
        };
        let mut included_pages = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::ImagePrelude);
            if settings.enable_page_syntax && enable_legacy_includes {
                Self::expand_wikidot_image_block_includes(&mut wikitext, page_info, None)
            } else {
                Vec::new()
            }
        };
        let IncludeExpansion {
            wikitext: mut expanded_wikitext,
            included_pages: expanded_included_pages,
            expanded_include_count,
        } = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::Includes);
            Self::expand_includes(
                ctx,
                wikitext,
                page_info,
                page_info.site.as_ref(),
                settings,
                IncludeExpansionOptions {
                    current_site_id,
                    source_attachment_owner: None,
                    source_cache: &mut include_source_cache,
                    compat_text: &mut wikidot_compat_text,
                    enable_legacy_includes,
                    expand_wikidot_image_blocks: true,
                    omit_iftags_branches: preview_omit_iftags,
                    budget: include_budget,
                    render_cost_budget: render_cost_budget.clone(),
                    include_mode,
                },
            )
            .await
            .or_raise(make_error)?
        };
        remove_enclosed_iftags_markers(&mut expanded_wikitext);
        wikitext = expanded_wikitext;
        included_pages.extend(expanded_included_pages);
        include_budget.consume(expanded_include_count);
        Self::normalize_wikidot_alignment_markers(
            &mut wikitext,
            &mut wikidot_compat_text,
        );
        {
            let _stage = StageGuard::new(trace, CorpusRenderStage::PostInclude);
            let generated_comment_gates =
                protect_generated_parser_function_comment_gates(&mut wikitext);
            remove_unresolved_include_comment_branches(&mut wikitext);
            if let Some((opening, closing, standalone_closing)) = generated_comment_gates
            {
                wikitext = wikitext
                    .replace(&opening, "[!--")
                    .replace(&closing, "--]")
                    .replace(&standalone_closing, "[!-- --]");
            }
            Self::prepare_wikidot_conditionals_for_include_expansion(
                &mut wikitext,
                page_info,
                &mut wikidot_compat_text,
            );
            if wikitext_has_executable_iflocked(&wikitext) {
                let active_lock = match current_page_id {
                    Some(page_id) => {
                        crate::services::PageLockService::get_active_lock_for_page(
                            ctx, page_id,
                        )
                        .await
                        .or_raise(make_error)?
                        .map(|lock| lock.lock_type)
                    }
                    None => None,
                };
                resolve_iflocked_blocks(
                    &mut wikitext,
                    active_lock,
                    &mut wikidot_compat_text,
                );
            }
            if wikitext_has_executable_ifcontext(&wikitext) {
                resolve_ifcontext_blocks(&mut wikitext, RenderContextKind::Page);
            }
            if wikitext_has_components(&wikitext) {
                let external_targets = collect_external_component_targets(&wikitext);
                let mut loaded_components = BTreeMap::new();
                if let Some(site_id) = current_site_id {
                    for slug in external_targets {
                        if let Ok(Some(page)) =
                            crate::services::PageService::get_optional(
                                ctx,
                                site_id,
                                crate::types::Reference::Slug(Cow::Borrowed(&slug)),
                            )
                            .await
                            && let Ok(batch) = crate::services::PageRevisionService::get_latest_title_and_wikitext_batch(
                                ctx,
                                site_id,
                                &[page.page_id],
                            )
                            .await
                            && let Some(Some((_, source))) = batch.get(&page.page_id)
                        {
                            let mut resolved = source.clone();
                            if wikitext_has_executable_ifcontext(&resolved) {
                                resolve_ifcontext_blocks(
                                    &mut resolved,
                                    RenderContextKind::Component,
                                );
                            }
                            loaded_components.insert(slug, resolved);
                        }
                    }
                }
                expand_wikitext_components(&mut wikitext, &|target| {
                    loaded_components.get(target).cloned()
                });
            }
            expand_url_data_tokens(&mut wikitext, url);
            let unified_if_deps = inspect_unified_if_dependencies(&wikitext);
            if unified_if_deps.has_any {
                let active_lock = if unified_if_deps.lock_state {
                    match current_page_id {
                        Some(page_id) => {
                            crate::services::PageLockService::get_active_lock_for_page(
                                ctx, page_id,
                            )
                            .await
                            .or_raise(make_error)?
                            .map(|lock| lock.lock_type)
                        }
                        None => None,
                    }
                } else {
                    None
                };
                resolve_unified_conditionals(
                    &mut wikitext,
                    &UnifiedConditionalContext {
                        page_info,
                        active_lock,
                        viewer_user_id,
                        viewer_identity_is_actual,
                        url,
                    },
                );
            }
            if !page_info.page.as_ref().starts_with('_')
                && wikitext_has_page_contexts_or_variables(&wikitext)
            {
                let root_snapshot = if let (Some(site_id), Some(page_id)) =
                    (current_site_id, current_page_id)
                {
                    crate::services::render::load_page_template_snapshot(
                        ctx,
                        site_id,
                        page_id,
                        page_info,
                        &wikitext,
                        viewer_user_id,
                        None,
                        false,
                    )
                    .await
                    .or_raise(make_error)?
                } else {
                    PageContextSnapshot::from_page_info(page_info)
                };
                let explicit_pages =
                    super::super::page_context::collect_explicit_context_pages(&wikitext);
                let mut context_snapshots = BTreeMap::new();
                if let Some(site_id) = current_site_id {
                    for slug in explicit_pages {
                        if let Ok(Some(page)) =
                            crate::services::PageService::get_optional(
                                ctx,
                                site_id,
                                crate::types::Reference::Slug(Cow::Borrowed(&slug)),
                            )
                            .await
                        {
                            let title = crate::services::PageRevisionService::get_latest_title_and_wikitext_batch(
                                ctx,
                                site_id,
                                &[page.page_id],
                            )
                            .await
                            .ok()
                            .and_then(|mut batch| batch.remove(&page.page_id).flatten())
                            .map(|(title, _)| title)
                            .unwrap_or_else(|| slug.clone());
                            let score =
                                crate::services::ScoreService::score(ctx, page.page_id)
                                    .await
                                    .unwrap_or(ftml::data::ScoreValue::Integer(0));
                            let (category, name) = slug
                                .split_once(':')
                                .map_or(("_default", slug.as_str()), |(c, n)| (c, n));
                            let rating = match score {
                                ftml::data::ScoreValue::Integer(n) => n.to_string(),
                                ftml::data::ScoreValue::Float(f) => format!("{f:.1}"),
                            };
                            context_snapshots.insert(
                                slug.clone(),
                                PageContextSnapshot {
                                    fullname: slug.clone(),
                                    name: name.to_owned(),
                                    category: category.to_owned(),
                                    title,
                                    alt_title: None,
                                    site: page_info.site.as_ref().to_owned(),
                                    tags: Vec::new(),
                                    rating,
                                    language: page_info.language.as_ref().to_owned(),
                                    parent_fullname: None,
                                    parent_title: None,
                                    created_by: None,
                                    created_at: None,
                                    created_by_unix: None,
                                    created_by_id: None,
                                    created_by_wikidot_profile: false,
                                    updated_by: None,
                                    updated_at: None,
                                    updated_by_unix: None,
                                    updated_by_id: None,
                                    updated_by_wikidot_profile: false,
                                    commented_by: None,
                                    commented_at: None,
                                    commented_by_unix: None,
                                    commented_by_id: None,
                                    commented_by_wikidot_profile: false,
                                    comments: None,
                                    children: None,
                                    size: None,
                                    rating_votes: None,
                                    rating_percent: None,
                                    rating_type: None,
                                    revisions: None,
                                    site_title: None,
                                    site_domain: None,
                                    summary: None,
                                    first_paragraph: None,
                                    missing_page_name: None,
                                },
                            );
                        }
                    }
                }
                resolve_page_variables_and_contexts(
                    &mut wikitext,
                    &root_snapshot,
                    &|target| context_snapshots.get(target).cloned(),
                );
            }
            neutralize_authored_markers(&mut wikitext);
            protect_authored_runtime_marker_literals(
                &mut wikitext,
                &mut wikidot_compat_text,
            );
        }
        let mut wikidot_compat_html = match nav_cache {
            Some(cache) => cache.nav_syntax.html_fragments(&wikitext),
            None => CompatHtmlFragments::new(&wikitext),
        };
        wikitext = super::super::runtime_modules::expand_logged_out_modules(
            wikitext,
            settings,
            viewer_user_id,
            viewer_identity_is_actual,
            view_independent_compiled,
            &mut wikidot_compat_html,
        );
        let mut nested_list_pages_suppressed = false;
        if suppress_nested_list_pages {
            let (replaced_wikitext, replaced_nested_list_pages) =
                replace_recursive_list_pages_with_error(
                    &wikitext,
                    &mut wikidot_compat_html,
                    &render_cost_budget,
                );
            wikitext = replaced_wikitext;
            nested_list_pages_suppressed = replaced_nested_list_pages;
        }
        let ListPagesExpansion {
            wikitext: expanded_wikitext,
            included_pages: list_pages_included_pages,
            expanded_include_count: list_pages_expanded_include_count,
            url_offset_content_bytes,
            runtime_css_insertions,
        } = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::ListPages);
            let protected_css =
                protect_css_modules_before_first_list_pages(&mut wikitext, settings);
            let mut expansion = Self::expand_list_pages(ListPagesExpansionArgs {
                ctx,
                wikitext,
                page_info,
                settings,
                compat_html: &mut wikidot_compat_html,
                include_source_cache: &mut include_source_cache,
                compat_text: &mut wikidot_compat_text,
                options: ListPagesExpansionOptions {
                    current_site_id,
                    current_page_id,
                    current_page_data_form_values,
                    page_preview,
                    viewer_user_id,
                    include_budget,
                    render_cost_budget: render_cost_budget.clone(),
                    url,
                    pager_route: list_pages_pager_route,
                },
            })
            .await
            .or_raise(make_error)?;
            restore_unexpanded_include_openings(&mut expansion.wikitext);
            if let Some(protected_css) = protected_css {
                expansion.wikitext = protected_css.restore(&expansion.wikitext);
            }
            expansion
        };
        wikitext = expanded_wikitext;
        included_pages.extend(list_pages_included_pages);
        include_budget.consume(list_pages_expanded_include_count);
        let theme_previewer_blank = !page_preview
            && super::super::runtime_modules::has_theme_previewer_blank(&wikitext);
        let theme_previewer_url = if page_preview {
            None
        } else {
            super::super::runtime_modules::theme_previewer_url(&wikitext)
        };
        let mut module_query_cache =
            super::super::categories::ModuleQueryCache::default();
        let member_gated_module_access =
            super::super::runtime_modules::MemberGatedModuleAccess::new(
                current_site_id,
                viewer_user_id,
            );
        {
            let mut runtime_module_expansion_state = RuntimeModuleExpansionState {
                module_query_cache: &mut module_query_cache,
                compat_text: &mut wikidot_compat_text,
                compat_html: &mut wikidot_compat_html,
            };
            wikitext = Box::pin(Self::expand_secondary_runtime_modules(
                ctx,
                wikitext,
                page_info,
                settings,
                SecondaryRuntimeModuleExpansionOptions {
                    current_site_id,
                    current_page_id,
                    viewer_user_id,
                    member_gated_module_access: &member_gated_module_access,
                    page_preview,
                    view_independent_compiled,
                    url,
                    trace,
                },
                &mut runtime_module_expansion_state,
            ))
            .await
            .or_raise(make_error)?;
        }
        wikitext = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::Backlinks);
            let wikitext = Self::expand_backlinks_modules(
                ctx,
                wikitext,
                settings,
                current_site_id,
                backlinks_page_id,
                module_query_cache.category_view_permissions(),
                &mut wikidot_compat_html,
            )
            .await
            .or_raise(make_error)?;
            Self::expand_link_listing_modules(
                ctx,
                wikitext,
                settings,
                current_site_id,
                &member_gated_module_access,
                &mut wikidot_compat_html,
            )
            .await
            .or_raise(make_error)?
        };
        {
            let mut runtime_module_expansion_state = RuntimeModuleExpansionState {
                module_query_cache: &mut module_query_cache,
                compat_text: &mut wikidot_compat_text,
                compat_html: &mut wikidot_compat_html,
            };
            wikitext = Self::expand_categories_and_page_tree_modules(
                ctx,
                wikitext,
                settings,
                (current_site_id, current_page_id),
                viewer_user_id,
                page_preview,
                &mut runtime_module_expansion_state,
            )
            .await
            .or_raise(make_error)?;
            wikitext = Self::expand_page_graph_modules(
                ctx,
                wikitext,
                settings,
                current_site_id,
                current_page_id,
                page_preview,
                runtime_module_expansion_state.compat_html,
            )
            .await
            .or_raise(make_error)?;
            wikitext = Self::expand_interwiki_modules(
                ctx,
                wikitext,
                settings,
                current_site_id,
                current_page_id,
                page_preview,
                runtime_module_expansion_state.compat_html,
            )
            .await
            .or_raise(make_error)?;
        }
        wikitext = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::ChildPages);
            Self::expand_child_pages_modules(
                ctx,
                wikitext,
                settings,
                current_site_id,
                current_page_id,
                &mut wikidot_compat_html,
                &mut wikidot_compat_text,
            )
            .await
            .or_raise(make_error)?
        };
        let NextPreviousPageExpansion {
            wikitext: expanded_wikitext,
            included_pages: next_previous_included_pages,
        } = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::NextPreviousPage);
            Self::expand_next_previous_page_modules(ExpandNextPreviousPageModulesArgs {
                ctx,
                wikitext,
                page_info,
                settings,
                current_site_id,
                current_page_id: next_previous_page_id,
                include_budget: &mut include_budget,
                render_cost_budget: &render_cost_budget,
                url,
                compat_html: &mut wikidot_compat_html,
                compat_text: &mut wikidot_compat_text,
            })
            .await
            .or_raise(make_error)?
        };
        wikitext = expanded_wikitext;
        included_pages.extend(next_previous_included_pages);
        wikitext = expand_page_index_modules(ExpandPageIndexModulesArgs {
            ctx,
            wikitext,
            page_info,
            settings,
            current_site_id,
            url,
            trace,
            compat_html: &mut wikidot_compat_html,
        })
        .await
        .or_raise(make_error)?;
        {
            let _stage = StageGuard::new(trace, CorpusRenderStage::RegistryModules);
            wikitext = Box::pin(Self::expand_new_page_modules_with_registry(
                ctx,
                wikitext,
                settings,
                page_info.language.as_ref(),
                current_site_id,
                &mut wikidot_compat_html,
                &mut wikidot_compat_text,
            ))
            .await
            .or_raise(make_error)?;
            wikitext = Self::expand_registry_modules_with_registry(
                wikitext,
                settings,
                &mut wikidot_compat_html,
            );
            let has_rate_module = RATE_MODULE_REGEX.is_match(&wikitext);
            let (rating_type, nice_score_easter_egg) =
                match (has_rate_module, current_site_id, current_category_id) {
                    (true, Some(site_id), Some(category_id)) => {
                        let rating_settings = SettingsService::get_page_rating_settings(
                            ctx,
                            site_id,
                            category_id,
                        )
                        .await
                        .or_raise(make_error)?;
                        (
                            rating_settings.rating_type,
                            rating_settings.nice_score_easter_egg,
                        )
                    }
                    _ => (PageRatingType::PlusMinus, false),
                };
            let (rate_score, rating_votes) =
                match (has_rate_module, current_page_id, page_preview) {
                    (true, Some(page_id), false) => {
                        let inputs =
                            ctx.render_ahead_cache().and_then(|batch| batch.inputs());
                        let score =
                            match inputs.and_then(|input| input.scores.get(&page_id)) {
                                Some(score) => *score,
                                None => ScoreService::score(ctx, page_id)
                                    .await
                                    .or_raise(make_error)?,
                            };
                        let votes = match inputs
                            .and_then(|input| input.votes.get(&page_id))
                        {
                            Some(votes) => *votes,
                            None => PageQueryService::effective_vote_count(ctx, page_id)
                                .await
                                .or_raise(make_error)?,
                        };
                        (score, Some(votes))
                    }
                    _ => (page_info.score, None),
                };
            wikitext = Self::expand_rate_modules_with_registry(
                wikitext,
                page_info,
                settings,
                RateModuleContext {
                    rating_type,
                    score: rate_score,
                    rating_votes,
                    nice_score_easter_egg,
                },
                &mut wikidot_compat_html,
                &mut wikidot_compat_text,
            );
        }
        wikitext = super::super::svg_block::expand_svg_blocks(
            wikitext,
            &mut wikidot_compat_html,
        );
        wikitext = super::super::timer_module::expand_timer_modules(
            wikitext,
            &mut wikidot_compat_html,
        );
        wikitext = super::super::reading_time::expand_reading_time_modules(
            wikitext,
            &mut wikidot_compat_html,
        );
        wikitext = Self::finalize_runtime_module_residuals(
            wikitext,
            settings,
            page_preview,
            &mut wikidot_compat_text,
            &mut wikidot_compat_html,
        );
        expand_figure_blocks(&mut wikitext, &mut wikidot_compat_html);
        expand_collapse_all_buttons(&mut wikitext, &mut wikidot_compat_html);

        if let Some((trace, CorpusRenderScope::Body)) = trace {
            trace.set_dimension(CorpusRenderDimension::ExpandedBytes, wikitext.len());
            trace.set_dimension(
                CorpusRenderDimension::IncludedPages,
                included_pages.len(),
            );
        }

        Ok(ExpandedRenderWikitext {
            theme_previewer_blank,
            theme_previewer_url,
            wikitext,
            included_pages,
            expanded_include_count: initial_include_expansions
                .saturating_sub(include_budget.remaining),
            nested_list_pages_suppressed,
            url_offset_list_pages_content_bytes: url_offset_content_bytes,
            wikidot_compat_html,
            wikidot_compat_text,
            runtime_css_insertions,
        })
    }

    pub(in crate::services::render) fn prepare_outer_render_wikitext(
        expanded: ExpandedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> OuterPreparedRenderWikitext {
        Self::prepare_outer_render_wikitext_with_link_titles(
            expanded, page_info, settings, None,
        )
    }

    pub(in crate::services::render) fn prepare_outer_render_wikitext_with_link_titles(
        expanded: ExpandedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        link_titles: Option<&WikidotCompatLinkTitleMap>,
    ) -> OuterPreparedRenderWikitext {
        Self::prepare_outer_render_wikitext_observed_impl(
            expanded,
            page_info,
            settings,
            link_titles,
            &mut |_| {},
        )
    }

    pub(in crate::services::render) fn prepare_outer_render_wikitext_observed(
        expanded: ExpandedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        observer: &mut impl FnMut(CorpusReplayPreparationStage),
    ) -> OuterPreparedRenderWikitext {
        Self::prepare_outer_render_wikitext_observed_impl(
            expanded, page_info, settings, None, observer,
        )
    }

    pub(in crate::services::render) fn prepare_outer_render_wikitext_observed_impl(
        mut expanded: ExpandedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        link_titles: Option<&WikidotCompatLinkTitleMap>,
        observer: &mut impl FnMut(CorpusReplayPreparationStage),
    ) -> OuterPreparedRenderWikitext {
        let mut timings = CorpusReplayStageTimings::default();
        let mut wikidot_compat_text = expanded.wikidot_compat_text;

        observer(CorpusReplayPreparationStage::Normalization);
        let started = Instant::now();
        if settings.enable_page_syntax {
            Self::prepare_wikidot_conditionals_for_include_expansion(
                &mut expanded.wikitext,
                page_info,
                &mut wikidot_compat_text,
            );
            Self::normalize_wikidot_alignment_markers(
                &mut expanded.wikitext,
                &mut wikidot_compat_text,
            );
            // Live evaluates an iftags gate that opens a div head; do so
            // before the head-truncation pass so ftml sees a clean div
            // instead of gate brackets parsed as a junk link.
            resolve_gate_bearing_div_heads(
                &mut expanded.wikitext,
                &wikidot_compat_text,
                &page_info.tags,
            );
        }
        timings.normalization_us = elapsed_micros(started);

        observer(CorpusReplayPreparationStage::OuterProtection);
        let started = Instant::now();
        let wikidot_inline_html = match link_titles {
            Some(link_titles) => {
                Self::protect_wikidot_inline_html_spans_with_link_titles(
                    &mut expanded.wikitext,
                    settings,
                    Some(link_titles),
                )
            }
            None => {
                Self::protect_wikidot_inline_html_spans(&mut expanded.wikitext, settings)
            }
        };
        let wikidot_color_spans =
            Self::protect_wikidot_color_spans(&mut expanded.wikitext, settings);
        expanded.wikitext = Self::protect_unrendered_wikidot_color_markers(
            expanded.wikitext,
            settings,
            &mut wikidot_compat_text,
        );
        let wikidot_css_modules = extract_css_modules_with_runtime_insertions(
            &mut expanded.wikitext,
            page_info,
            settings,
            &mut expanded.wikidot_compat_html,
            std::mem::take(&mut expanded.runtime_css_insertions),
        );
        resolve_footnote_references(
            &mut expanded.wikitext,
            settings.layout,
            &mut expanded.wikidot_compat_html,
        );
        normalize_empty_date_blocks(&mut expanded.wikitext, settings.layout);
        expand_plaintext_date_blocks(&mut expanded.wikitext);
        timings.outer_protection_us = elapsed_micros(started);

        observer(CorpusReplayPreparationStage::FallbackCheck);
        let started = Instant::now();
        let compatibility_fallback = Self::should_use_wikidot_compatibility_fallback(
            &expanded.wikitext,
            page_info,
        );
        timings.fallback_check_us = elapsed_micros(started);
        if compatibility_fallback && settings.enable_page_syntax {
            Self::protect_wikidot_unbound_include_variables(
                &mut expanded.wikitext,
                &mut wikidot_compat_text,
            );
        }

        truncate_wikidot_heads_at_exhibited_gates(
            &mut expanded.wikitext,
            &mut wikidot_compat_text,
        );

        crate::services::render::iftags::drop_cross_closed_mox_collapsible(
            &mut expanded.wikitext,
        );

        OuterPreparedRenderWikitext {
            wikitext: expanded.wikitext,
            included_pages: expanded.included_pages,
            url_offset_list_pages_content_bytes: expanded
                .url_offset_list_pages_content_bytes,
            protection: RenderProtectionBundle::new(
                wikidot_css_modules,
                wikidot_inline_html,
                wikidot_color_spans,
                expanded.wikidot_compat_html,
                wikidot_compat_text,
                Vec::new(),
            ),
            compatibility_fallback,
            timings,
        }
    }

    pub(in crate::services::render) fn prepare_inner_render_wikitext(
        outer: OuterPreparedRenderWikitext,
        settings: &WikitextSettings,
    ) -> InnerPreparedRenderWikitext {
        Self::prepare_inner_render_wikitext_observed(outer, settings, &mut |_| {})
    }

    pub(in crate::services::render) fn prepare_inner_render_wikitext_observed(
        mut outer: OuterPreparedRenderWikitext,
        settings: &WikitextSettings,
        observer: &mut impl FnMut(CorpusReplayPreparationStage),
    ) -> InnerPreparedRenderWikitext {
        debug_assert!(!outer.compatibility_fallback);

        observer(CorpusReplayPreparationStage::InnerProtection);
        let started = Instant::now();
        let image_captions = if settings.layout == Layout::Wikijump {
            extract_image_caption_attributes(&mut outer.wikitext)
        } else {
            Vec::new()
        };
        let wikidot_embed_iframes =
            Self::protect_wikidot_embed_iframes(&mut outer.wikitext);
        outer.timings.inner_protection_us = elapsed_micros(started);

        observer(CorpusReplayPreparationStage::Preprocess);
        let started = Instant::now();
        ftml::preprocess_for_layout(&mut outer.wikitext, settings.layout);
        outer.timings.preprocess_us = elapsed_micros(started);

        InnerPreparedRenderWikitext {
            wikitext: outer.wikitext,
            included_pages: outer.included_pages,
            protection: outer.protection,
            wikidot_embed_iframes,
            image_captions,
            timings: outer.timings,
        }
    }
}
