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

mod local_code_urls;
mod native_list;
mod post_render_compat;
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
use super::site_utility_modules::resolve_typed_root_site_grid_runtime_modules;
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CorpusReplayExpandedWikitext {
    pub wikitext: String,
    pub page_info: PageInfo<'static>,
    pub settings: WikitextSettings,
    pub id: PageId,
    pub included_pages: Vec<PageRef>,
    pub cumulative_expanded_bytes_charged: usize,
    pub(super) wikidot_compat_html: CompatHtmlFragments,
    pub(super) wikidot_compat_text: CompatTextFragments,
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
    pub(super) wikidot_css_modules: Vec<String>,
    pub(super) wikidot_compat_html: CompatHtmlFragments,
    pub(super) wikidot_compat_text: CompatTextFragments,
    native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CountPagesRequiredTagBatchResult {
    Exact(usize),
    PreserveLiteral,
}

#[derive(Debug)]
struct WikidotImageBlockArgument {
    value: String,
    attachment_owner: Option<AttachmentOwner>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProtectedWikidotCompatLink {
    pub(super) anchor: String,
    pub(super) marker: String,
}

#[derive(Debug)]
struct ExpandedRenderWikitext {
    wikitext: String,
    theme_previewer_blank: bool,
    theme_previewer_url: Option<String>,
    included_pages: Vec<PageRef>,
    expanded_include_count: usize,
    nested_list_pages_suppressed: bool,
    url_offset_list_pages_content_bytes: usize,
    wikidot_compat_html: CompatHtmlFragments,
    wikidot_compat_text: CompatTextFragments,
    runtime_css_insertions: Vec<RuntimeCssInsertion>,
}

struct RenderInnerExpandedArgs<'a, 'b, 'c> {
    ctx: &'a ServiceContext<'b>,
    expanded: ExpandedRenderWikitext,
    page_info: &'a PageInfo<'c>,
    settings: &'a WikitextSettings,
    current_site_id: Option<i64>,
    current_page_id: Option<i64>,
    viewer_user_id: Option<i64>,
    text_block_page_id: Option<i64>,
    html_block_owner_slug: Option<String>,
    hosted_code_source: Option<Vec<CompatCodeBlock>>,
    allow_wikidot_styleframe: bool,
    page_preview: bool,
    current_site: Option<SiteModel>,
    trace: Option<(&'a CorpusRenderTrace, CorpusRenderScope)>,
    persist_compiled_text: bool,
    trusted_corpus_render: bool,
    observed_user_info: Option<Vec<ftml::data::UserInfo<'static>>>,
    defer_residual_marker_cleanup: bool,
}

#[derive(Debug)]
struct ArmedProtectionGuard;

impl Drop for ArmedProtectionGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        panic!("render protection bundle dropped before restoration");
    }
}

#[must_use = "restore the Wikidot protection bundle before dropping it"]
#[derive(Debug)]
pub(super) struct RenderProtectionBundle {
    pub(in crate::services::render) wikidot_css_modules: Vec<String>,
    wikidot_inline_html: Vec<ProtectedWikidotInlineHtml>,
    wikidot_color_spans: ProtectedWikidotColorSpans,
    wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
    armed: ArmedProtectionGuard,
}

#[derive(Debug)]
pub(super) struct DefusedRenderProtection;

#[derive(Debug)]
struct RenderProtectionParts {
    wikidot_css_modules: Vec<String>,
    wikidot_compat_html: CompatHtmlFragments,
    wikidot_compat_text: CompatTextFragments,
    native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
}

impl RenderProtectionBundle {
    fn new(
        wikidot_css_modules: Vec<String>,
        wikidot_inline_html: Vec<ProtectedWikidotInlineHtml>,
        wikidot_color_spans: ProtectedWikidotColorSpans,
        wikidot_compat_html: CompatHtmlFragments,
        wikidot_compat_text: CompatTextFragments,
        native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
    ) -> Self {
        Self {
            wikidot_css_modules,
            wikidot_inline_html,
            wikidot_color_spans,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            armed: ArmedProtectionGuard,
        }
    }

    fn restore<R>(mut self, restore: impl FnOnce(&mut Self) -> R) -> R {
        let result = restore(&mut self);
        self.defuse();
        result
    }

    fn defuse(self) -> DefusedRenderProtection {
        let Self { armed, .. } = self;
        std::mem::forget(armed);
        DefusedRenderProtection
    }

    fn into_parts(self) -> RenderProtectionParts {
        let Self {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            armed,
            ..
        } = self;
        std::mem::forget(armed);
        RenderProtectionParts {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
        }
    }

    fn take_native_list_wikipedia_links(&mut self) -> Vec<WikidotWikipediaLink> {
        std::mem::take(&mut self.native_list_wikipedia_links)
    }

    fn inline_html(&self) -> &[ProtectedWikidotInlineHtml] {
        &self.wikidot_inline_html
    }

    fn color_spans(&self) -> &ProtectedWikidotColorSpans {
        &self.wikidot_color_spans
    }

    fn compat_html(&self) -> &CompatHtmlFragments {
        &self.wikidot_compat_html
    }

    fn compat_text(&self) -> &CompatTextFragments {
        &self.wikidot_compat_text
    }

    fn compat_text_mut(&mut self) -> &mut CompatTextFragments {
        &mut self.wikidot_compat_text
    }
}

pub(in crate::services::render) fn public_include_expansion_limit(
    config: &Config,
) -> usize {
    config.public_max_include_expansions
}

pub(in crate::services::render) fn corpus_include_expansion_limit(
    config: &Config,
) -> usize {
    config.corpus_max_include_expansions
}

#[derive(Debug)]
struct OuterPreparedRenderWikitext {
    wikitext: String,
    included_pages: Vec<PageRef>,
    url_offset_list_pages_content_bytes: usize,
    protection: RenderProtectionBundle,
    compatibility_fallback: bool,
    timings: CorpusReplayStageTimings,
}

pub(super) const MAX_INCLUDE_EXPANSION_DEPTH: usize = 10;
pub(super) const DEFAULT_LISTPAGES_PER_PAGE: u64 = 20;
pub(super) const MAX_LISTPAGES_RENDER_LIMIT: u64 = 250;
pub(super) const MAX_LISTPAGES_CONTENT_ROWS_PER_RENDER: usize =
    MAX_LISTPAGES_RENDER_LIMIT as usize;
// Content-backed ListPages modules each trigger a page query, permission
// filtering, and revision loading for their selected rows. The total work is
// bounded by MAX_LISTPAGES_CONTENT_ROWS_PER_RENDER (250 rows across the whole
// render), the generated-output byte budget, and the overall module budget,
// so this count only mirrors that overall module budget: real Wikidot pages
// run more than three content modules in one render (theme:nebulae runs
// four variant modules), and preserving the excess as literal source text is
// never Wikidot behavior.
pub(super) const MAX_LISTPAGES_CONTENT_MODULES_PER_RENDER: usize = 512;
pub(super) const MAX_LISTPAGES_RENDER_SCAN_ROWS: u32 = 50_000;
pub(super) const MAX_WIKIDOT_AJAX_MODULE_BODY_BYTES: usize = 65_536;
pub(super) const MAX_WIKIDOT_AJAX_MODULE_PARAMETERS: usize = 64;
pub(super) const MAX_WIKIDOT_AJAX_MODULE_PARAMETER_BYTES: usize = 4_096;
pub(super) const MAX_FTML_COMPAT_PARSE_BYTES: usize =
    DEFAULT_EXPANDED_OUTPUT_BYTE_BUDGET + 1024 * 1024;
pub(super) const MIN_LARGE_FTML_COMPAT_PARSE_BYTES: usize = 768_000;
pub(super) const MAX_FTML_COMPAT_DENSE_PARSE_SCORE: usize = 180_000;
pub(super) const MIN_FTML_COMPAT_TABBED_RENDER_BYTES: usize = 100_000;
pub(super) const MIN_FTML_COMPAT_TABBED_MARKERS: usize = 10;
pub(super) const MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS: u64 = 150;
pub(super) const MIN_URL_OFFSET_LISTPAGES_CONTENT_BYTES: usize = 100_000;
pub(super) const MIN_URL_OFFSET_LISTPAGES_RENDER_TIMEOUT_SECS: u64 = 10;
pub(super) const INCLUDE_VARIABLE_OPEN_SENTINEL: &str = "__WIKIJUMP_INCLUDE_VAR_OPEN__";
pub(super) const INCLUDE_VARIABLE_CLOSE_SENTINEL: &str = "__WIKIJUMP_INCLUDE_VAR_CLOSE__";
const WIKIDOT_LITERAL_INCLUDE_SENTINEL: &str = "__WIKIJUMP_LITERAL_INCLUDE__";
pub(super) const WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL: &str =
    "\u{1f}WIKIJUMP_UNEXPANDED_INCLUDE_9f4ac2d851f24f6d\u{1f}";
pub(super) const WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX: &str = "WIKIJUMPWIKIDOTCOMPATHTML";
pub(super) const WIKIDOT_COMPAT_LINK_SENTINEL_PREFIX: &str = "WIKIJUMPWIKIDOTCOMPATLINK";
pub(super) const WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX: &str =
    "WIKIJUMPWIKIDOTWIKIPEDIALINK";
pub(super) const WIKIDOT_WIKIPEDIA_LINK_SENTINEL_NONCE_LEN: usize = 32;
#[cfg(test)]
const WIKIDOT_COLOR_SPAN_SENTINEL_PREFIX: &str = "WIKIJUMPWIKIDOTCOLORSPAN";
pub(super) const WIKIDOT_INLINE_HTML_SENTINEL_PREFIX: &str = "WIKIJUMPWIKIDOTINLINEHTML";
pub(super) const WIKIDOT_RATE_ANCHOR_SENTINEL_PREFIX: &str = "WIKIJUMPWIKIDOTRATEANCHOR";
pub(super) const WIKIDOT_TABVIEW_SCRIPT: &str = "";
pub(super) const WIKIDOT_TABVIEW_INIT_SCRIPT: &str = r#"<script type="text/javascript" src="/wikidot/scripts/tabview-compat.js"></script>"#;
const MAX_WIKIDOT_COMPAT_FALLBACK_TITLE_LINKS: usize = 128;

pub(super) static INCLUDE_VARIABLE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\$(?P<name>[a-zA-Z0-9_\-]+)\}").unwrap());
pub(super) static COUNTPAGES_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[module\s+CountPages(?P<head>(?:"[^"]*"|'[^']*'|[^\]])*)\]\](?:(?P<body>.*?)\[\[/module\]\])?"#,
    )
    .unwrap()
});
pub(super) static RATE_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[module\s+Rate(?P<head>(?:\s[^\]]*)?)\]\]").unwrap()
});
pub(super) static WIKIDOT_RATE_ANCHOR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"\[\[a href="javascript:;" onclick="(?P<onclick>WIKIDOT\.modules\.PageRateWidgetModule\.listeners\.(?:rate\(event, -?1\)|cancelVote\(event\)))" title="(?P<title>[^"]*)"\]\](?P<label>[^\[]*)\[\[/a\]\]"#,
    )
    .unwrap()
});
pub(super) static TAGCLOUD_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[module\s+TagCloud(?P<head>[^\]]*)\]\]").unwrap()
});
pub(super) static RATEDPAGES_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+RatedPages(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .unwrap()
});
pub(super) static PAGECALENDAR_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[module\s+PageCalendar(?P<head>[^\]]*)\]\]").unwrap()
});
pub(super) static REGISTRY_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[module\s+(?P<name>NewPage|Clone|Join)\b(?P<head>(?:[^\]"]+|"[^"]*")*)\]\]"#,
    )
    .unwrap()
});
pub(super) static GENERATED_LISTPAGES_HTML_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<table class="wiki-content-table" data-wikijump-compat-listpages="1">.*?</table>|<ol data-wikijump-compat-listpages="1">.*?</ol>|<div class="feedinfo" data-wikijump-compat-listpages-feed="1">.*?</div>|<span class="odate time_-?[0-9]+ format_[A-Za-z0-9%_.-]+" data-wikijump-compat-date="1">[^<>]*</span>|<span class="printuser avatarhover" data-wikijump-compat-listpages-user="1">.*?</span>|<span class="page-rate-list-pages-start" data-rating="[^"]*" data-wikijump-compat-listpages-rating="1">[^<>]*</span>|<span data-wikijump-compat-listpages-preview="1" style="white-space: pre-wrap;">[^<>]*</span>"#,
    )
    .unwrap()
});

