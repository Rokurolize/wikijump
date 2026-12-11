/*
 * services/render/service.rs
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

mod constants;
mod expand;
mod formatting;
mod includes;
mod local_assets;
mod local_code_urls;
mod native_list;
mod pipeline;
mod post_render_compat;
mod protection;
mod wikidot_alignment;
mod wikidot_direct_iframe;
mod wikidot_preprocess;

pub(super) use native_list::{
    collect_wikidot_compat_empty_label_link_slugs, native_list_page_link_slug,
    native_numbered_list_content, render_list_pages_numbered_rows_with_titles,
    render_list_pages_table_rows, render_native_list_inline_html_with_titles,
    render_native_list_inline_wikidot_spans, render_native_list_inline_wikidot_strong,
    render_native_list_inline_wikidot_underlines, wikidot_inline_span_marker_open,
};
#[cfg(test)]
use native_list::{
    find_balanced_ul_end, native_list_page_link_default_label,
    render_list_pages_table_inline_html, render_native_list_page_link,
};

use super::collapse_all::expand_collapse_all_buttons;
use super::compat::CompatHtmlFragments;
use super::compat::color_and_inline_protection::{
    ProtectedWikidotColorSpans, ProtectedWikidotInlineHtml, decode_numeric_html_entity,
    protect_wikidot_color_spans, protect_wikidot_inline_html_spans,
    restore_protected_wikidot_color_spans, restore_protected_wikidot_inline_html,
    sanitize_wikidot_compat_inline_tag,
};
#[cfg(test)]
use super::compat::color_and_inline_protection::{
    ProtectedWikidotCompatHtml, parse_wikidot_compat_color_descriptor,
    render_wikidot_protected_inline_body_html,
    substitute_wikidot_protected_inline_dashes,
    substitute_wikidot_protected_inline_dashes_with_scan_count,
    wikidot_compat_html_marker,
};
use super::compat::hosted_code::{
    persist_hosted_code_blocks, select_code_link_allowlist,
};
use super::compat::link_targets::{
    restore_compat_text_in_link_targets,
    restore_html_fragments_as_text_in_table_of_contents,
};
#[cfg(test)]
use super::compat::preparation::extract_css_modules;
use super::compat::preparation::{
    RuntimeCssInsertion, extract_css_modules_with_runtime_insertions,
    neutralize_authored_markers, protect_authored_runtime_marker_literals,
    protect_css_modules_before_first_list_pages,
};
use super::compat::text_fragments::CompatTextFragments;
use super::compat::wikidot_iframe::{
    expand_wikidot_iframe_syntax, has_wikidot_iframe_syntax,
};
use super::compat::wikidot_link_protection::{
    WikidotWikipediaLink, build_wikidot_wikipedia_link,
};
use super::compat::wikitext_syntax_compat::normalize_wikitext_syntax_compat;
use super::compat::{
    CompatCodeBlock, WikidotHtmlBlockEmission, mark_comment_wrapped_code_blocks,
    scan_compat_code_blocks,
};
use super::component_system::{
    collect_external_component_targets, expand_wikitext_components,
    wikitext_has_components,
};
use super::cross_site_files::{
    CrossSiteFileGate, CrossSiteImportedFiles,
    collect_cross_site_wdfiles_attachment_keys, cross_site_local_file_is_held,
    install_cross_site_file_gate,
};
use super::date_defaults::{expand_plaintext_date_blocks, normalize_empty_date_blocks};
use super::diagnostics::{
    CorpusRenderDimension, CorpusRenderScope, CorpusRenderStage, CorpusRenderTrace,
    StageGuard,
};
use super::embedded_html_iframe::rewrite_html_blocks_to_srcdoc_iframes;
use super::figure_elements::{
    expand_figure_blocks, extract_image_caption_attributes,
    upgrade_wikijump_images_to_figure,
};
use super::footnote_refs::resolve_footnote_references;
use super::forum_modules::resolve_typed_root_recent_threads_runtime_modules;
use super::ftml_render::{
    FtmlRenderOutput, InnerPreparedRenderWikitext, ParsedFtmlRender,
    WikidotCompatLinkTitleMap, collect_fallback_page_references,
    native_list_page_link_ref,
};
use super::ftml_user_info::UserInfoSnapshot;
use super::generator::COMPILED_GENERATOR;
use super::ifcontext::{
    RenderContextKind, resolve_ifcontext_blocks, wikitext_has_executable_ifcontext,
};
use super::iflocked::{resolve_iflocked_blocks, wikitext_has_executable_iflocked};
use super::iftags::{
    drop_cross_closed_mox_collapsible, enclosed_iftags_ranges,
    exhibit_cross_closed_code_div_openers, mark_wikidot_generated_iftags_specs,
    remove_enclosed_iftags_markers, resolve_gate_bearing_div_heads,
    resolve_outermost_wikidot_iftags,
    resolve_outermost_wikidot_iftags_before_include_expansion,
    resolve_outermost_wikidot_iftags_before_include_expansion_for_page_preview,
    truncate_wikidot_heads_at_exhibited_gates,
};
use super::include_attachment_owners::{
    AttachmentOwner, AttachmentProvenanceRegistry, AttachmentVariableOwners,
    find_wikidot_image_block_directive_end, owned_url, parse_wikidot_include_argument,
    preserve_argument_quotes, protect_forwarded_attachment_variables,
    qualify_included_relative_image_attachments,
    qualify_relative_image_variable_attachments, relative, semantic_attachment_value,
    split_wikidot_image_block_argument_segments, wikidot_include_segment_is_space,
};
use super::include_comment_branches::{
    remove_nested_include_boundaries, remove_unresolved_include_comment_branches,
};
use super::include_mode::{IncludeMode, protect_messy_includes, restore_messy_includes};
use super::include_resolution::{
    PreparedIncluder, align_include_directive_ranges, collect_include_display_pages,
    collect_missing_include_replacements, expand_malformed_include_targets,
    extract_include_section_selectors, wikidot_no_such_include_replacement,
};
use super::include_variable_iftags::resolve_unbound_include_variable_iftags;
#[cfg(test)]
use super::include_variables::{
    apply_include_variables, apply_include_variables_before_resolving_iftags,
};
use super::include_variables::{
    is_include_variable_name, prepare_include_source_variables_and_comment_branches,
    protect_include_variables, unprotect_include_variables,
};
use super::legacy_actions::LegacyActionRegistry;
#[cfg(test)]
use super::list_pages::ResolvedListPagesAuthors;
use super::list_pages::{
    ListPagesExpansion, ListPagesExpansionArgs, ListPagesExpansionOptions,
    build_wikidot_list_pages_module_request, protect_ajax_module_literal_markers,
    protect_generated_parser_function_comment_gates,
    replace_recursive_list_pages_with_error,
    resolve_wikidot_parser_functions_outside_list_pages,
};
use super::literal_regions::LiteralRegionIndex;
use super::metacomponent::{
    RootMetacomponentContext, select_included_metacomponent_documentation,
    select_root_metacomponent_documentation,
};
use super::module_arguments::wikidot_module_argument;
use super::next_previous_page::{
    ExpandNextPreviousPageModulesArgs, NextPreviousPageExpansion,
};
use super::page_context::{
    PageContextSnapshot, resolve_page_variables_and_contexts,
    wikitext_has_page_contexts_or_variables,
};
use super::pages::{ExpandPageIndexModulesArgs, expand_page_index_modules};
use super::percent_encoding::percent_encode_path_segment;
use super::render_budget::{
    DEFAULT_EXPANDED_OUTPUT_BYTE_BUDGET, RenderCostBudget, SharedRenderCostBudget,
};
use super::render_options::{
    RenderContext, RenderExpansionOptions, RenderInnerOptions, RenderLifecycle,
    RenderPageOptions,
};
use super::render_substitutions::apply_render_time_substitutions;
use super::runtime::{
    AuthorizedIncludeSource, CachedIncludeExpansion, InFlightIncludeSource,
    IncludeSourceCache, RenderRuntime, SharedExpandedIncludeCache,
};
use super::runtime_modules::{
    RateModuleContext, RuntimeModuleExpansionState,
    SecondaryRuntimeModuleExpansionOptions,
};
use super::site_utility_modules::{
    resolve_typed_root_site_grid_runtime_modules,
    resolve_unconsumed_wikidot_runtime_modules,
};
use super::structs::{RenderOutput, RenderPageOutput};
use super::stylesheet_links::{PageStylesheetLink, extract_stylesheet_links};
use super::unified_conditionals::{
    UnifiedConditionalContext, inspect_unified_if_dependencies,
    resolve_unified_conditionals,
};
use super::url_arguments::UrlArguments;
use super::url_data::expand_url_data_tokens;
use super::wikidot_hosts::{
    direct_wdfiles_local_file_url, is_wikidot_www_host, local_file_host_site_slug,
    preferred_domain_host, preferred_domain_wikidot_slug,
};
use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, ExnError, OptionExt, Result, ResultExt};
use crate::hash::{TextHash, k12_hash};
use crate::models::site::Model as SiteModel;
use crate::services::ServiceContext;
use crate::services::settings::{
    NavigationPage, NavigationPageWikitext, PageRatingType, SettingsService,
};
use crate::services::text_block::{MIME_HTML, TextBlock, TextBlockService};
use crate::services::{
    DomainService, FileService, LinkService, PageQueryService, ScoreService, SiteService,
    TextService,
};
use crate::types::Reference;
use crate::types::{PageId, TextBlockType};
use crate::utils::now;
use crate::utils::{locale_for_ftml, parse_locales};
use ftml::data::PageRef;
use ftml::includes::{FetchedPage, IncludeArguments, IncludeRef};
use ftml::prelude::{
    Includer, Layout, PageInfo, ParseError, ScoreValue, WikitextMode, WikitextSettings,
};
use ftml::render::html::HtmlOutput;
use ftml::tree::{AttributeMap, CodeBlock, VariableMap};
use ftml::{self};
use regex::Regex;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::sync::LazyLock;
use std::time::Instant;
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use tokio::task;
use tokio::time::timeout;

#[derive(Debug)]
pub struct RenderService;

#[cfg(test)]
pub(super) use self::constants::WIKIDOT_COLOR_SPAN_SENTINEL_PREFIX;
pub(super) use self::constants::{
    COUNTPAGES_MODULE_REGEX, DEFAULT_LISTPAGES_PER_PAGE, GENERATED_LISTPAGES_HTML_REGEX,
    INCLUDE_VARIABLE_CLOSE_SENTINEL, INCLUDE_VARIABLE_OPEN_SENTINEL,
    INCLUDE_VARIABLE_REGEX, MAX_FTML_COMPAT_DENSE_PARSE_SCORE,
    MAX_FTML_COMPAT_PARSE_BYTES, MAX_INCLUDE_EXPANSION_DEPTH,
    MAX_LISTPAGES_CONTENT_MODULES_PER_RENDER, MAX_LISTPAGES_CONTENT_ROWS_PER_RENDER,
    MAX_LISTPAGES_RENDER_LIMIT, MAX_LISTPAGES_RENDER_SCAN_ROWS,
    MAX_WIKIDOT_AJAX_MODULE_BODY_BYTES, MAX_WIKIDOT_AJAX_MODULE_PARAMETER_BYTES,
    MAX_WIKIDOT_AJAX_MODULE_PARAMETERS, MAX_WIKIDOT_COMPAT_FALLBACK_TITLE_LINKS,
    MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS, MIN_FTML_COMPAT_TABBED_MARKERS,
    MIN_FTML_COMPAT_TABBED_RENDER_BYTES, MIN_LARGE_FTML_COMPAT_PARSE_BYTES,
    MIN_URL_OFFSET_LISTPAGES_CONTENT_BYTES, MIN_URL_OFFSET_LISTPAGES_RENDER_TIMEOUT_SECS,
    PAGECALENDAR_MODULE_REGEX, RATE_MODULE_REGEX, RATEDPAGES_MODULE_REGEX,
    REGISTRY_MODULE_REGEX, TAGCLOUD_MODULE_REGEX, WIKIDOT_BOLD_COLOR_SPAN_REGEX,
    WIKIDOT_BOLD_OUTER_COLOR_SPAN_REGEX, WIKIDOT_BOLD_UNDERLINE_SPAN_REGEX,
    WIKIDOT_COLOR_SPAN_REGEX, WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX,
    WIKIDOT_COMPAT_LINK_SENTINEL_PREFIX, WIKIDOT_CURRENT_PAGE_LINK_REGEX,
    WIKIDOT_EMAIL_CLASS_SPAN_REGEX, WIKIDOT_EMAIL_SPAN_REGEX,
    WIKIDOT_EMBED_PARAGRAPH_REGEX, WIKIDOT_ESCAPED_NBSP_REGEX,
    WIKIDOT_EXTERNAL_LINK_REGEX, WIKIDOT_IMAGE_BLOCK_INCLUDE_START_REGEX,
    WIKIDOT_INCLUDE_OPEN_REGEX, WIKIDOT_INLINE_HTML_SENTINEL_PREFIX,
    WIKIDOT_LABELED_EMAIL_LINK_REGEX, WIKIDOT_LABELED_LINK_REGEX,
    WIKIDOT_LITERAL_INCLUDE_SENTINEL, WIKIDOT_LOCAL_FILE_CSS_URL_REGEX,
    WIKIDOT_LOCAL_FILE_URL_REGEX, WIKIDOT_LOCAL_LINK_REGEX,
    WIKIDOT_MULTILINE_LABELED_LINK_REGEX, WIKIDOT_OBFUSCATED_EMAIL_BODY_REGEX,
    WIKIDOT_QUADRUPLE_LINK_REGEX, WIKIDOT_RATE_ANCHOR_REGEX,
    WIKIDOT_RATE_ANCHOR_SENTINEL_PREFIX, WIKIDOT_RECOVERABLE_REVERSED_EMAIL_BODY_REGEX,
    WIKIDOT_RELATIVE_IMAGE_SRC_REGEX, WIKIDOT_RELATIVE_RESIZED_IMAGE_LINK_REGEX,
    WIKIDOT_RESIDUAL_DIV_PARAGRAPH_REGEX, WIKIDOT_STAR_LOCAL_LINK_REGEX,
    WIKIDOT_STYLE_ATTR_ENTITY_URL_REGEX, WIKIDOT_STYLE_ATTR_URL_REGEX,
    WIKIDOT_TABVIEW_INIT_SCRIPT, WIKIDOT_TABVIEW_SCRIPT,
    WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL, WIKIDOT_UNLABELED_LINK_REGEX,
    WIKIDOT_USER_INLINE_REGEX, WIKIDOT_WIKIPEDIA_LINK_REGEX,
    WIKIDOT_WIKIPEDIA_LINK_SENTINEL_NONCE_LEN, WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX,
};
pub(crate) use self::expand::{
    CorpusReplayExpandedWikitext, CorpusReplayPreparationStage, CorpusReplayStageTimings,
    CorpusReplaySyntaxFeatures,
};
use self::expand::{ExpandedRenderWikitext, OuterPreparedRenderWikitext};
pub(crate) use self::formatting::localized_runtime_module_label;
pub(super) use self::formatting::{
    corpus_replay_syntax_features, decode_wikidot_email_html_entities, elapsed_micros,
    escape_list_pages_html_attr, escape_list_pages_html_text, format_list_pages_rating,
    format_wikidot_list_pages_date, push_escaped_html, render_clone_module,
};
#[cfg(test)]
pub(super) use self::formatting::{
    localized_runtime_module_label_from_localizations, members_compat_html_fixture,
};
#[cfg(test)]
pub(super) use self::includes::IncludeExpansionContext;
pub(super) use self::includes::{
    CollectingIncluder, IncludeExpansion, IncludeExpansionBudget,
    IncludeExpansionOptions, include_enclosure_flags, include_error,
    restore_unexpanded_include_openings,
};
pub(in crate::services::render) use self::includes::{
    corpus_include_expansion_limit, has_include_opening_candidate,
    public_include_expansion_limit,
};
pub(super) use self::local_assets::{
    site_is_wikidot_local_asset_mirror, site_matches_wikidot_slug,
};
pub(super) use self::pipeline::RenderInnerOutput;
pub(super) use self::protection::{
    ProtectedWikidotCompatLink, RenderProtectionBundle, RenderProtectionParts,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CountPagesRequiredTagBatchResult {
    Exact(usize),
    PreserveLiteral,
}

#[derive(Debug)]
pub(super) struct WikidotImageBlockArgument {
    pub(super) value: String,
    pub(super) attachment_owner: Option<AttachmentOwner>,
}

impl RenderService {
    /// Take a render slot before starting a blocking render.
    ///
    /// The permit is moved into the blocking closure, so a render abandoned
    /// after its timeout keeps holding the slot until the thread really
    /// finishes: the cap counts abandoned renders too, and the memory peak is
    /// bounded by the number of slots rather than by the number of requests.
    /// Waiting for a slot happens before the render-timeout clock starts; a
    /// wait that runs out is a retryable capacity error, not the
    /// Wikidot-compatible render-timeout fallback.
    pub(super) async fn acquire_render_permit(
        ctx: &ServiceContext<'_>,
    ) -> Result<OwnedSemaphorePermit> {
        let state = ctx.state();
        let wait = ctx.config().render_queue_timeout;
        timeout(wait, state.render_permits.clone().acquire_owned())
            .await
            .or_raise(|| {
                Error::new(
                    "timed out waiting for a free wikitext render slot",
                    ErrorType::RenderBusy,
                )
            })?
            .or_raise(|| {
                Error::new("wikitext render slot semaphore closed", ErrorType::Render)
            })
    }

    pub(super) fn owned_page_info(page_info: &PageInfo<'_>) -> PageInfo<'static> {
        PageInfo {
            page: Cow::Owned(page_info.page.to_string()),
            category: page_info
                .category
                .as_ref()
                .map(|category| Cow::Owned(category.to_string())),
            site: Cow::Owned(page_info.site.to_string()),
            title: Cow::Owned(page_info.title.to_string()),
            alt_title: page_info
                .alt_title
                .as_ref()
                .map(|title| Cow::Owned(title.to_string())),
            score: page_info.score,
            tags: page_info
                .tags
                .iter()
                .map(|tag| Cow::Owned(tag.to_string()))
                .collect(),
            language: Cow::Owned(page_info.language.to_string()),
        }
    }

    pub async fn render(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> Result<RenderOutput> {
        Self::render_with_observed_users(ctx, wikitext, page_info, settings, None).await
    }

    pub(crate) async fn render_with_observed_users(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        observed_user_info: Option<Vec<ftml::data::UserInfo<'static>>>,
    ) -> Result<RenderOutput> {
        let wikitext_len = wikitext.len();
        let render_cost_budget = RenderCostBudget::new_default();
        let make_error = || {
            Error::new(
                format!(
                    "failed to run parse and render (wikitext {} bytes, info {:?}, settings {:?})",
                    wikitext_len, page_info, settings,
                ),
                ErrorType::Render,
            )
        };

        let RenderInnerOutput {
            html_output,
            errors,
            compiled_hash,
            ..
        } = Box::pin(Self::render_inner(
            ctx,
            wikitext,
            page_info,
            settings,
            RenderInnerOptions {
                observed_user_info,
                render_context: RenderContext::none(),
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                include_mode: IncludeMode::All,
                trusted_corpus_render: false,
                render_cost_budget,
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                persist_compiled_text: true,
                url: UrlArguments::default(),
            },
        ))
        .await
        .or_raise(make_error)?;

        Ok(RenderOutput {
            html_output,
            errors,
            compiled_hash,
            compiled_at: now(),
            compiled_generator: COMPILED_GENERATOR.clone(),
        })
    }

    /// Renders wikitext using Wikijump's [`super::parser_settings::ParserBridgeSettings`],
    /// honoring the configured tri-state [`IncludeMode`] (#3221).
    pub async fn render_with_bridge_settings(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        bridge: &super::parser_settings::ParserBridgeSettings,
    ) -> Result<RenderOutput> {
        let wikitext_len = wikitext.len();
        let render_cost_budget = RenderCostBudget::new_default();
        let make_error = || {
            Error::new(
                format!(
                    "failed to render with bridge settings (wikitext {} bytes, info {:?})",
                    wikitext_len, page_info,
                ),
                ErrorType::Render,
            )
        };

        let RenderInnerOutput {
            html_output,
            errors,
            compiled_hash,
            ..
        } = Box::pin(Self::render_inner(
            ctx,
            wikitext,
            page_info,
            &bridge.wikitext,
            RenderInnerOptions {
                observed_user_info: None,
                render_context: RenderContext::none(),
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                include_mode: bridge.effective_include_mode(),
                trusted_corpus_render: false,
                render_cost_budget,
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                persist_compiled_text: false,
                url: UrlArguments::default(),
            },
        ))
        .await
        .or_raise(make_error)?;

        Ok(RenderOutput {
            html_output,
            errors,
            compiled_hash,
            compiled_at: now(),
            compiled_generator: COMPILED_GENERATOR.clone(),
        })
    }

    pub(crate) async fn render_missing_blueprint(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        viewer_user_id: Option<i64>,
        site_id: i64,
        category_id: Option<i64>,
    ) -> Result<RenderOutput> {
        let wikitext_len = wikitext.len();
        let render_cost_budget = RenderCostBudget::new_default();
        let make_error = || {
            Error::new(
                format!(
                    "failed to render missing-page blueprint (wikitext {} bytes, info {:?}, settings {:?})",
                    wikitext_len, page_info, settings,
                ),
                ErrorType::Render,
            )
        };
        let RenderInnerOutput {
            html_output,
            errors,
            compiled_hash,
            ..
        } = Box::pin(Self::render_inner(
            ctx,
            wikitext,
            page_info,
            settings,
            RenderInnerOptions {
                observed_user_info: None,
                render_context: RenderContext::missing_page(site_id, category_id),
                viewer_user_id,
                viewer_identity_is_actual: true,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                include_mode: IncludeMode::All,
                trusted_corpus_render: false,
                render_cost_budget,
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                persist_compiled_text: false,
                url: UrlArguments::default(),
            },
        ))
        .await
        .or_raise(make_error)?;
        Ok(RenderOutput {
            html_output,
            errors,
            compiled_hash,
            compiled_at: now(),
            compiled_generator: COMPILED_GENERATOR.clone(),
        })
    }

    pub async fn render_wikidot_fragment_for_page(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        PageId {
            site_id,
            category_id,
            page_id,
        }: PageId,
    ) -> Result<RenderOutput> {
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let RenderInnerOutput {
            html_output,
            errors,
            compiled_hash,
            ..
        } = Box::pin(Self::render_inner(
            ctx,
            wikitext,
            page_info,
            &settings,
            RenderInnerOptions {
                observed_user_info: None,
                render_context: RenderContext::page_nav(
                    site_id,
                    category_id,
                    page_id,
                    None,
                ),
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                include_mode: IncludeMode::All,
                trusted_corpus_render: false,
                render_cost_budget: RenderCostBudget::new_default(),
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                persist_compiled_text: false,
                url: UrlArguments::default(),
            },
        ))
        .await?;

        Ok(RenderOutput {
            html_output,
            errors,
            compiled_hash,
            compiled_at: now(),
            compiled_generator: COMPILED_GENERATOR.clone(),
        })
    }

    pub async fn render_wikidot_list_pages_module(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        module_body: String,
        parameters: &BTreeMap<String, String>,
    ) -> Result<RenderOutput> {
        let make_error = || {
            Error::new(
                format!("failed to render Wikidot ListPages module in site ID {site_id}"),
                ErrorType::Render,
            )
        };
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let request = build_wikidot_list_pages_module_request(module_body, parameters)
            .ok_or_raise(make_error)?;
        let page = request.page;
        let wikitext = request.source;
        let page_info = PageInfo {
            page: Cow::Borrowed("_ajax-module-connector"),
            category: None,
            site: Cow::Owned(site.slug),
            title: Cow::Borrowed(""),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Owned(locale_for_ftml(&site.locale).to_owned()),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let RenderInnerOutput {
            html_output,
            errors,
            compiled_hash,
            ..
        } = Box::pin(Self::render_inner(
            ctx,
            wikitext,
            &page_info,
            &settings,
            RenderInnerOptions {
                observed_user_info: None,
                render_context: RenderContext::ajax_module(site_id),
                viewer_user_id: ctx.request().user_id,
                viewer_identity_is_actual: true,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                include_mode: IncludeMode::All,
                trusted_corpus_render: false,
                render_cost_budget: RenderCostBudget::new_default(),
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                persist_compiled_text: false,
                url: UrlArguments {
                    page,
                    ..UrlArguments::default()
                },
            },
        ))
        .await
        .or_raise(make_error)?;

        Ok(RenderOutput {
            html_output,
            errors,
            compiled_hash,
            compiled_at: now(),
            compiled_generator: COMPILED_GENERATOR.clone(),
        })
    }

    pub async fn render_page(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        PageId {
            site_id,
            category_id,
            page_id,
        }: PageId,
        url: UrlArguments<'_>,
    ) -> Result<RenderPageOutput> {
        Box::pin(Self::render_page_with_include_limit(
            ctx,
            wikitext,
            page_info,
            layout,
            PageId {
                site_id,
                category_id,
                page_id,
            },
            RenderPageOptions {
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                trusted_corpus_render: false,
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                persist_page_artifacts: true,
                url,
                parent_render_cost_budget: None,
                trace: None,
            },
        ))
        .await
    }

    pub(crate) async fn render_page_with_candidate_data_form_values(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        id: PageId,
        current_page_data_form_values: BTreeMap<String, String>,
        inflight_include_wikitext: Option<String>,
    ) -> Result<RenderPageOutput> {
        Box::pin(Self::render_page_with_include_limit(
            ctx,
            wikitext,
            page_info,
            layout,
            id,
            RenderPageOptions {
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                trusted_corpus_render: false,
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: Some(current_page_data_form_values),
                inflight_include_wikitext,
                persist_page_artifacts: true,
                url: UrlArguments::default(),
                parent_render_cost_budget: None,
                trace: None,
            },
        ))
        .await
    }

    pub async fn render_page_for_viewer(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        id: PageId,
        viewer_user_id: Option<i64>,
        url: UrlArguments<'_>,
    ) -> Result<RenderPageOutput> {
        Self::render_page_for_viewer_with_budget(
            ctx,
            wikitext,
            page_info,
            layout,
            id,
            viewer_user_id,
            url,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn render_page_body_for_viewer_with_budget(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        PageId {
            site_id,
            category_id,
            page_id,
        }: PageId,
        viewer_user_id: Option<i64>,
        url: UrlArguments<'_>,
        parent_render_cost_budget: Option<SharedRenderCostBudget>,
    ) -> Result<String> {
        let mut max_include_expansions = public_include_expansion_limit(ctx.config());
        let mut trusted_corpus_render = false;
        let corpus_limit = corpus_include_expansion_limit(ctx.config());
        if max_include_expansions < corpus_limit
            && SiteService::get_optional(ctx, Reference::Id(site_id))
                .await?
                .is_some_and(|site| site_is_wikidot_local_asset_mirror(&site))
        {
            max_include_expansions = corpus_limit;
            trusted_corpus_render = true;
        }
        let page_settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
        let wikitext_len = wikitext.len();
        let render_cost_budget = parent_render_cost_budget
            .map(|parent| RenderCostBudget::new_default_sharing_expanded_bytes(&parent))
            .unwrap_or_else(RenderCostBudget::new_default);
        let make_error = || {
            Error::new(
                format!(
                    "failed to run parse and render for page ID {} in site ID {} (wikitext {} bytes, info {:?}, layout {})",
                    page_id,
                    site_id,
                    wikitext_len,
                    page_info,
                    layout.description(),
                ),
                ErrorType::Render,
            )
        };

        let RenderInnerOutput { html_output, .. } = Self::render_inner(
            ctx,
            wikitext,
            page_info,
            &page_settings,
            RenderInnerOptions {
                observed_user_info: None,
                render_context: RenderContext::page_view(site_id, category_id, page_id),
                viewer_user_id,
                viewer_identity_is_actual: true,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                max_include_expansions,
                include_mode: IncludeMode::All,
                trusted_corpus_render,
                render_cost_budget,
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: None,
                persist_compiled_text: false,
                url,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(html_output.body)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn render_page_for_viewer_with_budget(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        id: PageId,
        viewer_user_id: Option<i64>,
        url: UrlArguments<'_>,
        parent_render_cost_budget: Option<SharedRenderCostBudget>,
    ) -> Result<RenderPageOutput> {
        Box::pin(Self::render_page_with_include_limit(
            ctx,
            wikitext,
            page_info,
            layout,
            id,
            RenderPageOptions {
                max_include_expansions: public_include_expansion_limit(ctx.config()),
                trusted_corpus_render: false,
                viewer_user_id,
                viewer_identity_is_actual: true,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                persist_page_artifacts: false,
                parent_render_cost_budget,
                url,
                trace: None,
            },
        ))
        .await
    }

    pub async fn render_corpus_page(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        id: PageId,
    ) -> Result<RenderPageOutput> {
        Box::pin(Self::render_page_with_include_limit(
            ctx,
            wikitext,
            page_info,
            layout,
            id,
            RenderPageOptions {
                max_include_expansions: corpus_include_expansion_limit(ctx.config()),
                trusted_corpus_render: true,
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                persist_page_artifacts: true,
                url: UrlArguments::default(),
                parent_render_cost_budget: None,
                trace: None,
            },
        ))
        .await
    }

    pub(crate) async fn render_corpus_page_traced(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        id: PageId,
        trace: &CorpusRenderTrace,
    ) -> Result<RenderPageOutput> {
        Box::pin(Self::render_page_with_include_limit(
            ctx,
            wikitext,
            page_info,
            layout,
            id,
            RenderPageOptions {
                max_include_expansions: corpus_include_expansion_limit(ctx.config()),
                trusted_corpus_render: true,
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                persist_page_artifacts: true,
                url: UrlArguments::default(),
                parent_render_cost_budget: None,
                trace: Some(trace),
            },
        ))
        .await
    }

    pub(super) async fn render_page_with_include_limit(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        layout: Layout,
        PageId {
            site_id,
            category_id,
            page_id,
        }: PageId,
        RenderPageOptions {
            max_include_expansions,
            trusted_corpus_render,
            viewer_user_id,
            viewer_identity_is_actual,
            current_page_data_form_values,
            inflight_include_wikitext,
            persist_page_artifacts,
            parent_render_cost_budget,
            url,
            trace,
        }: RenderPageOptions<'_>,
    ) -> Result<RenderPageOutput> {
        let corpus_limit = corpus_include_expansion_limit(ctx.config());
        let (max_include_expansions, trusted_corpus_render) = if max_include_expansions
            < corpus_limit
            && SiteService::get_optional(ctx, Reference::Id(site_id))
                .await?
                .is_some_and(|site| site_is_wikidot_local_asset_mirror(&site))
        {
            (corpus_limit, true)
        } else {
            (max_include_expansions, trusted_corpus_render)
        };
        let page_settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
        let nav_settings = WikitextSettings::from_mode(WikitextMode::PageNav, layout);

        let wikitext_len = wikitext.len();
        let render_cost_budget = parent_render_cost_budget
            .map(|parent| RenderCostBudget::new_default_sharing_expanded_bytes(&parent))
            .unwrap_or_else(RenderCostBudget::new_default);
        let make_error = || {
            Error::new(
                format!(
                    "failed to run parse and render for page ID {} in site ID {} (wikitext {} bytes, info {:?}, layout {})",
                    page_id,
                    site_id,
                    wikitext_len,
                    page_info,
                    layout.description(),
                ),
                ErrorType::Render,
            )
        };

        let RenderInnerOutput {
            mut html_output,
            errors,
            compiled_hash: compiled_body_html_hash,
            theme_previewer_blank,
            theme_previewer_url,
            stylesheet_links,
            ..
        } = Self::render_inner(
            ctx,
            wikitext,
            page_info,
            &page_settings,
            RenderInnerOptions {
                observed_user_info: None,
                render_context: if persist_page_artifacts {
                    RenderContext::page(site_id, category_id, page_id)
                } else {
                    RenderContext::page_view(site_id, category_id, page_id)
                },
                viewer_user_id,
                viewer_identity_is_actual,
                current_page_data_form_values: current_page_data_form_values.clone(),
                inflight_include_wikitext,
                max_include_expansions,
                include_mode: IncludeMode::All,
                trusted_corpus_render,
                render_cost_budget: render_cost_budget.clone(),
                expanded_include_cache: SharedExpandedIncludeCache::default(),
                trace: trace.map(|trace| (trace, CorpusRenderScope::Body)),
                persist_compiled_text: persist_page_artifacts,
                url,
            },
        )
        .await
        .or_raise(make_error)?;

        let NavigationPageWikitext {
            top_bar_page,
            side_bar_page,
            top_bar_page_wikitext,
            side_bar_page_wikitext,
        } = SettingsService::get_nav_page_wikitext(ctx, site_id, Some(category_id))
            .await
            .or_raise(make_error)?;

        let nav_settings = &nav_settings;
        let render_nav_page = |wikitext, page: &NavigationPage, scope| {
            let render_cost_budget = render_cost_budget.clone();
            let current_page_data_form_values = current_page_data_form_values.clone();
            let html_block_owner_slug = match page {
                NavigationPage::Enabled(page_slug) => Some(page_slug.clone()),
                NavigationPage::Disabled => None,
            };
            async move {
                match wikitext {
                    Some(wikitext) => {
                        let result = Self::render_inner(
                            ctx,
                            wikitext,
                            page_info,
                            nav_settings,
                            RenderInnerOptions {
                                observed_user_info: None,
                                render_context: RenderContext::page_nav(
                                    site_id,
                                    category_id,
                                    page_id,
                                    html_block_owner_slug,
                                ),
                                viewer_user_id,
                                viewer_identity_is_actual,
                                current_page_data_form_values,
                                inflight_include_wikitext: None,
                                max_include_expansions,
                                include_mode: IncludeMode::All,
                                trusted_corpus_render,
                                render_cost_budget: render_cost_budget.clone(),
                                expanded_include_cache:
                                    SharedExpandedIncludeCache::default(),
                                trace: trace.map(|trace| (trace, scope)),
                                persist_compiled_text: persist_page_artifacts,
                                url: UrlArguments::default(),
                            },
                        )
                        .await;

                        match result {
                            Ok(RenderInnerOutput {
                                html_output,
                                compiled_hash,
                                ..
                            }) => Ok(Some((compiled_hash, html_output.styles))),
                            Err(error) => Err(error),
                        }
                    }

                    None => Ok(None),
                }
            }
        };

        let (top_bar_render_result, side_bar_render_result) = join!(
            render_nav_page(
                top_bar_page_wikitext,
                &top_bar_page,
                CorpusRenderScope::TopNav
            ),
            render_nav_page(
                side_bar_page_wikitext,
                &side_bar_page,
                CorpusRenderScope::SideNav,
            ),
        );
        let (top_bar_render, side_bar_render) =
            raise_multiple!(top_bar_render_result, side_bar_render_result; make_error);
        let (compiled_top_bar_html_hash, top_bar_styles) = top_bar_render
            .map(|(hash, styles)| (Some(hash), styles))
            .unwrap_or_default();
        let (compiled_side_bar_html_hash, side_bar_styles) = side_bar_render
            .map(|(hash, styles)| (Some(hash), styles))
            .unwrap_or_default();

        let body_styles = std::mem::take(&mut html_output.styles);
        html_output.styles = top_bar_styles;
        html_output.styles.extend(side_bar_styles);
        html_output.styles.extend(body_styles);
        let styles_json = super::compiled_styles::encode_with_links(
            &html_output.styles,
            theme_previewer_blank,
            theme_previewer_url.as_deref(),
            &stylesheet_links,
        )
        .or_raise(make_error)?;
        let compiled_body_styles_hash = Self::persist_or_hash_compiled_text(
            ctx,
            None,
            &styles_json,
            persist_page_artifacts,
            make_error,
        )
        .await?;

        Ok(RenderPageOutput {
            html_output,
            errors,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at: now(),
            compiled_generator: COMPILED_GENERATOR.clone(),
            preview: None,
            override_title: None,
            override_description: None,
            override_header_main: None,
            override_header_sub: None,
            override_noindex: false,
            override_primary_image: None,
        })
    }
}

#[cfg(test)]
mod tests;