#[cfg(test)]
static GENERATED_COMPAT_TABLE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<table class="wiki-content-table" data-wikijump-compat-listpages="1">.*?</table>|<ol data-wikijump-compat-listpages="1">.*?</ol>|<div class="feedinfo" data-wikijump-compat-listpages-feed="1">.*?</div>|<div id="ml-[0-9]+" data-wikijump-compat-members="1"[^>]*>.*?</div>|<div class="backlinks-module-box" data-wikijump-compat-backlinks="1"[^>]*>.*?</div>|<div class="new-page-box" data-wikijump-compat-new-page="1"[^>]*>.*?</div>|<a class="button" data-wikijump-compat-clone="1"[^>]*>.*?</a>|<span class="odate time_-?[0-9]+ format_[A-Za-z0-9%_.-]+" data-wikijump-compat-date="1">[^<>]*</span>|<span class="page-rate-list-pages-start" data-rating="[^"]*" data-wikijump-compat-listpages-rating="1">[^<>]*</span>|<span data-wikijump-compat-listpages-preview="1" style="white-space: pre-wrap;">[^<>]*</span>"#,
    )
    .unwrap()
});
pub(super) static WIKIDOT_RESIDUAL_DIV_PARAGRAPH_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
        r#"(?is)<p>\s*(?:(?P<open>\[\[div[^\]]*\]\])|(?P<close>\[\[/div\]\]))\s*</p>"#,
    )
    .unwrap()
    });
static WIKIDOT_USER_INLINE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\*user\s+(?P<name>[^\]]+)\]\]").unwrap());
pub(super) static WIKIDOT_CURRENT_PAGE_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(r"\[#(?:(?P<fragment>[^\s\]\n]+))?\s+(?P<label>[^\]\n]+)\]").unwrap()
    });
pub(super) static WIKIDOT_LABELED_EMAIL_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
            r"\[(?P<email>[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+)\s+(?P<label>[^\]\n]+)\]",
        )
        .unwrap()
    });
pub(super) static WIKIDOT_STAR_LOCAL_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\*/(?P<target>[^\s\]\n]+)\s+(?P<label>[^\]\n]+)\]").unwrap()
});
pub(super) static WIKIDOT_LABELED_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[\[(?P<target>[^\]|\n]+)\|(?P<label>[^\]\n]*)\]\]\]").unwrap()
});
static WIKIDOT_MULTILINE_LABELED_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\[\[\[(?P<target>[^\]|\n]+)\|(?P<label>[^\]]*\n[^\]]*)\]\]\]")
        .unwrap()
});
pub(super) static WIKIDOT_QUADRUPLE_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\[\[(?P<target>[^\]\n]+)\]\]\]\]").unwrap());
pub(super) static WIKIDOT_UNLABELED_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[\[(?P<target>[^\]\n]+)\]\]\]").unwrap());
static WIKIDOT_LOCAL_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[/(?P<target>[^\s\]\n]+)\s+(?P<label>[^\]\n]+)\]").unwrap()
});
static WIKIDOT_EXTERNAL_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\*?(?P<url>https?://[^\s\]]+)\s+(?P<label>[^\]]+)\]").unwrap()
});
pub(super) static WIKIDOT_WIKIPEDIA_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[wikipedia:(?P<target>[^\s\]\n]+)(?:\s+(?P<label>[^\]\n]+))?\]")
        .unwrap()
});
pub(super) static WIKIDOT_COLOR_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<hashes>#{2,})(?P<color>[A-Za-z0-9_-]+)\s*\|(?P<body>.*?)##").unwrap()
});
pub(super) static WIKIDOT_BOLD_UNDERLINE_SPAN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\*\*__(?P<body>[^\n]*?)(?:__\*\*|\*\*__)").unwrap());
pub(super) static WIKIDOT_BOLD_OUTER_COLOR_SPAN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(
            r"\*\*(?P<hashes>#{2,})(?P<color>[A-Za-z0-9_-]+)\s*\|(?P<body>[^\n]*?)##\*\*",
        )
        .unwrap()
    });
pub(super) static WIKIDOT_BOLD_COLOR_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\*\*(?P<hashes>#{2,})(?P<color>[A-Za-z0-9_-]+)\s*\|(?P<body>[^\n]*?)\*\*##",
    )
    .unwrap()
});
pub(super) static WIKIDOT_ESCAPED_NBSP_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@<(?P<html>&nbsp;)>@").unwrap());
static WIKIDOT_IMAGE_BLOCK_INCLUDE_START_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?is)\[\[include(?:[ \t\r\n]+|\[!--.*?--\])+"#,
        r#"(?::(?P<site>[A-Za-z0-9_.-]+):)?component:image-block"#,
        r#"(?P<after>(?:[ \t\r\n]+|\[!--.*?--\])+|\||\]\])"#,
    ))
    .unwrap()
});
pub(super) static WIKIDOT_INCLUDE_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[\s*(?P<keyword>include)(?P<after>\s+|\[!--)").unwrap()
});
pub(super) static WIKIDOT_EMAIL_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<span class="wiki-email" style="visibility: visible;"><a href="mailto:([^"]+)">([^<]+)</a></span>"#,
    )
    .unwrap()
});
static WIKIDOT_EMAIL_CLASS_SPAN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<span class="wiki-email">(?P<body>[^<]*)</span>"#).unwrap()
});
static WIKIDOT_OBFUSCATED_EMAIL_BODY_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[A-Za-z0-9.-]+\|[A-Za-z0-9._%+-]+#[^<\r\n]+$"#).unwrap()
});
static WIKIDOT_RECOVERABLE_REVERSED_EMAIL_BODY_REGEX: LazyLock<Regex> = LazyLock::new(
    || {
        Regex::new(
            r#";tg&(?P<domain1>[A-Za-z0-9.-]+)\|(?P<user1>[A-Za-z0-9._%+-]+);tl&#.*?;tg&(?P<domain2>[A-Za-z0-9.-]+)\|(?P<user2>[A-Za-z0-9._%+-]+);tl&"#,
        )
        .unwrap()
    },
);
pub(super) static WIKIDOT_EMBED_PARAGRAPH_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<p>\[\[embed\]\]<br/?>(.*?)<br/?>\[\[/embed\]\]</p>"#).unwrap()
});
static WIKIDOT_LOCAL_FILE_URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?P<quote>["']|[=&?])(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"'<>\s]+)"#,
    )
    .unwrap()
});
static WIKIDOT_STYLE_ATTR_URL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"style="(?P<content>[^"]*)""#).unwrap());
static WIKIDOT_STYLE_ATTR_ENTITY_URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"url\((?P<open>&#39;|&quot;)(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"'<>\s]*?)(?P<close>&#39;|&quot;)\)"#,
    )
    .unwrap()
});
static WIKIDOT_LOCAL_FILE_CSS_URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?P<prefix>url\(\s*["']?)(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"')<>\s]+)"#,
    )
    .unwrap()
});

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
    async fn acquire_render_permit(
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

    fn owned_page_info(page_info: &PageInfo<'_>) -> PageInfo<'static> {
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

    async fn render_page_with_include_limit(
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
                list_pages_pager_route: super::list_pages::ListPagesPagerRoute::SavedPage,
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

    async fn expand_render_wikitext(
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
            wikitext = super::preview_module::extract_preview_module_metadata(&wikitext)
                .wikitext;
            wikitext =
                super::overrides_module::extract_metadata_override_modules(&wikitext)
                    .wikitext;
        }
        let enable_legacy_includes = match current_site_id {
            Some(site_id) => SiteService::get_optional(ctx, Reference::Id(site_id))
                .await?
                .map(|site| site.enable_legacy_includes)
                .unwrap_or(true),
            None => true,
        };
        let mut wikidot_compat_text = CompatTextFragments::new(&wikitext);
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
            neutralize_authored_markers(&mut wikitext);
            protect_authored_runtime_marker_literals(
                &mut wikitext,
                &mut wikidot_compat_text,
            );
        }
        let mut wikidot_compat_html = CompatHtmlFragments::new(&wikitext);
        wikitext = super::runtime_modules::expand_logged_out_modules(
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
        if wikitext_has_page_contexts_or_variables(&wikitext) {
            let root_snapshot = PageContextSnapshot::from_page_info(page_info);
            let explicit_pages =
                super::page_context::collect_explicit_context_pages(&wikitext);
            let mut context_snapshots = BTreeMap::new();
            if let Some(site_id) = current_site_id {
                for slug in explicit_pages {
                    if let Ok(Some(page)) = crate::services::PageService::get_optional(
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
                                comments: None,
                                revisions: None,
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
        let theme_previewer_blank =
            !page_preview && super::runtime_modules::has_theme_previewer_blank(&wikitext);
        let theme_previewer_url = if page_preview {
            None
        } else {
            super::runtime_modules::theme_previewer_url(&wikitext)
        };
        let mut module_query_cache = super::categories::ModuleQueryCache::default();
        let member_gated_module_access =
            super::runtime_modules::MemberGatedModuleAccess::new(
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
            let rate_score = match (has_rate_module, current_page_id, page_preview) {
                (true, Some(page_id), false) => ScoreService::score(ctx, page_id)
                    .await
                    .or_raise(make_error)?,
                _ => page_info.score,
            };
            let rating_votes = match (has_rate_module, current_page_id, page_preview) {
                (true, Some(page_id), false) => Some(
                    PageQueryService::effective_vote_count(ctx, page_id)
                        .await
                        .or_raise(make_error)?,
                ),
                _ => None,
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
        if settings.enable_page_syntax && has_wikidot_iframe_syntax(&wikitext) {
            wikitext = expand_wikidot_iframe_syntax(wikitext, &mut wikidot_compat_html);
        }
        wikitext =
            super::svg_block::expand_svg_blocks(wikitext, &mut wikidot_compat_html);
        wikitext =
            super::timer_module::expand_timer_modules(wikitext, &mut wikidot_compat_html);
        wikitext = super::reading_time::expand_reading_time_modules(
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

    fn prepare_outer_render_wikitext(
        expanded: ExpandedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
    ) -> OuterPreparedRenderWikitext {
        Self::prepare_outer_render_wikitext_with_link_titles(
            expanded, page_info, settings, None,
        )
    }

    fn prepare_outer_render_wikitext_with_link_titles(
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

    fn prepare_outer_render_wikitext_observed(
        expanded: ExpandedRenderWikitext,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        observer: &mut impl FnMut(CorpusReplayPreparationStage),
    ) -> OuterPreparedRenderWikitext {
        Self::prepare_outer_render_wikitext_observed_impl(
            expanded, page_info, settings, None, observer,
        )
    }

    fn prepare_outer_render_wikitext_observed_impl(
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
            Self::normalize_wikidot_cross_closed_div_collapsibles(&mut expanded.wikitext);
            Self::normalize_wikidot_div_style_url_quotes(&mut expanded.wikitext);
            // Live evaluates an iftags gate that opens a div head; do so
            // before the head-truncation pass so ftml sees a clean div
            // instead of gate brackets parsed as a junk link.
            resolve_gate_bearing_div_heads(
                &mut expanded.wikitext,
                &wikidot_compat_text,
                &page_info.tags,
            );
            Self::protect_wikidot_unbound_include_variables(
                &mut expanded.wikitext,
                &mut wikidot_compat_text,
            );
            Self::normalize_wikidot_multiline_page_links(&mut expanded.wikitext);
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

        truncate_wikidot_heads_at_exhibited_gates(
            &mut expanded.wikitext,
            &mut wikidot_compat_text,
        );

        exhibit_cross_closed_code_div_openers(
            &mut expanded.wikitext,
            &mut wikidot_compat_text,
        );

        // OC-WAVE1-FIX-5: emulate live Wikidot's DUPCOLL-MOX cross-closed div
        // desync. Gated on the exact exhibiting mox-3line block + a later
        // credit:start scope; standalone mox, swapped order, g1's bare closer,
        // and unrelated themes are untouched.
        drop_cross_closed_mox_collapsible(&mut expanded.wikitext);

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

    fn prepare_inner_render_wikitext(
        outer: OuterPreparedRenderWikitext,
        settings: &WikitextSettings,
    ) -> InnerPreparedRenderWikitext {
        Self::prepare_inner_render_wikitext_observed(outer, settings, &mut |_| {})
    }

    fn prepare_inner_render_wikitext_observed(
        mut outer: OuterPreparedRenderWikitext,
        settings: &WikitextSettings,
        observer: &mut impl FnMut(CorpusReplayPreparationStage),
    ) -> InnerPreparedRenderWikitext {
        debug_assert!(!outer.compatibility_fallback);

        observer(CorpusReplayPreparationStage::InnerProtection);
        let started = Instant::now();
        normalize_wikitext_syntax_compat(
            &mut outer.wikitext,
            &mut outer.protection.wikidot_compat_text,
            true,
        );
        let image_captions = if settings.layout == Layout::Wikijump {
            extract_image_caption_attributes(&mut outer.wikitext)
        } else {
            Vec::new()
        };
        let wikidot_compat_links =
            Self::protect_wikidot_compat_links(&mut outer.wikitext, settings);
        let wikidot_wikipedia_links =
            Self::protect_wikidot_wikipedia_links(&mut outer.wikitext, settings);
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
            wikidot_compat_links,
            wikidot_wikipedia_links,
            wikidot_embed_iframes,
            image_captions,
            timings: outer.timings,
        }
    }

    pub(super) async fn render_inner(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        options: RenderInnerOptions<'_>,
    ) -> Result<RenderInnerOutput> {
        tokio::task::yield_now().await;
        let RenderInnerOptions {
            observed_user_info,
            render_context,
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
            persist_compiled_text,
            url,
        } = options;
        let list_pages_pager_route = render_context.list_pages_pager_route();
        let RenderContext {
            current_site_id,
            current_category_id,
            current_page_id,
            text_block_page_id,
            html_block_owner_slug,
            lifecycle,
            suppress_nested_list_pages,
        } = render_context;
        let allow_wikidot_styleframe = matches!(
            lifecycle,
            RenderLifecycle::SavedPage | RenderLifecycle::PagePreview
        );

        if let Some((trace, CorpusRenderScope::Body)) = trace {
            trace.set_dimension(CorpusRenderDimension::SourceBytes, wikitext.len());
        }

        let make_error =
            || Error::new("failed to perform render operation", ErrorType::Render);
        let current_site = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::SiteLoad);
            match current_site_id {
                Some(site_id) => Some(
                    SiteService::get(ctx, Reference::Id(site_id))
                        .await
                        .or_raise(make_error)?,
                ),
                None => None,
            }
        };

        let hosted_code_source = text_block_page_id.and_then(|_| {
            scan_compat_code_blocks(&wikitext).ok().map(|mut blocks| {
                mark_comment_wrapped_code_blocks(&wikitext, &mut blocks);
                blocks
            })
        });
        let expanded = Self::expand_render_wikitext(
            ctx,
            wikitext,
            page_info,
            settings,
            RenderExpansionOptions {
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
                render_cost_budget: render_cost_budget.clone(),
                expanded_include_cache,
                trace,
                url,
                list_pages_pager_route,
                page_preview: lifecycle == RenderLifecycle::PagePreview,
                suppress_nested_list_pages,
                view_independent_compiled: persist_compiled_text,
            },
        )
        .await?;
        let render_current_page_id = (lifecycle != RenderLifecycle::PagePreview)
            .then_some(current_page_id)
            .flatten();
        Box::pin(Self::render_inner_expanded(RenderInnerExpandedArgs {
            ctx,
            expanded,
            page_info,
            settings,
            current_site_id,
            current_page_id: render_current_page_id,
            viewer_user_id,
            text_block_page_id,
            html_block_owner_slug,
            hosted_code_source,
            allow_wikidot_styleframe,
            page_preview: lifecycle == RenderLifecycle::PagePreview,
            current_site,
            trace,
            persist_compiled_text,
            trusted_corpus_render,
            observed_user_info,
            defer_residual_marker_cleanup: suppress_nested_list_pages,
        }))
        .await
    }

    pub(super) async fn render_wikidot_syntax_inner(
        ctx: &ServiceContext<'_>,
        mut wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        current_site_id: i64,
        viewer_user_id: Option<i64>,
        current_site: SiteModel,
    ) -> Result<RenderInnerOutput> {
        if settings.layout.legacy() {
            Self::trim_wikidot_document_leading_whitespace(&mut wikitext);
        }
        Self::render_inner_expanded(RenderInnerExpandedArgs {
            ctx,
            expanded: ExpandedRenderWikitext {
                theme_previewer_blank: false,
                theme_previewer_url: None,
                wikidot_compat_html: CompatHtmlFragments::new(&wikitext),
                wikidot_compat_text: CompatTextFragments::new(&wikitext),
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                nested_list_pages_suppressed: false,
                url_offset_list_pages_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            },
            page_info,
            settings,
            current_site_id: Some(current_site_id),
            current_page_id: None,
            viewer_user_id,
            text_block_page_id: None,
            html_block_owner_slug: None,
            hosted_code_source: None,
            allow_wikidot_styleframe: true,
            page_preview: true,
            current_site: Some(current_site),
            trace: None,
            persist_compiled_text: false,
            trusted_corpus_render: false,
            observed_user_info: None,
            defer_residual_marker_cleanup: false,
        })
        .await
    }

    async fn render_inner_expanded(
        args: RenderInnerExpandedArgs<'_, '_, '_>,
    ) -> Result<RenderInnerOutput> {
        let RenderInnerExpandedArgs {
            ctx,
            expanded,
            page_info,
            settings,
            current_site_id,
            current_page_id,
            viewer_user_id,
            text_block_page_id,
            html_block_owner_slug,
            hosted_code_source,
            allow_wikidot_styleframe,
            page_preview,
            current_site,
            trace,
            persist_compiled_text,
            trusted_corpus_render,
            observed_user_info,
            defer_residual_marker_cleanup,
        } = args;
        let config = ctx.config();
        let strip_residual = move |html: &str| {
            Self::strip_residual_markers_if_nested(html, defer_residual_marker_cleanup)
        };
        let make_error =
            || Error::new("failed to perform render operation", ErrorType::Render);
        let render_cross_site_files = match current_site.as_ref() {
            Some(site) if site_is_wikidot_local_asset_mirror(site) => Some(
                Self::load_cross_site_imported_files(ctx, site, &expanded.wikitext)
                    .await
                    .or_raise(make_error)?,
            ),
            _ => None,
        };
        let async_cross_site_files = render_cross_site_files.clone();
        let theme_previewer_blank = expanded.theme_previewer_blank && !page_preview;
        let theme_previewer_url = if page_preview {
            None
        } else {
            expanded.theme_previewer_url.clone()
        };
        let expanded_include_count = expanded.expanded_include_count;
        let nested_list_pages_suppressed = expanded.nested_list_pages_suppressed;
        let mut expanded = expanded;
        let stylesheet_links =
            extract_stylesheet_links(&mut expanded.wikitext, settings.enable_page_syntax);
        if !allow_wikidot_styleframe {
            Self::neutralize_untrusted_wikidot_styleframe_embeds(&mut expanded.wikitext);
        }
        let protected_link_titles = match current_site_id {
            Some(site_id) => {
                let page_references =
                    Self::collect_protected_inline_page_references(&expanded.wikitext);
                if page_references.is_empty() {
                    None
                } else {
                    let page_existence = LinkService::resolve_page_existence(
                        ctx,
                        site_id,
                        &page_info.site,
                        &page_references,
                        viewer_user_id,
                    )
                    .await
                    .or_raise(make_error)?;
                    let mut link_titles = WikidotCompatLinkTitleMap::new();
                    link_titles
                        .set_page_existence(page_info.site.to_string(), page_existence);
                    Some(link_titles)
                }
            }
            None => None,
        };
        let outer = match protected_link_titles.as_ref() {
            Some(link_titles) => Self::prepare_outer_render_wikitext_with_link_titles(
                expanded,
                page_info,
                settings,
                Some(link_titles),
            ),
            None => Self::prepare_outer_render_wikitext(expanded, page_info, settings),
        };
        if let Some((trace, scope)) = trace {
            trace.add_us(
                scope,
                CorpusRenderStage::Normalization,
                outer.timings.normalization_us,
            );
            trace.add_us(
                scope,
                CorpusRenderStage::OuterProtect,
                outer.timings.outer_protection_us,
            );
            trace.add_us(
                scope,
                CorpusRenderStage::FallbackCheck,
                outer.timings.fallback_check_us,
            );
        }
        if outer.compatibility_fallback {
            let OuterPreparedRenderWikitext {
                wikitext,
                included_pages,
                url_offset_list_pages_content_bytes: _,
                protection,
                compatibility_fallback: _,
                timings: _,
            } = outer;
            let fallback_link_titles = {
                let _stage = StageGuard::new(trace, CorpusRenderStage::FallbackTitles);
                if let (Some(site_id), Some(site)) =
                    (current_site_id, current_site.as_ref())
                {
                    match Self::load_wikidot_compat_fallback_link_titles(
                        ctx,
                        site_id,
                        &site.slug,
                        &wikitext,
                        viewer_user_id,
                    )
                    .await
                    .or_raise(make_error)
                    {
                        Ok(titles) => titles,
                        Err(error) => {
                            protection.defuse();
                            return Err(error);
                        }
                    }
                } else {
                    WikidotCompatLinkTitleMap::new()
                }
            };
            let fallback_render_stage =
                StageGuard::new(trace, CorpusRenderStage::FallbackRender);
            let root_page_full_slug = Self::page_info_full_slug(page_info);
            let fallback_emission = WikidotHtmlBlockEmission {
                owner_page_slug: html_block_owner_slug.as_deref(),
                root_page_slug: (!root_page_full_slug.is_empty())
                    .then_some(root_page_full_slug.as_str()),
                page_language: Some(page_info.language.as_ref()),
            };
            let (
                wikidot_css_modules,
                fallback_html_block_texts,
                fallback_code_blocks,
                body,
                backlinks,
            ) = {
                let _cross_site_file_gate =
                    install_cross_site_file_gate(async_cross_site_files.as_ref());
                let fallback_output =
                    Self::render_oversized_wikidot_compatibility_fallback(
                        &wikitext,
                        current_site.as_ref(),
                        config,
                        settings
                            .enable_html_blocks
                            .then_some(page_info.page.as_ref()),
                        Some(&fallback_link_titles),
                        fallback_emission,
                    );
                protection.restore(|protection| {
                    let mut backlinks = ftml::data::Backlinks::new();
                    backlinks.included_pages.extend(included_pages);
                    let native_list_wikipedia_links =
                        protection.take_native_list_wikipedia_links();
                    Self::record_wikidot_wikipedia_backlinks(
                        &mut backlinks,
                        &native_list_wikipedia_links,
                    );
                    let mut wikidot_css_modules =
                        protection.take_css_modules(strip_residual);
                    Self::localize_wikidot_generated_styles(
                        &mut wikidot_css_modules,
                        current_site.as_ref(),
                        config,
                    );
                    let fallback_html_block_texts: Vec<String> = fallback_output
                        .html_block_texts
                        .iter()
                        .map(|html| {
                            let html = protection.compat_html().restore(html);
                            let html = protection
                                .compat_html()
                                .restore_remaining_markers_as_text(&html);
                            let html = Self::restore_protected_wikidot_inline_html(
                                Self::restore_protected_wikidot_color_spans(
                                    html,
                                    protection.color_spans(),
                                ),
                                protection.inline_html(),
                            );
                            let html = Self::localize_wikidot_local_file_urls(
                                &html,
                                current_site.as_ref(),
                                config,
                            );
                            protection
                                .restore_compat_text_with_cleanup(&html, strip_residual)
                        })
                        .collect();
                    let fallback_code_blocks: Vec<CodeBlock<'static>> = fallback_output
                        .code_blocks
                        .iter()
                        .map(
                            |code_block @ CodeBlock {
                                 contents,
                                 language,
                                 name,
                                 wikidot_block_open_elements,
                                 wikidot_label_spans,
                                 ..
                             }| {
                                CodeBlock {
                            contents: Cow::Owned(
                                protection.restore_compat_text_with_cleanup(
                                    &Self::restore_wikidot_code_block_compatibility(
                                        &protection.compat_html().restore_plain(contents),
                                        current_site.as_ref(),
                                        config,
                                    ),
                                    strip_residual,
                                ),
                            ),
                            language: language
                                .as_ref()
                                .map(|language| Cow::Owned(language.to_string())),
                            name: name.as_ref().map(|name| Cow::Owned(name.to_string())),
                            wikidot_block_open_elements: wikidot_block_open_elements
                                .iter()
                                .map(|element| element.to_owned())
                                .collect(),
                            wikidot_label_spans: wikidot_label_spans
                                .iter()
                                .map(AttributeMap::to_owned)
                                .collect(),
                            ..code_block.to_owned()
                        }
                            },
                        )
                        .collect();
                    let body = protection.compat_html().restore(&fallback_output.body);
                    let body = protection
                        .compat_html()
                        .restore_remaining_markers_as_text(&body);
                    let body = Self::restore_protected_wikidot_inline_html(
                        Self::restore_protected_wikidot_color_spans(
                            body,
                            protection.color_spans(),
                        ),
                        protection.inline_html(),
                    );
                    let body = Self::localize_wikidot_local_file_urls(
                        &body,
                        current_site.as_ref(),
                        config,
                    );
                    let body = protection
                        .restore_compat_text_with_cleanup(&body, strip_residual);
                    (
                        wikidot_css_modules,
                        fallback_html_block_texts,
                        fallback_code_blocks,
                        body,
                        backlinks,
                    )
                })
            };
            let mut html_output = HtmlOutput {
                body,
                meta: Vec::new(),
                styles: wikidot_css_modules,
                resource_requirements: Vec::new(),
                backlinks,
            };
            if !Self::resolve_wikidot_embed_video_requirements(&mut html_output) {
                return Err(Error::new(
                    "failed to resolve typed Wikidot embedvideo requirements",
                    ErrorType::Render,
                )
                .into());
            }
            if !Self::resolve_wikidot_social_requirements(
                &mut html_output,
                page_info,
                current_site.as_ref(),
                page_preview,
            ) {
                return Err(Error::new(
                    "failed to resolve typed Wikidot social requirements",
                    ErrorType::Render,
                )
                .into());
            }
            if !Self::resolve_wikidot_gallery_requirements(
                ctx,
                &mut html_output,
                current_site_id,
                current_page_id,
                viewer_user_id,
                current_site.as_ref(),
                trusted_corpus_render,
            )
            .await?
            {
                return Err(Error::new(
                    "failed to resolve typed Wikidot gallery requirements",
                    ErrorType::Render,
                )
                .into());
            }
            drop(fallback_render_stage);
            if let Some((trace, CorpusRenderScope::Body)) = trace {
                trace.set_dimension(
                    CorpusRenderDimension::OutputBytes,
                    html_output.body.len(),
                );
            }
            let compiled_hash = Self::persist_or_hash_compiled_text(
                ctx,
                trace,
                &html_output.body,
                persist_compiled_text,
                make_error,
            )
            .await?;
            if let Some(page_id) = text_block_page_id {
                TextBlockService::validate_page_block_counts(
                    fallback_html_block_texts.len(),
                    fallback_code_blocks.len(),
                )
                .or_raise(make_error)?;
                let html_blocks: Vec<TextBlock> = fallback_html_block_texts
                    .iter()
                    .map(|html| TextBlock {
                        text: html,
                        text_type: None,
                        mime: MIME_HTML,
                        name: None,
                    })
                    .collect();

                let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlBlocks);
                TextBlockService::add_blocks(
                    ctx,
                    page_id,
                    TextBlockType::Html,
                    &html_blocks,
                )
                .await
                .or_raise(make_error)?;

                persist_hosted_code_blocks(
                    ctx,
                    page_id,
                    &fallback_code_blocks,
                    hosted_code_source.as_deref(),
                    current_site.as_ref(),
                    false,
                    async_cross_site_files.as_ref(),
                )
                .await
                .or_raise(make_error)?;
            }

            return Ok(RenderInnerOutput {
                theme_previewer_blank,
                theme_previewer_url,
                stylesheet_links,
                html_output,
                errors: Vec::new(),
                compiled_hash,
                expanded_include_count,
                nested_list_pages_suppressed,
            });
        }
        let render_page_info = Self::owned_page_info(page_info);
        let render_html_block_owner_slug = html_block_owner_slug.clone();
        let render_settings = settings.clone();
        let render_config = config.clone();
        let render_current_site = current_site.clone();
        let render_timeout = Self::ftml_compat_render_timeout(
            &render_config,
            &outer.wikitext,
            outer.url_offset_list_pages_content_bytes,
        );
        let worker_trace = trace.map(|(trace, scope)| (trace.clone(), scope));
        let parse_worker_trace = worker_trace.clone();
        let parser_page_info = render_page_info.clone();
        let parse_settings = render_settings.clone();
        let parse_permit = Self::acquire_render_permit(ctx).await?;
        let parse_queued_at = parse_worker_trace.as_ref().map(|_| Instant::now());
        let parse_started = Instant::now();
        let (parse_tx, mut parse_rx) = oneshot::channel();
        task::spawn_blocking(move || {
            let _permit = parse_permit;
            let trace = parse_worker_trace
                .as_ref()
                .map(|(trace, scope)| (trace, *scope));
            if let (Some((trace, scope)), Some(queued_at)) = (trace, parse_queued_at) {
                trace.record_elapsed(scope, CorpusRenderStage::WorkerQueue, queued_at);
            }
            let prepared = Self::prepare_inner_render_wikitext(outer, &parse_settings);
            let mut parsed = ParsedFtmlRender::parse(
                prepared,
                &parser_page_info,
                &parse_settings,
                trace,
            );
            resolve_typed_root_site_grid_runtime_modules(&mut parsed.tree);
            resolve_typed_root_recent_threads_runtime_modules(&mut parsed.tree);
            restore_compat_text_in_link_targets(
                &mut parsed.tree,
                parsed.prepared.protection.compat_text(),
            );
            restore_html_fragments_as_text_in_table_of_contents(
                &mut parsed.tree,
                parsed.prepared.protection.color_spans(),
                parsed.prepared.protection.compat_html(),
                parsed.prepared.protection.inline_html(),
            );
            if let Err(parsed) = parse_tx.send(parsed) {
                parsed.prepared.protection.defuse();
            }
        });
        let parse_outcome = timeout(render_timeout, &mut parse_rx).await;
        if parse_outcome.is_err() {
            parse_rx.close();
            if let Ok(late) = parse_rx.try_recv() {
                late.prepared.protection.defuse();
            }
        }
        let parsed = parse_outcome
            .or_raise(|| {
                Error::new("failed to parse due to timeout", ErrorType::RenderTimeout)
            })?
            .or_raise(|| Error::new("failed to join parse task", ErrorType::Render))?;
        let parse_elapsed = parse_started.elapsed();
        let page_references = parsed.tree.page_references();
        let user_references = parsed.tree.user_references();
        let page_existence = match current_site_id {
            Some(site_id) => Some(
                match LinkService::resolve_page_existence(
                    ctx,
                    site_id,
                    &render_page_info.site,
                    &page_references,
                    viewer_user_id,
                )
                .await
                .or_raise(make_error)
                {
                    Ok(existence) => existence,
                    Err(error) => {
                        parsed.prepared.protection.defuse();
                        return Err(error);
                    }
                },
            ),
            None => None,
        };
        let user_info = match observed_user_info {
            Some(users) => UserInfoSnapshot::from_observed(users),
            None => {
                match UserInfoSnapshot::load(
                    ctx,
                    &user_references,
                    render_settings.layout,
                )
                .await
                {
                    Ok(user_info) => user_info,
                    Err(error) => {
                        parsed.prepared.protection.defuse();
                        return Err(error);
                    }
                }
            }
        };
        let restored_code_blocks = Self::restore_rendered_code_blocks(
            &parsed.tree.code_blocks,
            &parsed.prepared.protection,
            render_current_site.as_ref(),
            &render_config,
            &strip_residual,
        );
        let code_link_allowlist = select_code_link_allowlist(
            &restored_code_blocks,
            hosted_code_source.as_deref(),
            |code| {
                Self::restore_wikidot_code_block_compatibility(
                    code,
                    render_current_site.as_ref(),
                    &render_config,
                )
            },
        );
        let render_permit = Self::acquire_render_permit(ctx).await?;
        let render_queued_at = worker_trace.as_ref().map(|_| Instant::now());
        let render_task = task::spawn_blocking(move || {
            let _permit = render_permit;
            let _cross_site_file_gate =
                render_cross_site_files.map(CrossSiteFileGate::install);
            let trace = worker_trace.as_ref().map(|(trace, scope)| (trace, *scope));
            if let (Some((trace, scope)), Some(queued_at)) = (trace, render_queued_at) {
                trace.record_elapsed(scope, CorpusRenderStage::WorkerQueue, queued_at);
            }
            let mut html_output = parsed.render(
                &render_page_info,
                &render_settings,
                page_existence.as_ref(),
                &user_info,
                code_link_allowlist.as_ref(),
                trace,
            );
            let legacy_action_registry = LegacyActionRegistry::from_resource_requirements(
                &html_output.resource_requirements,
            );
            let wikidot_tabview_ids: Vec<String> = html_output
                .resource_requirements
                .iter()
                .filter_map(|requirement| {
                    requirement
                        .wikidot_tab_view_requirement()
                        .map(|requirement| requirement.id().to_owned())
                })
                .collect();
            let ParsedFtmlRender {
                prepared,
                tree,
                errors,
            } = parsed;
            let InnerPreparedRenderWikitext {
                wikitext: _,
                included_pages,
                protection,
                wikidot_compat_links,
                wikidot_wikipedia_links,
                wikidot_embed_iframes,
                image_captions,
                timings: _,
            } = prepared;
            let (html_block_texts, code_blocks) = {
                let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlCompat);
                protection.restore(|protection| {
                    let mut wikidot_css_modules = protection.take_css_modules(strip_residual);
                    if !wikidot_css_modules.is_empty() {
                        wikidot_css_modules.append(&mut html_output.styles);
                        Self::localize_wikidot_generated_styles(
                            &mut wikidot_css_modules,
                            render_current_site.as_ref(),
                            &render_config,
                        );
                        html_output.styles = wikidot_css_modules;
                    } else {
                        Self::localize_wikidot_generated_styles(
                            &mut html_output.styles,
                            render_current_site.as_ref(),
                            &render_config,
                        );
                    }
                    html_output.body = Self::restore_protected_wikidot_embed_iframes(
                        std::mem::take(&mut html_output.body),
                        &wikidot_embed_iframes,
                    );
                    let body = protection.compat_html().restore(&html_output.body);
                    html_output.body = protection
                        .compat_html()
                        .restore_remaining_markers_as_text(&body);
                    html_output.body = Self::restore_protected_wikidot_color_spans(
                        std::mem::take(&mut html_output.body),
                        protection.color_spans(),
                    );
                    html_output.body = Self::restore_protected_wikidot_inline_html(
                        std::mem::take(&mut html_output.body),
                        protection.inline_html(),
                    );
                    if render_page_info.page.as_ref() == "_ajax-module-connector" {
                        html_output.body = protect_ajax_module_literal_markers(
                            std::mem::take(&mut html_output.body),
                            protection.compat_text_mut(),
                        );
                    }
                    html_output.body = Self::restore_protected_wikidot_wikipedia_links(
                        std::mem::take(&mut html_output.body),
                        &wikidot_wikipedia_links,
                    );
                    html_output.body = Self::restore_protected_wikidot_compat_links(
                        std::mem::take(&mut html_output.body),
                        &wikidot_compat_links,
                    );
                    Self::record_protected_wikidot_wikipedia_backlinks(
                        &mut html_output.backlinks,
                        &wikidot_wikipedia_links,
                    );
                    let native_list_wikipedia_links =
                        protection.take_native_list_wikipedia_links();
                    Self::record_wikidot_wikipedia_backlinks(
                        &mut html_output.backlinks,
                        &native_list_wikipedia_links,
                    );
                    html_output.body =
                        Self::restore_wikidot_render_compatibility_for_context_with_resources(
                            &html_output.body,
                            render_current_site.as_ref(),
                            &render_config,
                            allow_wikidot_styleframe,
                            &wikidot_tabview_ids,
                        );
                    html_output.body = Self::restore_wikidot_include_block_break(&html_output.body);
                    html_output.body = protection
                        .restore_compat_text_with_cleanup(&html_output.body, strip_residual);
                    if render_settings.layout == Layout::Wikidot {
                        legacy_action_registry
                            .remove_renderer_ids_from_wikidot_html(&mut html_output.body);
                    }
                    html_output.backlinks.included_pages.extend(included_pages);
                    let html_block_texts: Vec<String> = tree
                        .html_blocks
                        .iter()
                        .map(|html| {
                            let html = protection.compat_html().restore(html);
                            let html = protection
                                .compat_html()
                                .restore_remaining_markers_as_text(&html);
                            let html = Self::localize_wikidot_local_file_urls(
                                &html,
                                render_current_site.as_ref(),
                                &render_config,
                            );
                            protection
                                .restore_compat_text_with_cleanup(&html, strip_residual)
                        })
                        .collect();
                    if render_settings.layout == Layout::Wikidot
                        && render_settings.enable_html_blocks
                        && !html_block_texts.is_empty()
                    {
                        html_output.body = Self::rewrite_wikidot_html_block_iframe_urls(
                            std::mem::take(&mut html_output.body),
                            &render_page_info,
                            &html_block_texts,
                            render_html_block_owner_slug.as_deref(),
                        );
                    } else if render_settings.layout == Layout::Wikijump {
                        html_output.body = upgrade_wikijump_images_to_figure(
                            std::mem::take(&mut html_output.body),
                            &image_captions,
                        );
                        if render_settings.enable_html_blocks
                            && !html_block_texts.is_empty()
                        {
                            html_output.body = rewrite_html_blocks_to_srcdoc_iframes(
                                std::mem::take(&mut html_output.body),
                                &render_page_info,
                                &html_block_texts,
                            );
                        }
                        html_output.body =
                            apply_render_time_substitutions(&html_output.body);
                    }
                    let code_blocks = restored_code_blocks;
                    (html_block_texts, code_blocks)
                })
            };

            FtmlRenderOutput {
                html_output,
                errors,
                html_block_texts,
                code_blocks,
            }
        });

        let FtmlRenderOutput {
            html_output,
            errors,
            html_block_texts,
            code_blocks,
        } = timeout(render_timeout.saturating_sub(parse_elapsed), render_task)
            .await
            .or_raise(|| {
                Error::new("failed to render due to timeout", ErrorType::RenderTimeout)
            })?
            .or_raise(|| Error::new("failed to join render task", ErrorType::Render))?;

        let embed_video_permit = Self::acquire_render_permit(ctx).await?;
        let (mut html_output, embed_video_resolved) = timeout(
            render_timeout,
            task::spawn_blocking(move || {
                let _permit = embed_video_permit;
                let mut html_output = html_output;
                let resolved =
                    Self::resolve_wikidot_embed_video_requirements(&mut html_output);
                (html_output, resolved)
            }),
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve typed Wikidot embedvideo requirements due to timeout",
                ErrorType::RenderTimeout,
            )
        })?
        .or_raise(|| {
            Error::new(
                "failed to join Wikidot embedvideo resolution task",
                ErrorType::Render,
            )
        })?;
        if !embed_video_resolved {
            return Err(Error::new(
                "failed to resolve typed Wikidot embedvideo requirements",
                ErrorType::Render,
            )
            .into());
        }
        if !Self::resolve_wikidot_social_requirements(
            &mut html_output,
            page_info,
            current_site.as_ref(),
            page_preview,
        ) {
            return Err(Error::new(
                "failed to resolve typed Wikidot social requirements",
                ErrorType::Render,
            )
            .into());
        }
        if !Self::resolve_wikidot_gallery_requirements(
            ctx,
            &mut html_output,
            current_site_id,
            current_page_id,
            viewer_user_id,
            current_site.as_ref(),
            trusted_corpus_render,
        )
        .await?
        {
            return Err(Error::new(
                "failed to resolve typed Wikidot gallery requirements",
                ErrorType::Render,
            )
            .into());
        }

        {
            let _cross_site_file_gate =
                install_cross_site_file_gate(async_cross_site_files.as_ref());
            Self::localize_wikidot_render_output_file_urls(
                &mut html_output.body,
                &mut html_output.styles,
                current_site.as_ref(),
                config,
            );
        }
        if settings.layout == Layout::Wikijump {
            html_output.body =
                super::cross_origin_images::add_crossorigin_to_external_images(
                    &html_output.body,
                );
            html_output.body =
                super::semantic_buttons::replace_javascript_anchors_with_buttons(
                    &html_output.body,
                );
        }

        if let Some((trace, CorpusRenderScope::Body)) = trace {
            trace.set_dimension(
                CorpusRenderDimension::OutputBytes,
                html_output.body.len(),
            );
        }

        {
            let _stage = StageGuard::new(trace, CorpusRenderStage::BlocksValidate);
            if text_block_page_id.is_some() {
                TextBlockService::validate_page_block_counts(
                    html_block_texts.len(),
                    code_blocks.len(),
                )
                .or_raise(make_error)?;
            }
        }

        let compiled_hash = Self::persist_or_hash_compiled_text(
            ctx,
            trace,
            &html_output.body,
            persist_compiled_text,
            make_error,
        )
        .await?;

        if let Some(page_id) = text_block_page_id {
            debug_assert_eq!(settings.mode, WikitextMode::Page);

            {
                let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlBlocks);
                let html_blocks: Vec<TextBlock> = html_block_texts
                    .iter()
                    .map(|html| TextBlock {
                        text: html,
                        text_type: None,
                        mime: MIME_HTML,
                        name: None,
                    })
                    .collect();

                TextBlockService::add_blocks(
                    ctx,
                    page_id,
                    TextBlockType::Html,
                    &html_blocks,
                )
                .await
                .or_raise(make_error)?;
            }

            {
                let _stage = StageGuard::new(trace, CorpusRenderStage::CodeBlocks);
                persist_hosted_code_blocks(
                    ctx,
                    page_id,
                    &code_blocks,
                    hosted_code_source.as_deref(),
                    current_site.as_ref(),
                    true,
                    async_cross_site_files.as_ref(),
                )
                .await
                .or_raise(make_error)?;
            }
        }

        Ok(RenderInnerOutput {
            theme_previewer_blank,
            theme_previewer_url,
            stylesheet_links,
            html_output,
            errors,
            compiled_hash,
            expanded_include_count,
            nested_list_pages_suppressed,
        })
    }

    fn restore_rendered_code_blocks(
        code_blocks: &[CodeBlock<'_>],
        protection: &RenderProtectionBundle,
        current_site: Option<&SiteModel>,
        config: &Config,
        strip_residual: &impl Fn(&str) -> String,
    ) -> Vec<CodeBlock<'static>> {
        code_blocks
            .iter()
            .map(
                |code_block @ CodeBlock {
                     contents,
                     language,
                     name,
                     wikidot_block_open_elements,
                     wikidot_label_spans,
                     ..
                 }| {
                    let contents = Self::restore_wikidot_code_block_compatibility(
                        &protection.compat_html().restore_plain(contents),
                        current_site,
                        config,
                    );
                    let contents = protection
                        .restore_compat_text_with_cleanup(&contents, strip_residual);
                    CodeBlock {
                        contents: Cow::Owned(contents),
                        language: language
                            .as_ref()
                            .map(|language| Cow::Owned(language.to_string())),
                        name: name.as_ref().map(|name| Cow::Owned(name.to_string())),
                        wikidot_block_open_elements: wikidot_block_open_elements
                            .iter()
                            .map(|element| element.to_owned())
                            .collect(),
                        wikidot_label_spans: wikidot_label_spans
                            .iter()
                            .map(AttributeMap::to_owned)
                            .collect(),
                        ..code_block.to_owned()
                    }
                },
            )
            .collect()
    }

    async fn persist_or_hash_compiled_text(
        ctx: &ServiceContext<'_>,
        trace: Option<(&CorpusRenderTrace, CorpusRenderScope)>,
        html: &str,
        persist_compiled_text: bool,
        make_error: impl Fn() -> Error,
    ) -> Result<TextHash> {
        let _stage = StageGuard::new(trace, CorpusRenderStage::CompiledText);
        if persist_compiled_text {
            TextService::create_deferred(ctx, html.to_owned()).or_raise(make_error)
        } else {
            Ok(k12_hash(html.as_bytes()))
        }
    }

    pub(super) fn wikidot_obfuscated_email(email: &str) -> Option<String> {
        let (user, domain) = email.split_once('@')?;

        if user.is_empty() || domain.is_empty() {
            return None;
        }

        let reversed_user: String = user.chars().rev().collect();
        let reversed_domain: String = domain.chars().rev().collect();

        Some(format!(
            "{reversed_domain}|{reversed_user}#{reversed_domain}|{reversed_user}"
        ))
    }

    pub(super) fn split_trailing_email_punctuation(email: &str) -> (&str, &str) {
        let email_end = email
            .trim_end_matches(|character| {
                matches!(character, '.' | ',' | ';' | ':' | '!' | '?')
            })
            .len();

        email.split_at(email_end)
    }

    pub(super) fn localize_wikidot_local_file_urls(
        html: &str,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) -> String {
        let Some(current_site) = current_site else {
            return html.to_owned();
        };

        let html = WIKIDOT_LOCAL_FILE_URL_REGEX
            .replace_all(html, |captures: &regex::Captures<'_>| {
                let host = &captures["host"];
                // Wikidot serves `//local--code/...` like `/local--code/...`.
                let path = format!("/{}", captures["path"].trim_start_matches('/'));
                let Some(localized) = Self::localized_wikidot_local_file_url(
                    host,
                    &path,
                    current_site,
                    config,
                ) else {
                    return captures.get(0).map_or("", |m| m.as_str()).to_owned();
                };

                format!("{}{}", &captures["quote"], localized)
            })
            .into_owned();

        let html = WIKIDOT_LOCAL_FILE_CSS_URL_REGEX
            .replace_all(&html, |captures: &regex::Captures<'_>| {
                let host = &captures["host"];
                let path = format!("/{}", captures["path"].trim_start_matches('/'));
                let Some(localized) = Self::localized_wikidot_local_file_url(
                    host,
                    &path,
                    current_site,
                    config,
                ) else {
                    return captures.get(0).map_or("", |m| m.as_str()).to_owned();
                };

                format!("{}{}", &captures["prefix"], localized)
            })
            .into_owned();

        let html = WIKIDOT_STYLE_ATTR_URL_REGEX
            .replace_all(&html, |captures: &regex::Captures<'_>| {
                let content = WIKIDOT_STYLE_ATTR_ENTITY_URL_REGEX
                    .replace_all(&captures["content"], |inner: &regex::Captures<'_>| {
                        let host = &inner["host"];
                        let path = format!("/{}", inner["path"].trim_start_matches('/'));
                        let Some(localized) = Self::localized_wikidot_local_file_url(
                            host,
                            &path,
                            current_site,
                            config,
                        ) else {
                            return inner.get(0).map_or("", |m| m.as_str()).to_owned();
                        };

                        format!("url({}{}{})", &inner["open"], localized, &inner["close"])
                    })
                    .into_owned();

                format!("style=\"{content}\"")
            })
            .into_owned();

        local_code_urls::localize_wikidot_page_code_css_urls(&html, current_site, config)
    }

    fn localize_wikidot_generated_styles(
        styles: &mut [String],
        current_site: Option<&SiteModel>,
        config: &Config,
    ) {
        for style in styles {
            *style = Self::localize_wikidot_local_file_urls(style, current_site, config);
        }
    }

    fn localize_wikidot_render_output_file_urls(
        body: &mut String,
        styles: &mut [String],
        current_site: Option<&SiteModel>,
        config: &Config,
    ) {
        *body = Self::localize_wikidot_local_file_urls(body, current_site, config);
        Self::localize_wikidot_generated_styles(styles, current_site, config);
    }

    fn localized_wikidot_local_file_url(
        host: &str,
        path: &str,
        current_site: &SiteModel,
        config: &Config,
    ) -> Option<String> {
        let site_slug = local_file_host_site_slug(host, config)?;
        if site_accepts_wikidot_local_asset_slug(current_site, &site_slug) {
            return Some(localized_files_url(
                config,
                current_site.slug.as_str(),
                path,
            ));
        }
        if site_accepts_cross_site_wdfiles_local_file(current_site, host, path) {
            if cross_site_local_file_is_held(path) {
                return Some(localized_files_url(
                    config,
                    current_site.slug.as_str(),
                    path,
                ));
            }
            return None;
        }
        if local_lab_has_reserved_scp_asset_mirror(config, &site_slug) {
            return Some(localized_files_url(config, site_slug.as_str(), path));
        }
        direct_wdfiles_local_file_url(host, path)
    }

    async fn load_cross_site_imported_files(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        wikitext: &str,
    ) -> Result<CrossSiteImportedFiles> {
        let keys =
            collect_cross_site_wdfiles_attachment_keys(wikitext, site.slug.as_str());
        let present =
            FileService::active_attachment_keys(ctx, site.site_id, &keys).await?;
        let mut files = CrossSiteImportedFiles::default();
        for (page, name) in present {
            files.insert(&page, &name);
        }
        Ok(files)
    }

    pub(in crate::services::render) async fn expand_includes(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        current_site_slug: &str,
        settings: &WikitextSettings,
        options: IncludeExpansionOptions<'_>,
    ) -> Result<IncludeExpansion> {
        let IncludeExpansionOptions {
            current_site_id,
            source_attachment_owner,
            source_cache,
            compat_text,
            enable_legacy_includes,
            expand_wikidot_image_blocks,
            omit_iftags_branches,
            budget,
            render_cost_budget,
            include_mode,
        } = options;
        let Some(current_site_id) = current_site_id else {
            return Ok(IncludeExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
            });
        };

        if !settings.enable_page_syntax
            || !enable_legacy_includes
            || !include_mode.allows_any()
        {
            return Ok(IncludeExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
            });
        }

        let mut wikitext = wikitext;
        let protected_messy = if !include_mode.allows_messy() {
            protect_messy_includes(&mut wikitext)
        } else {
            false
        };
        if let Some(owner) = source_attachment_owner.as_ref() {
            qualify_included_relative_image_attachments(
                &mut wikitext,
                &owner.site_slug,
                &owner.page_slug,
            );
        }

        let mut expansion = Self::expand_includes_for_site(
            ctx,
            wikitext,
            IncludeExpansionContext {
                current_site_id,
                current_site_slug: current_site_slug.to_owned(),
                imported_source_site: None,
                attachment_owner: source_attachment_owner,
                page_info,
                settings,
                omit_iftags_branches,
                expand_wikidot_image_blocks,
                max_total_includes: budget.maximum,
                render_cost_budget,
                raw_zone: false,
            },
            source_cache,
            compat_text,
            0,
            budget.remaining,
        )
        .await?;
        remove_enclosed_iftags_markers(&mut expansion.wikitext);
        source_cache
            .attachment_provenance
            .restore_unresolved(&mut expansion.wikitext);
        unprotect_include_variables(&mut expansion.wikitext);
        if protected_messy {
            restore_messy_includes(&mut expansion.wikitext);
        }

        Ok(expansion)
    }

    fn expand_includes_for_site<'a>(
        ctx: &'a ServiceContext<'_>,
        wikitext: String,
        expansion_context: IncludeExpansionContext<'a>,
        include_source_cache: &'a mut IncludeSourceCache,
        compat_text: &'a mut CompatTextFragments,
        depth: usize,
        mut remaining_includes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<IncludeExpansion>> + Send + 'a>> {
        Box::pin(async move {
            let mut wikitext = wikitext;
            Self::normalize_wikidot_multiline_includes(&mut wikitext);
            if expansion_context.settings.layout.legacy() {
                expand_malformed_include_targets(
                    &mut wikitext,
                    expansion_context.page_info.language.as_ref(),
                );
            }
            if expansion_context.omit_iftags_branches {
                Self::prepare_wikidot_conditionals_before_include_expansion_for_page_preview(
                    &mut wikitext,
                    compat_text,
                    depth,
                );
            } else {
                Self::prepare_wikidot_conditionals_before_include_expansion_with_mode(
                    &mut wikitext,
                    expansion_context.page_info,
                    compat_text,
                    depth,
                    expansion_context.raw_zone,
                );
            }
            Self::mask_wikidot_literal_include_markers(&mut wikitext);
            let image_block_included_pages = if expansion_context
                .expand_wikidot_image_blocks
                && expansion_context.current_site_slug
                    == expansion_context.page_info.site.as_ref()
            {
                Self::expand_wikidot_image_block_includes_with_provenance(
                    &mut wikitext,
                    expansion_context.page_info,
                    expansion_context.attachment_owner.as_ref().map(|owner| {
                        (owner.site_slug.as_str(), owner.page_slug.as_str())
                    }),
                    Some(&include_source_cache.attachment_provenance),
                )
            } else {
                Vec::new()
            };

            if !has_include_opening_candidate(&wikitext) {
                Self::unmask_wikidot_literal_include_markers(&mut wikitext);
                charge_include_expansion_residue(
                    &expansion_context.render_cost_budget,
                    compat_text,
                    &wikitext,
                    0,
                    depth,
                )?;
                protect_include_variables(&mut wikitext);
                return Ok(IncludeExpansion {
                    wikitext,
                    included_pages: image_block_included_pages,
                    expanded_include_count: 0,
                });
            }

            let (mut wikitext, include_section_selectors) =
                extract_include_section_selectors(wikitext);
            let mut include_display_pages = collect_include_display_pages(&wikitext);
            let mut includes = Vec::new();
            ftml::include(
                &wikitext,
                expansion_context.settings,
                CollectingIncluder {
                    includes: &mut includes,
                    language: expansion_context.page_info.language.as_ref(),
                },
                include_error,
            )?;

            if includes.is_empty() {
                let mut wikitext = wikitext;
                Self::unmask_wikidot_literal_include_markers(&mut wikitext);
                charge_include_expansion_residue(
                    &expansion_context.render_cost_budget,
                    compat_text,
                    &wikitext,
                    0,
                    depth,
                )?;
                protect_include_variables(&mut wikitext);
                return Ok(IncludeExpansion {
                    wikitext,
                    included_pages: image_block_included_pages,
                    expanded_include_count: 0,
                });
            }

            let includes_enclosed = include_enclosure_flags(
                &wikitext,
                &includes,
                depth,
                expansion_context.raw_zone,
            );

            if depth >= MAX_INCLUDE_EXPANSION_DEPTH {
                Self::unmask_wikidot_literal_include_markers(&mut wikitext);
                protect_unexpanded_include_openings(&mut wikitext);
                charge_include_expansion_residue(
                    &expansion_context.render_cost_budget,
                    compat_text,
                    &wikitext,
                    0,
                    depth,
                )?;
                protect_include_variables(&mut wikitext);
                return Ok(IncludeExpansion {
                    wikitext,
                    included_pages: image_block_included_pages,
                    expanded_include_count: 0,
                });
            }

            RenderRuntime::new(ctx)
                .prefetch_include_sources(
                    expansion_context.current_site_id,
                    &includes,
                    expansion_context.imported_source_site.as_deref(),
                    include_source_cache,
                )
                .await?;

            let scope_key = if includes.is_empty() {
                String::new()
            } else {
                expansion_context.scope_key()
            };
            let mut fetched_pages = Vec::with_capacity(includes.len());
            let mut nested_included_pages = Vec::with_capacity(includes.len());
            let mut nested_include_counts = Vec::with_capacity(includes.len());
            let mut accounted_child_bytes = 0usize;

            for (index, include) in includes.iter().enumerate() {
                if let Err(error) = expansion_context
                    .render_cost_budget
                    .charge(1, "include expansion")
                {
                    return Err(Error::new(error.to_string(), ErrorType::Render).into());
                }
                if remaining_includes == 0 {
                    return Err(Error::new(
                        format!(
                            "include expansion exceeded maximum total includes {}",
                            expansion_context.max_total_includes,
                        ),
                        ErrorType::Render,
                    )
                    .into());
                }
                remaining_includes -= 1;

                let callsite_owner = Self::include_attachment_owner(&expansion_context);
                let mut attachment_variable_owners = AttachmentVariableOwners::new();
                let variables = include
                    .variables()
                    .iter()
                    .map(|(name, value)| {
                        if let Some((decoded, owner)) =
                            include_source_cache.attachment_provenance.decode(value)
                        {
                            attachment_variable_owners
                                .insert(name.to_string(), owner.clone());
                            (Cow::Owned(name.to_string()), Cow::Owned(decoded.clone()))
                        } else {
                            attachment_variable_owners
                                .insert(name.to_string(), callsite_owner.clone());
                            (Cow::Owned(name.to_string()), Cow::Owned(value.to_string()))
                        }
                    })
                    .collect::<VariableMap<'static>>();
                let arguments = include
                    .arguments()
                    .iter()
                    .map(|(name, value)| {
                        let decoded = include_source_cache
                            .attachment_provenance
                            .decode(value)
                            .map(|(decoded, _)| decoded.as_str())
                            .unwrap_or(value.as_ref());
                        (Cow::Owned(name.to_string()), Cow::Owned(decoded.to_owned()))
                    })
                    .collect::<IncludeArguments<'static>>();
                let include = IncludeRef::with_arguments(
                    include.page_ref().clone(),
                    variables,
                    arguments,
                );

                let source = RenderRuntime::new(ctx)
                    .fetch_include_source(
                        expansion_context.current_site_id,
                        &expansion_context.current_site_slug,
                        include.page_ref(),
                        expansion_context.imported_source_site.as_deref(),
                        include_source_cache,
                    )
                    .await?;

                let Some(mut source) = source else {
                    fetched_pages.push(None);
                    nested_included_pages.push(Vec::new());
                    nested_include_counts.push(0);
                    continue;
                };
                if let Some(Some(selector)) = include_section_selectors.get(index) {
                    source.wikitext = super::list_pages::content_sections::wikidot_content_section_by_selector(
                        &source.wikitext,
                        Some(selector),
                    );
                }

                let expansion_key = Self::include_expansion_key(
                    &include,
                    &attachment_variable_owners,
                    &source,
                    &scope_key,
                    includes_enclosed.get(index).copied().unwrap_or(true),
                    depth,
                );
                if let Some(cached) =
                    include_source_cache.expanded_include(&expansion_key)
                    && cached.expanded_include_count <= remaining_includes
                {
                    let cached_logical_len = compat_text
                        .logical_len(&cached.wikitext)
                        .unwrap_or(usize::MAX);
                    if let Err(error) =
                        expansion_context.render_cost_budget.charge_expanded_bytes(
                            cached_logical_len,
                            "cached include expansion",
                        )
                    {
                        return Err(
                            Error::new(error.to_string(), ErrorType::Render).into()
                        );
                    }
                    remaining_includes -= cached.expanded_include_count;
                    accounted_child_bytes =
                        accounted_child_bytes.saturating_add(cached_logical_len);
                    fetched_pages.push(Some(cached.wikitext.clone()));
                    nested_included_pages.push(cached.included_pages.clone());
                    nested_include_counts.push(cached.expanded_include_count);
                    continue;
                }
                let fragments_before = compat_text.fragment_count();
                let provenance_before =
                    include_source_cache.attachment_provenance.entry_count();

                qualify_relative_image_variable_attachments(
                    &mut source.wikitext,
                    include.variables(),
                    &attachment_variable_owners,
                );
                protect_forwarded_attachment_variables(
                    &mut source.wikitext,
                    include.variables(),
                    &attachment_variable_owners,
                    &mut include_source_cache.attachment_provenance,
                );
                prepare_include_source_variables_and_comment_branches(
                    &mut source.wikitext,
                    &include,
                    expansion_context.page_info,
                    compat_text,
                )?;
                qualify_included_relative_image_attachments(
                    &mut source.wikitext,
                    &source.site_slug,
                    &source.page_slug,
                );
                select_included_metacomponent_documentation(&mut source.wikitext);

                let nested_raw_zone =
                    includes_enclosed.get(index).copied().unwrap_or(true);
                let nested_context =
                    expansion_context.for_nested_source(&source, nested_raw_zone);
                let expansion = Self::expand_includes_for_site(
                    ctx,
                    source.wikitext,
                    nested_context,
                    include_source_cache,
                    compat_text,
                    depth + 1,
                    remaining_includes,
                )
                .await?;
                if expansion.expanded_include_count > remaining_includes {
                    return Err(Error::new(
                        format!(
                            "include expansion exceeded maximum total includes {}",
                            expansion_context.max_total_includes,
                        ),
                        ErrorType::Render,
                    )
                    .into());
                }
                remaining_includes -= expansion.expanded_include_count;
                nested_include_counts.push(expansion.expanded_include_count);

                let mut nested_wikitext = expansion.wikitext;
                if nested_raw_zone {
                    Self::prepare_wikidot_conditionals_for_include_expansion_with_mode(
                        &mut nested_wikitext,
                        expansion_context.page_info,
                        compat_text,
                        true,
                    );
                } else {
                    Self::prepare_wikidot_conditionals_for_include_expansion(
                        &mut nested_wikitext,
                        expansion_context.page_info,
                        compat_text,
                    );
                }
                // Included pages can carry gate-bearing div heads too
                // (component:toggle-sidebar-bhl L81). Resolve those before
                // the include is spliced, so ftml does not parse them as
                // junk links.
                resolve_gate_bearing_div_heads(
                    &mut nested_wikitext,
                    compat_text,
                    &expansion_context.page_info.tags,
                );
                remove_nested_include_boundaries(&mut nested_wikitext);
                if compat_text.fragment_count() == fragments_before
                    && include_source_cache.attachment_provenance.entry_count()
                        == provenance_before
                {
                    include_source_cache.cache_expanded_include(
                        expansion_key,
                        CachedIncludeExpansion {
                            wikitext: nested_wikitext.clone(),
                            included_pages: expansion.included_pages.clone(),
                            expanded_include_count: expansion.expanded_include_count,
                        },
                    );
                }
                accounted_child_bytes = accounted_child_bytes.saturating_add(
                    compat_text
                        .logical_len(&nested_wikitext)
                        .unwrap_or(usize::MAX),
                );
                fetched_pages.push(Some(nested_wikitext));
                nested_included_pages.push(expansion.included_pages);
            }

            let missing_replacements = collect_missing_include_replacements(
                &includes,
                &fetched_pages,
                &mut include_display_pages,
                compat_text,
                expansion_context.page_info.language.as_ref(),
            );
            let (mut expanded, direct_included_pages) = ftml::include(
                &wikitext,
                expansion_context.settings,
                PreparedIncluder {
                    pages: fetched_pages,
                    missing_replacements,
                    language: expansion_context.page_info.language.to_string(),
                },
                include_error,
            )?;

            Self::unmask_wikidot_literal_include_markers(&mut expanded);
            charge_include_expansion_residue(
                &expansion_context.render_cost_budget,
                compat_text,
                &expanded,
                accounted_child_bytes,
                depth,
            )?;
            protect_include_variables(&mut expanded);

            let mut included_pages = image_block_included_pages;
            let expanded_include_count = direct_included_pages.len()
                + nested_include_counts.into_iter().sum::<usize>();
            for (page_ref, nested_pages) in
                direct_included_pages.into_iter().zip(nested_included_pages)
            {
                included_pages.push(page_ref);
                included_pages.extend(nested_pages);
            }

            Ok(IncludeExpansion {
                wikitext: expanded,
                included_pages,
                expanded_include_count,
            })
        })
    }

    fn include_attachment_owner(
        context: &IncludeExpansionContext<'_>,
    ) -> AttachmentOwner {
        context.attachment_owner.clone().unwrap_or_else(|| {
            let page_slug = match context.page_info.category.as_deref() {
                Some(category) => format!("{category}:{}", context.page_info.page),
                None => context.page_info.page.to_string(),
            };
            AttachmentOwner {
                site_slug: context.current_site_slug.clone(),
                page_slug,
            }
        })
    }

    #[cfg(test)]
    fn protect_wikidot_css_modules_before_first_list_pages(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Option<CompatTextFragments> {
        protect_css_modules_before_first_list_pages(wikitext, settings)
    }

    #[cfg(test)]
    fn neutralize_authored_wikidot_compat_markers(wikitext: &mut String) {
        neutralize_authored_markers(wikitext);
    }

    #[cfg(test)]
    fn protect_generated_wikidot_compat_html(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Vec<ProtectedWikidotCompatHtml> {
        if !settings.enable_page_syntax {
            return Vec::new();
        }

        let mut fragments = Vec::new();
        *wikitext =
            Self::protect_generated_wikidot_compat_lists(wikitext, &mut fragments);
        let literal_regions = LiteralRegionIndex::new(wikitext);
        let protected = GENERATED_COMPAT_TABLE_REGEX
            .replace_all(wikitext, |captures: &regex::Captures<'_>| {
                let full_match = captures.get(0).expect("compat fragment capture exists");
                if literal_regions.contains(full_match.start()) {
                    return full_match.as_str().to_owned();
                }
                let marker = wikidot_compat_html_marker();
                let html = captures[0]
                    .replace(r#" data-wikijump-compat-listpages="1""#, "")
                    .replace(r#" data-wikijump-compat-list="1""#, "")
                    .replace(r#" data-wikijump-compat-members="1""#, "")
                    .replace(r#" data-wikijump-compat-backlinks="1""#, "")
                    .replace(r#" data-wikijump-compat-new-page="1""#, "")
                    .replace(r#" data-wikijump-compat-clone="1""#, "")
                    .replace(r#" data-wikijump-compat-date="1""#, "");
                fragments.push(ProtectedWikidotCompatHtml {
                    marker: marker.clone(),
                    html,
                });
                marker
            })
            .into_owned();
        *wikitext = protected;
        fragments
    }

    #[cfg(test)]
    fn protect_generated_wikidot_compat_lists(
        wikitext: &str,
        fragments: &mut Vec<ProtectedWikidotCompatHtml>,
    ) -> String {
        let mut output = String::with_capacity(wikitext.len());
        let mut rest = wikitext;
        let mut rest_offset = 0usize;
        let list_start = r#"<ul data-wikijump-compat-list="1">"#;
        let literal_regions = LiteralRegionIndex::new(wikitext);

        while let Some(start) = rest.find(list_start) {
            let (before, from_start) = rest.split_at(start);
            output.push_str(before);
            let absolute_start = rest_offset + start;

            if literal_regions.contains(absolute_start) {
                output.push_str(list_start);
                rest = &from_start[list_start.len()..];
                rest_offset = absolute_start + list_start.len();
                continue;
            }

            if let Some(end) = find_balanced_ul_end(from_start) {
                let fragment = &from_start[..end];
                let marker = wikidot_compat_html_marker();
                fragments.push(ProtectedWikidotCompatHtml {
                    marker: marker.clone(),
                    html: fragment.replace(r#" data-wikijump-compat-list="1""#, ""),
                });
                output.push_str(&marker);
                rest = &from_start[end..];
                rest_offset = absolute_start + end;
            } else {
                output.push_str(list_start);
                rest = &from_start[list_start.len()..];
                rest_offset = absolute_start + list_start.len();
            }
        }

        output.push_str(rest);
        output
    }

    #[cfg(test)]
    fn restore_protected_generated_wikidot_compat_html(
        mut html: String,
        fragments: &[ProtectedWikidotCompatHtml],
    ) -> String {
        for fragment in fragments {
            html = html.replace(&fragment.marker, &fragment.html);
        }
        html
    }

    fn protect_wikidot_color_spans(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> ProtectedWikidotColorSpans {
        protect_wikidot_color_spans(wikitext, settings)
    }

    fn protect_wikidot_inline_html_spans(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Vec<ProtectedWikidotInlineHtml> {
        protect_wikidot_inline_html_spans(wikitext, settings, None)
    }

    fn protect_wikidot_inline_html_spans_with_link_titles(
        wikitext: &mut String,
        settings: &WikitextSettings,
        link_titles: Option<&WikidotCompatLinkTitleMap>,
    ) -> Vec<ProtectedWikidotInlineHtml> {
        protect_wikidot_inline_html_spans(wikitext, settings, link_titles)
    }

    fn collect_protected_inline_page_references(wikitext: &str) -> Vec<PageRef> {
        let mut references: Vec<PageRef> = Vec::new();
        for pattern in [
            &WIKIDOT_BOLD_OUTER_COLOR_SPAN_REGEX,
            &WIKIDOT_BOLD_COLOR_SPAN_REGEX,
        ] {
            for captures in pattern.captures_iter(wikitext) {
                let body = &captures["body"];
                if !body.contains("[[[") && !body.contains("[/") {
                    continue;
                }
                for page_ref in collect_fallback_page_references(body) {
                    if !references.contains(&page_ref) {
                        references.push(page_ref);
                    }
                }
                for link in WIKIDOT_LOCAL_LINK_REGEX.captures_iter(body) {
                    if let Some(page_ref) = native_list_page_link_ref(&link["target"])
                        && !references.contains(&page_ref)
                    {
                        references.push(page_ref);
                    }
                }
            }
        }
        references
    }

    fn restore_protected_wikidot_color_spans(
        html: String,
        spans: &ProtectedWikidotColorSpans,
    ) -> String {
        restore_protected_wikidot_color_spans(html, spans)
    }

    fn restore_protected_wikidot_inline_html(
        html: String,
        spans: &[ProtectedWikidotInlineHtml],
    ) -> String {
        restore_protected_wikidot_inline_html(html, spans)
    }

    fn protect_unrendered_wikidot_color_markers(
        wikitext: String,
        settings: &WikitextSettings,
        fragments: &mut CompatTextFragments,
    ) -> String {
        if !settings.enable_page_syntax {
            return wikitext;
        }

        let literal_regions = LiteralRegionIndex::new_wikidot_protection(&wikitext);
        let mut output = String::with_capacity(wikitext.len());
        let mut cursor = 0;
        while let Some(start) =
            wikitext[cursor..].find("##").map(|offset| cursor + offset)
        {
            output.push_str(&wikitext[cursor..start]);
            // A color span with a functional descriptor (var(--x),
            // rgb(...), ...) cannot be claimed by the regex color-span
            // protection, whose descriptor class excludes parentheses,
            // but ftml renders such spans natively. Escaping either of
            // its markers here would leave the whole span as literal
            // text in the output (with the descriptor's -- rewritten by
            // dash handling), so a well-formed functional span keeps
            // both of its markers and is left for ftml. The span check
            // runs before the literal-region check because a span's two
            // markers can fall on opposite sides of a region boundary
            // (an unclosed [[tag in the body shields only the closer);
            // copying the span verbatim is byte-identical inside a
            // literal region too. A ## that continues a longer # run is
            // not a span opener, matching the literal-hash pins.
            let span_end = if start > 0 && wikitext.as_bytes()[start - 1] == b'#' {
                None
            } else {
                wikidot_functional_color_span_end(&wikitext, start)
            };
            if let Some(span_end) = span_end {
                output.push_str(&wikitext[start..span_end]);
                cursor = span_end;
                continue;
            }
            if literal_regions.contains(start) {
                output.push_str("##");
                cursor = start + 2;
                continue;
            }
            output.push_str(&fragments.push("##"));
            cursor = start + 2;
        }
        output.push_str(&wikitext[cursor..]);
        output
    }
}

/// If the `##` at `start` opens a color span with a functional descriptor
/// (e.g. `##var(--c-keyword)|body##`), returns the offset just past the
/// span's closing `##`. Functional descriptors are the forms ftml's
/// Wikidot color rule accepts but the regex color-span protection cannot
/// express, because its descriptor class excludes parentheses: a non-empty
/// descriptor of letters, digits, parentheses, commas, hyphens and spaces
/// that contains a function open, followed by a non-empty body and a
/// closing `##` on the same line.
fn wikidot_functional_color_span_end(source: &str, start: usize) -> Option<usize> {
    let rest = &source[start + 2..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let pipe = line.find('|')?;
    let descriptor = &line[..pipe];
    if descriptor.is_empty()
        || !descriptor.contains('(')
        || !descriptor.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'(' | b')' | b',' | b'-' | b' ' | b'\t')
        })
    {
        return None;
    }
    let body = &line[pipe + 1..];
    let close = body.find("##")?;
    if close == 0 {
        return None;
    }
    Some(start + 2 + pipe + 1 + close + 2)
}

pub(super) fn format_wikidot_list_pages_date(
    created_at: time::OffsetDateTime,
    format: &str,
) -> String {
    let month = [
        "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
        "Dec",
    ][created_at.month() as usize];
    let full_month = [
        "",
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ][created_at.month() as usize];
    let mut output = String::new();
    let mut chars = format.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            output.push(ch);
            continue;
        }
        match chars.next() {
            Some('d') => output.push_str(&format!("{:02}", created_at.day())),
            Some('e') => output.push_str(&created_at.day().to_string()),
            Some('b') => output.push_str(month),
            Some('B') => output.push_str(full_month),
            Some('m') => output.push_str(&format!("{:02}", created_at.month() as u8)),
            Some('Y') => output.push_str(&created_at.year().to_string()),
            Some('H') => output.push_str(&format!("{:02}", created_at.hour())),
            Some('M') => output.push_str(&format!("{:02}", created_at.minute())),
            Some('S') => output.push_str(&format!("{:02}", created_at.second())),
            Some('s') => output.push_str(&created_at.unix_timestamp().to_string()),
            Some('R') => output.push_str(&format!(
                "{:02}:{:02}",
                created_at.hour(),
                created_at.minute(),
            )),
            Some('u') => {
                output.push_str(&created_at.unix_timestamp().to_string());
            }
            Some('%') => output.push('%'),
            Some(other) => {
                output.push('%');
                output.push(other);
            }
            None => output.push('%'),
        }
    }
    output
}

pub(super) fn escape_list_pages_html_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn escape_list_pages_html_attr(value: &str) -> String {
    escape_list_pages_html_text(value).replace('"', "&quot;")
}

pub(crate) fn localized_runtime_module_label(
    ctx: &ServiceContext<'_>,
    locale: &str,
    message_key: &str,
    fallback: &str,
) -> String {
    localized_runtime_module_label_from_localizations(
        ctx.localization(),
        locale,
        message_key,
        fallback,
    )
}

pub(super) fn localized_runtime_module_label_from_localizations(
    localizations: &crate::locales::Localizations,
    locale: &str,
    message_key: &str,
    fallback: &str,
) -> String {
    let Ok(locales) = parse_locales(&[locale.to_owned()]) else {
        return fallback.to_owned();
    };
    let arguments = fluent::FluentArgs::new();
    localizations
        .translate_option(&locales, message_key, &arguments)
        .ok()
        .flatten()
        .map(|translation| translation.into_owned())
        .unwrap_or_else(|| fallback.to_owned())
}

pub(super) fn decode_wikidot_email_html_entities(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;

    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let entity_start = start + 1;
        let Some(relative_end) = rest[entity_start..].find(';') else {
            output.push_str(&rest[start..]);
            return output;
        };

        let entity_end = entity_start + relative_end;
        let entity = &rest[entity_start..entity_end];
        let decoded = match entity {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "#39" | "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            _ => decode_numeric_html_entity(entity),
        };

        if let Some(character) = decoded {
            output.push(character);
        } else {
            output.push_str(&rest[start..=entity_end]);
        }

        rest = &rest[entity_end + 1..];
    }

    output.push_str(rest);
    output
}

pub(super) fn format_list_pages_rating(score: Option<f32>) -> String {
    let Some(score) = score else {
        return String::new();
    };

    if score.fract() == 0.0 {
        format!("{score:.0}")
    } else {
        score.to_string()
    }
}

#[cfg(test)]
pub(super) fn members_compat_html_fixture(group: &str) -> String {
    let group_attr = escape_list_pages_html_attr(group);
    let group_script = escape_javascript_single_quoted(group);
    let body = if group.eq_ignore_ascii_case("moderators") {
        concat!(
            r#"<table><tr><td><span class="printuser avatarhover">"#,
            r#"<a href="http://www.wikidot.com/user:info/lambert-eggman" onclick="WIKIDOT.page.listeners.userInfo(10382670); return false;">"#,
            r#"<img alt="lambert-eggman" class="small" src="http://www.wikidot.com/avatar.php?userid=10382670&amp;amp;size=small&amp;amp;timestamp=1782003747" style="background-image:url(http://www.wikidot.com/userkarma.php?u=10382670)"/></a>"#,
            r#"<a href="http://www.wikidot.com/user:info/lambert-eggman" onclick="WIKIDOT.page.listeners.userInfo(10382670); return false;">lambert-eggman</a>"#,
            r#"</span></td></tr></table>"#,
        )
    } else {
        ""
    };

    format!(
        r#"<div id="ml-607935" data-wikijump-compat-members="1" data-group="{group_attr}">{body}<script type="text/javascript">function updateMemberList607935(pageNo) {{var p = {{}};p.group = '{group_script}';p.order = 'joined';p.page = pageNo;OZONE.ajax.requestModule("membership/MembersListModule", p, function(r) {{}});}}</script></div>"#,
    )
}

pub(super) fn render_clone_module(head: &str) -> String {
    let button = wikidot_module_argument(head, "button")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("Clone this site");

    format!(
        r#"<a class="button" data-wikijump-compat-clone="1" href="javascript:;">{button}</a>"#,
        button = escape_list_pages_html_text(button),
    )
}

#[cfg(test)]
fn escape_javascript_single_quoted(value: &str) -> String {
    value
        .replace('\\', r"\\")
        .replace('\'', r"\'")
        .replace('<', r"\x3C")
        .replace('>', r"\x3E")
        .replace('&', r"\x26")
        .replace('\u{2028}', r"\u2028")
        .replace('\u{2029}', r"\u2029")
        .replace('\n', r"\n")
        .replace('\r', r"\r")
}

pub(super) fn push_escaped_html(output: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
}

fn elapsed_micros(started: Instant) -> u64 {
    started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
}

fn corpus_replay_syntax_features(wikitext: &str) -> CorpusReplaySyntaxFeatures {
    let mut features = CorpusReplaySyntaxFeatures {
        bytes: wikitext.len(),
        block_markers: wikitext.matches("[[").count(),
        inline_delimiter_markers: ["**", "//", "__", "^^", ",,"]
            .into_iter()
            .map(|marker| wikitext.matches(marker).count())
            .sum(),
        ..CorpusReplaySyntaxFeatures::default()
    };

    for line in wikitext.lines() {
        features.lines += 1;
        features.max_line_bytes = features.max_line_bytes.max(line.len());
        let trimmed = line.trim_start_matches([' ', '\t']);
        features.quote_prefixed_lines += usize::from(trimmed.starts_with('>'));
        features.ordered_list_lines += usize::from(trimmed.starts_with("# "));
        features.unordered_list_lines += usize::from(trimmed.starts_with("* "));
        features.table_lines += usize::from(trimmed.starts_with("||"));
    }

    features
}

#[derive(Debug)]
pub(super) struct RenderInnerOutput {
    pub(super) theme_previewer_blank: bool,
    pub(super) theme_previewer_url: Option<String>,
    pub(super) stylesheet_links: Vec<PageStylesheetLink>,
    pub(super) html_output: HtmlOutput,
    pub(super) errors: Vec<ParseError>,
    pub(super) compiled_hash: TextHash,
    pub(super) expanded_include_count: usize,
    pub(super) nested_list_pages_suppressed: bool,
}

#[derive(Debug)]
pub(super) struct IncludeExpansion {
    pub(super) wikitext: String,
    pub(super) included_pages: Vec<PageRef>,
    pub(super) expanded_include_count: usize,
}

#[derive(Debug)]
pub(super) struct IncludeExpansionOptions<'a> {
    pub(super) current_site_id: Option<i64>,
    pub(super) source_attachment_owner: Option<AttachmentOwner>,
    pub(super) source_cache: &'a mut IncludeSourceCache,
    pub(super) compat_text: &'a mut CompatTextFragments,
    pub(super) enable_legacy_includes: bool,
    pub(super) expand_wikidot_image_blocks: bool,
    pub(super) omit_iftags_branches: bool,
    pub(super) budget: IncludeExpansionBudget,
    pub(super) render_cost_budget: super::render_budget::SharedRenderCostBudget,
    pub(super) include_mode: IncludeMode,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct IncludeExpansionBudget {
    pub(super) maximum: usize,
    pub(super) remaining: usize,
    pub(super) trusted_corpus_render: bool,
}

impl IncludeExpansionBudget {
    pub(super) fn new(maximum: usize, trusted_corpus_render: bool) -> Self {
        Self {
            maximum,
            remaining: maximum,
            trusted_corpus_render,
        }
    }

    pub(super) fn consume(&mut self, count: usize) {
        self.remaining = self.remaining.saturating_sub(count);
    }
}

#[derive(Debug)]
struct IncludeExpansionContext<'a> {
    current_site_id: i64,
    current_site_slug: String,
    imported_source_site: Option<String>,
    attachment_owner: Option<AttachmentOwner>,
    page_info: &'a PageInfo<'a>,
    settings: &'a WikitextSettings,
    omit_iftags_branches: bool,
    expand_wikidot_image_blocks: bool,
    max_total_includes: usize,
    render_cost_budget: super::render_budget::SharedRenderCostBudget,
    raw_zone: bool,
}

impl<'a> IncludeExpansionContext<'a> {
    fn scope_key(&self) -> String {
        format!(
            "{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}",
            self.current_site_id,
            self.current_site_slug,
            self.imported_source_site,
            self.attachment_owner,
            self.page_info.page,
            self.page_info.category,
            self.page_info.site,
            self.page_info.tags,
            self.page_info.language,
            self.settings,
            self.omit_iftags_branches,
            self.expand_wikidot_image_blocks,
            self.max_total_includes,
            self.raw_zone,
        )
    }

    fn for_nested_source(
        &self,
        source: &AuthorizedIncludeSource,
        raw_zone: bool,
    ) -> Self {
        Self {
            current_site_id: self.current_site_id,
            current_site_slug: self.current_site_slug.clone(),
            imported_source_site: source.source_site.clone(),
            attachment_owner: Some(AttachmentOwner {
                site_slug: source.site_slug.clone(),
                page_slug: source.page_slug.clone(),
            }),
            page_info: self.page_info,
            settings: self.settings,
            omit_iftags_branches: self.omit_iftags_branches,
            expand_wikidot_image_blocks: self.expand_wikidot_image_blocks,
            max_total_includes: self.max_total_includes,
            render_cost_budget: self.render_cost_budget.clone(),
            raw_zone: raw_zone || self.raw_zone,
        }
    }
}

fn protect_unexpanded_include_openings(wikitext: &mut String) {
    if !has_include_opening_candidate(wikitext) {
        return;
    }
    let source = wikitext.clone();
    let insertions = WIKIDOT_INCLUDE_OPEN_REGEX
        .captures_iter(&source)
        .map(|captures| {
            captures
                .name("keyword")
                .expect("include keyword capture exists")
                .start()
        })
        .collect::<Vec<_>>();
    for start in insertions.into_iter().rev() {
        wikitext.insert_str(start, WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL);
    }
}

fn restore_unexpanded_include_openings(wikitext: &mut String) {
    if wikitext.contains(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL) {
        *wikitext = wikitext.replace(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL, "");
    }
}

fn charge_include_expansion_residue(
    render_cost_budget: &super::render_budget::SharedRenderCostBudget,
    compat_text: &CompatTextFragments,
    wikitext: &str,
    accounted_child_bytes: usize,
    depth: usize,
) -> Result<()> {
    if depth == 0 {
        return Ok(());
    }
    let logical_len = compat_text.logical_len(wikitext).unwrap_or(usize::MAX);
    let residue = logical_len.saturating_sub(accounted_child_bytes);
    render_cost_budget
        .charge_expanded_bytes(residue, "include variable expansion")
        .map_err(|error| Error::new(error.to_string(), ErrorType::Render).into())
}

impl RenderService {
    fn include_expansion_key(
        include: &IncludeRef<'_>,
        owners: &AttachmentVariableOwners,
        source: &AuthorizedIncludeSource,
        scope_key: &str,
        raw_zone: bool,
        depth: usize,
    ) -> TextHash {
        let mut variable_parts = include
            .variables()
            .iter()
            .map(|(name, value)| format!("{name}\u{1f}{value}"))
            .collect::<Vec<_>>();
        variable_parts.sort_unstable();
        let argument_parts = include
            .arguments()
            .iter()
            .map(|(name, value)| format!("{name}\u{1f}{value}"))
            .collect::<Vec<_>>();
        let mut owner_parts = owners
            .iter()
            .map(|(name, owner)| format!("{name}\u{1f}{owner:?}"))
            .collect::<Vec<_>>();
        owner_parts.sort_unstable();
        k12_hash(
            format!(
                "{:?}|{}|{}|{}|{:?}|{}|{}|{:?}|{}|{}|{}",
                include.page_ref(),
                variable_parts.join("\u{1e}"),
                argument_parts.join("\u{1e}"),
                owner_parts.join("\u{1e}"),
                k12_hash(source.wikitext.as_bytes()),
                source.site_slug,
                source.page_slug,
                source.source_site,
                scope_key,
                raw_zone,
                depth,
            )
            .as_bytes(),
        )
    }
}

pub(super) fn include_enclosure_flags(
    wikitext: &str,
    includes: &[IncludeRef<'_>],
    _depth: usize,
    raw_zone: bool,
) -> Vec<bool> {
    if raw_zone {
        return vec![true; includes.len()];
    }
    let enclosed_bodies = enclosed_iftags_ranges(wikitext);
    let Some(directive_ranges) = align_include_directive_ranges(wikitext, includes)
    else {
        return vec![false; includes.len()];
    };
    directive_ranges
        .iter()
        .map(|range| {
            enclosed_bodies
                .iter()
                .any(|body| range.start >= body.start && range.end <= body.end)
        })
        .collect()
}

#[derive(Debug)]
pub(super) struct CollectingIncluder<'a> {
    pub(super) includes: &'a mut Vec<IncludeRef<'static>>,
    pub(super) language: &'a str,
}

impl<'a, 't> Includer<'t> for CollectingIncluder<'a> {
    type Error = ExnError;

    fn include_pages(
        &mut self,
        includes: &[IncludeRef<'t>],
    ) -> Result<Vec<FetchedPage<'t>>> {
        self.includes.extend(includes.iter().map(own_include_ref));

        Ok(includes
            .iter()
            .map(|include| FetchedPage {
                page_ref: include.page_ref().clone(),
                content: Some(Cow::Borrowed("")),
            })
            .collect())
    }

    fn no_such_include(&mut self, page_ref: &PageRef) -> Result<Cow<'t, str>> {
        Ok(wikidot_no_such_include_replacement(page_ref, self.language))
    }
}

pub(super) fn include_error() -> ExnError {
    Error::new(
        "include expansion returned mismatched page references",
        ErrorType::Render,
    )
    .into()
}

fn own_include_ref(include: &IncludeRef<'_>) -> IncludeRef<'static> {
    let variables = include
        .variables()
        .iter()
        .map(|(key, value)| (Cow::Owned(key.to_string()), Cow::Owned(value.to_string())))
        .collect::<VariableMap<'static>>();
    let arguments = include
        .arguments()
        .iter()
        .map(|(key, value)| (Cow::Owned(key.to_string()), Cow::Owned(value.to_string())))
        .collect::<IncludeArguments<'static>>();

    IncludeRef::with_arguments(include.page_ref().clone(), variables, arguments)
        .with_spaced_empty_separator(include.has_spaced_empty_separator())
}

pub(in crate::services::render) fn has_include_opening_candidate(content: &str) -> bool {
    let bytes = content.as_bytes();
    let mut search = 0;
    while search + 1 < bytes.len() {
        let Some(offset) = bytes[search..].windows(2).position(|pair| pair == b"[[")
        else {
            return false;
        };
        let mut cursor = search + offset + 2;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes
            .get(cursor..cursor.saturating_add(b"include".len()))
            .is_some_and(|name| name.eq_ignore_ascii_case(b"include"))
        {
            return true;
        }
        search = cursor.max(search + offset + 2);
    }
    false
}

pub(super) fn site_matches_wikidot_slug(site: &SiteModel, site_slug: &str) -> bool {
    if site.slug.eq_ignore_ascii_case(site_slug) {
        return true;
    }

    let Some(preferred_domain) = site.preferred_domain.as_deref() else {
        return false;
    };

    preferred_domain_matches_wikidot_slug(preferred_domain, site_slug)
}

fn site_accepts_wikidot_local_asset_slug(site: &SiteModel, site_slug: &str) -> bool {
    site_matches_wikidot_slug(site, site_slug)
        || corpus_site_slug_matches_wikidot_slug(site, site_slug)
        || translated_scp_site_uses_scp_wiki_source_assets(site, site_slug)
}

fn localized_files_url(config: &Config, site_slug: &str, path: &str) -> String {
    format!(
        "https://{}{}",
        DomainService::get_files_authority(config, site_slug),
        path,
    )
}

fn site_accepts_cross_site_wdfiles_local_file(
    site: &SiteModel,
    host: &str,
    path: &str,
) -> bool {
    if !path.starts_with("/local--files/") {
        return false;
    }

    if is_wikidot_www_host(host) {
        return false;
    }

    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host.ends_with(".wdfiles.com") && site_is_wikidot_local_asset_mirror(site)
}

fn local_lab_has_reserved_scp_asset_mirror(config: &Config, site_slug: &str) -> bool {
    config
        .files_domain_no_dot
        .to_ascii_lowercase()
        .ends_with(".localhost")
        && matches!(
            site_slug.to_ascii_lowercase().as_str(),
            "scp-wiki"
                | "scp-jp"
                | "scpko"
                | "scp-wiki-cn"
                | "etinjat"
                | "evernight-aquarium"
                | "scp-int"
        )
}

pub(super) fn site_is_wikidot_local_asset_mirror(site: &SiteModel) -> bool {
    site.from_wikidot
        || site.slug.eq_ignore_ascii_case("scp-wiki")
        || site
            .preferred_domain
            .as_deref()
            .and_then(preferred_domain_wikidot_slug)
            .is_some()
}

fn corpus_site_slug_matches_wikidot_slug(site: &SiteModel, site_slug: &str) -> bool {
    if !site.from_wikidot {
        return false;
    }

    let site_slug = site_slug.to_ascii_lowercase();
    let slug = site.slug.to_ascii_lowercase();
    let Some(remainder) = slug.strip_prefix(&format!("{site_slug}-")) else {
        return false;
    };

    remainder == "corpus"
        || remainder.starts_with("corpus-")
        || remainder.contains("-corpus-")
}

fn translated_scp_site_uses_scp_wiki_source_assets(
    site: &SiteModel,
    site_slug: &str,
) -> bool {
    if !site_slug.eq_ignore_ascii_case("scp-wiki")
        || site.locale.eq_ignore_ascii_case("en")
    {
        return false;
    }

    let Some(preferred_domain) = site.preferred_domain.as_deref() else {
        return false;
    };
    let Some(preferred_slug) = preferred_domain_wikidot_slug(preferred_domain) else {
        return false;
    };

    !preferred_slug.eq_ignore_ascii_case("scp-wiki") && preferred_slug.starts_with("scp")
}

fn preferred_domain_matches_wikidot_slug(
    preferred_domain: &str,
    site_slug: &str,
) -> bool {
    let Some(host) = preferred_domain_host(preferred_domain) else {
        return false;
    };

    if host.eq_ignore_ascii_case(site_slug) {
        return true;
    }

    let Some(wikidot_slug) = host.strip_suffix(".wikidot.com") else {
        return false;
    };

    wikidot_slug.eq_ignore_ascii_case(site_slug)
}

#[cfg(test)]
mod tests;
