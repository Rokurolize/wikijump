/*
 * services/render/mod.rs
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

pub use deepwell_render::accessibility;
mod ahead;
mod ascii_search;
mod authorized_page_selector;
pub use deepwell_render::backend_date;
mod backlinks;
pub use deepwell_render::block_alignment;
mod categories;
mod child_pages;
mod collapse_all;
mod compat;
pub(crate) mod compiled_styles;
pub mod component_system;
pub use deepwell_render::component_usage;
mod corpus;
mod count_pages_recognition;
pub use deepwell_render::cross_origin_images;
mod cross_site_files;
mod date_defaults;
pub(crate) use deepwell_render::diagnostics;
pub use deepwell_render::dynamic_font;
pub mod embed_settings;
pub mod embedded_html_iframe;
pub use deepwell_render::explicit_syntax;
mod figure_elements;
mod file_modules;
mod footnote_refs;
mod forum_comments;
mod forum_front;
mod forum_mini;
mod forum_modules;
pub(crate) use self::forum_modules::canonical_forum_post_path;
mod forum_read_routes;
pub use deepwell_render::forum_reverse_renderer;
mod forum_visibility;
pub mod forum_wrapping;
pub use deepwell_render::ftml_apm;
pub use deepwell_render::ftml_ast_testing;
pub mod ftml_containers;
pub use deepwell_render::ftml_css;
pub use deepwell_render::ftml_remote_handle;
#[cfg(test)]
mod forum_test_support;
mod ftml_render;
pub mod ftml_schema;
mod ftml_user_info;
pub(crate) use self::ftml_user_info::IdentityIndex;
mod generator;
pub use deepwell_render::html_hygiene;
pub(crate) use deepwell_render::html_text;
pub mod ifcontext;
mod iflocked;
mod iftags;
pub(crate) use deepwell_render::include_attachment_owners;
mod include_comment_branches;
pub use deepwell_render::include_mode;
mod include_resolution;
mod include_variable_iftags;
mod include_variables;
pub use deepwell_render::incremental_parser;
mod interwiki;
mod legacy_actions;
mod link_modules;
pub use deepwell_render::link_policy;
pub mod lint;
mod list_pages;
mod list_revisions;
mod list_threads;
pub(crate) use deepwell_render::literal_regions;
mod mail_form_module;
pub use deepwell_render::markdown_renderer;
mod membership_actions;
mod metacomponent;
pub(crate) use deepwell_render::module_arguments;
mod module_tokens;
mod native_list_context;
mod new_page_module;
mod next_previous_page;
mod overrides_module;
pub mod page_context;
mod page_template_variables;
pub(crate) use self::page_template_variables::load_page_template_snapshot;
mod page_graph;
mod page_preview;
mod page_tree;
mod pages;
mod pages_by_tag;
pub mod parse_warnings;
pub mod parser_settings;
pub(crate) use deepwell_render::percent_encoding;
mod preview_module;
pub mod primary_image;
mod rate_actions;
mod rate_module;
pub mod reading_time;
pub use deepwell_render::regex_catalog;
pub(crate) use deepwell_render::render_budget;
pub(crate) mod render_dependency;
mod render_options;
pub use deepwell_render::render_substitutions;
mod replay;
mod resource_handle;
pub use deepwell_render::rich_preview_image;
pub use deepwell_render::rufoundation_compat;
mod runtime;
mod runtime_modules;
mod runtime_page_queries;
pub use deepwell_render::scss;
mod search_feed;
pub use deepwell_render::semantic_buttons;
mod service;
pub(crate) use self::service::NavSyntaxCache;
mod site_changes;
mod site_changes_feed;
mod site_utility_modules;
mod sitemap;
#[cfg(test)]
mod test_support;
pub use deepwell_render::source_map;
mod stored_body_eligibility;
mod structs;
pub mod stylesheet_links;
pub mod svg_block;
pub mod timer_module;
pub mod title_block;
pub(crate) mod transaction;
pub use deepwell_render::unicode_identifiers;
mod unified_conditionals;
mod url_arguments;
mod url_data;
mod user_directory;
pub mod user_module_ids;
pub use deepwell_render::uwuify;
pub use deepwell_render::whitespace_renderer;
mod wikidot_hosts;
pub(crate) use deepwell_render::wikidot_user_resources;

pub(crate) use self::ahead::RenderAheadSettings;
pub use self::ahead::{RenderAheadPromotion, RenderAheadService, RenderAheadSummary};
pub(crate) use self::authorized_page_selector::AuthorizedPageSelector;
pub use self::block_alignment::{
    AcceptedAlignments, BlockAlignment, BlockAlignmentError, BlockRuleAlignmentSpec,
    IMAGE_BLOCK_ALIGNMENT_SPEC, ParsedBlockHead, TOC_BLOCK_ALIGNMENT_SPEC,
    parse_block_head_with_alignment, split_alignment_prefix,
};
pub use self::component_system::{
    ComponentDefinition, ComponentParamSpec, ComponentParamType,
    parse_component_definition, render_component_definition,
};
pub use self::component_usage::{
    ComponentArgument, ComponentUsageInfo, extract_component_usage,
};
pub(crate) use self::corpus::{
    CorpusRenderFinalizerService, CorpusRenderInventoryService, RenderFinalizerSettings,
    RenderInventorySettings,
};
pub(crate) use self::diagnostics::{
    CORPUS_RENDER_BUDGET_US, CORPUS_RENDER_DIMENSIONS, CorpusRenderScope,
    CorpusRenderStage, CorpusRenderTrace, CorpusRenderTraceSnapshot, StageGuard,
    is_corpus_render_timing,
};
pub use self::embed_settings::{EmbedSourceRule, EmbedSourceSettings};
pub use self::embedded_html_iframe::{
    EMBEDDED_HTML_IFRAME_SANDBOX, embedded_html_iframe_id, render_embedded_html_iframe,
};
pub use self::forum_read_routes::{
    WikidotForumFeedItem, WikidotForumFeedKind, WikidotForumFeedOutput,
    WikidotForumFeedScope, WikidotForumModuleRequest, WikidotForumModuleResponse,
};
pub use self::forum_reverse_renderer::{
    ReverseRenderError, ReverseRenderOptions, reverse_render_forum_html,
};
pub use self::ftml_apm::{
    FtmlApmMetricsSnapshot, FtmlApmRecorder, FtmlApmSpan, HandleCallType,
    RecordedApmSpan, RenderCallType, RuleHitCounter,
};
pub use self::ftml_ast_testing::{
    AstAssertion, FtmlTestCase, FtmlTestOutcome, HtmlAssertion, parse_multiline_fixture,
    run_ftml_test_case,
};
pub use self::ftml_containers::{
    HiddenContainerTag, expand_hide_shorthand_blocks, normalize_hidden_invisible_html,
    recommended_hidden_container_tag, render_fallback_span,
    wrap_fallback_output_for_wikijump,
};
pub use self::ftml_css::{
    FTML_STANDARD_CLASSES, FTML_STANDARD_CSS, ftml_standard_css, is_standard_ftml_class,
};
pub use self::ftml_remote_handle::{
    FtmlRemoteHandle, NoopRemoteHandle, PostedCodeArtifact, RemotePageMetadata,
    SnapshotRemoteHandle,
};
pub use self::ftml_schema::{
    FTML_JSON_SCHEMA_DIALECT, FTML_JSON_SCHEMA_ID, ftml_json_schema,
    ftml_json_schema_string,
};
#[cfg(test)]
pub(crate) use self::generator::COMPILED_GENERATOR;
pub use self::generator::DEEPWELL_RENDERER_EPOCH;
pub(crate) use self::generator::compiled_generator_is_current;
pub use self::ifcontext::{
    RenderContextKind, ifcontext_conditions_match, resolve_ifcontext_blocks,
    wikitext_has_executable_ifcontext,
};
pub use self::include_mode::IncludeMode;
pub(crate) use self::include_resolution::{
    has_include_from_other_site, may_compose_pinned_includes,
};
pub use self::incremental_parser::{
    IncrementalParseStats, IncrementalWikitextParser, TextEdit, partition_wikitext_chunks,
};
pub use self::legacy_actions::{
    LegacyActionDescriptor, LegacyActionRegistry, LegacyBrowserAction,
};
pub use self::lint::{ContentLintDiagnostic, LintCode, LintSeverity, lint_wikitext};
pub use self::list_pages::user_vote::{
    ListPagesUserVoteFilter, UserVoteComparison, format_list_pages_user_vote_placeholder,
    parse_list_pages_user_vote_filter,
};
pub(crate) use self::literal_regions::LiteralRegionIndex;
pub(crate) use self::mail_form_module::find_mail_form_definition;
pub(crate) use self::mail_form_module::{
    MailFormDefinition, mail_form_error_message, validate_mail_form_submission,
};
pub use self::markdown_renderer::{
    MarkdownFlavor, MarkdownRenderOptions, MarkdownRenderer, render_tree_to_markdown,
    render_wikitext_to_markdown,
};
pub use self::membership_actions::{MembershipActionKind, MembershipActionRegistry};
pub(crate) use self::overrides_module::extract_metadata_override_modules;
pub use self::page_context::PageContextSnapshot;
pub use self::parse_warnings::{
    ParseWarning, ParseWarningKind, ParseWarningSeverity, WarningRange,
    collect_parse_warnings, convert_parse_errors_to_warnings,
    detect_unused_block_arguments, expand_warning_span,
};
pub use self::parser_settings::ParserBridgeSettings;
pub use self::preview_module::extract_preview_module_html;
pub(crate) use self::preview_module::extract_preview_module_metadata;
pub use self::rate_actions::{
    RateActionPolicy, RateActionRegistry, RateBrowserAction, RateBrowserActionRegistry,
};
pub use self::rate_module::format_score_value_with_easter_egg;
pub(crate) use self::rate_module::{
    render_disabled_rate_module, replace_rate_modules_with_disabled,
};
pub use self::reading_time::{ArticleLengthEstimate, estimate_article_length};
pub(crate) use self::render_budget::SharedRenderCostBudget;
pub use self::render_dependency::{
    RenderDependencyClass, RenderDependencyClasses,
    classify_anonymous_render_dependencies, classify_render_dependencies,
};
pub use self::render_substitutions::{
    RenderSubstitutionConfig, apply_render_time_substitutions,
    apply_render_time_substitutions_with_config,
};
pub(crate) use self::replay::{
    RenderReplayService, RenderReplaySettings, run_worker_action,
};
pub use self::rufoundation_compat::{
    assign_unique_block_ids, evaluate_ifexpr, protect_code_typography_guillemets,
    render_rufoundation_form_blocks, resolve_rufoundation_ifexpr_blocks,
};
pub(crate) use self::runtime_modules::{
    apply_theme_previewer, has_theme_previewer_no_ui,
};
pub(crate) use self::runtime_page_queries::CascadePageQueryCache;
pub use self::runtime_page_queries::{ViewablePageRef, view_decisions_for_scanned_pages};
pub use self::service::RenderService;
pub(crate) use self::service::localized_runtime_module_label;
#[cfg(test)]
pub(crate) use self::service::wikidot_site;
pub(crate) use self::service::{
    CorpusReplayExpandedWikitext, CorpusReplayPreparationStage,
};
pub use self::site_changes::{
    WikidotSiteChangesFilter, WikidotSiteChangesModuleRequest,
    WikidotSiteChangesModuleResponse,
};
pub use self::site_changes_feed::{
    SITE_CHANGES_FEED_ITEM_LIMIT, WikidotSiteChangesFeedItem,
    WikidotSiteChangesFeedOutput, wikidot_site_changes_change_type,
};
pub(crate) use self::site_utility_modules::{
    render_manage_site_page_html, wikitext_has_manage_site_page_takeover,
};
pub use self::sitemap::{
    AnonymousViewer, SITEMAP_ENTRIES_PER_SHARD, WikidotSitemapEntry, WikidotSitemapOutput,
};
pub use self::source_map::{
    SourceMapOptions, SourcePosition, byte_offset_to_source_position,
    collect_source_block_positions, inject_source_map_attributes,
    render_html_with_source_map,
};
pub(crate) use self::stored_body_eligibility::StoredBodyEligibilityInput;
pub use self::structs::{
    RenderOutput, RenderPageOutput, WikidotListPagesFeedInput, WikidotListPagesFeedItem,
    WikidotListPagesFeedOutput,
};
pub use self::stylesheet_links::{PageStylesheetLink, validate_stylesheet_href};
pub use self::title_block::body_has_inline_title_block;
pub use self::unicode_identifiers::{
    UnicodeToken, UnicodeTokenKind, extract_unicode_identifiers,
    is_unicode_identifier_continue, is_unicode_identifier_start,
    tokenize_with_unicode_identifiers,
};
pub use self::url_arguments::{
    UrlArgumentPair, UrlArguments, wikitext_has_visibility_sensitive_module,
    wikitext_may_compose_visibility_sensitive_module, wikitext_reads_url_arguments,
    wikitext_requires_runtime_render,
};
pub use self::user_directory::WikidotMembersListModuleResponse;
pub use self::whitespace_renderer::{WhitespaceRenderer, render_whitespace};

pub fn decode_compiled_styles(input: &str) -> serde_json::Result<Vec<String>> {
    compiled_styles::decode(input).map(|compiled| compiled.styles)
}

#[derive(Debug)]
pub struct RenderRuntimeActionOutput {
    pub body: serde_json::Value,
    pub success: bool,
    serialized_body: String,
}

impl RenderRuntimeActionOutput {
    pub fn serialized_body(&self) -> &str {
        &self.serialized_body
    }

    fn new<T: serde::Serialize>(
        summary: T,
        success: bool,
        message: &'static str,
    ) -> crate::error::prelude::Result<Self> {
        use crate::error::prelude::{Error, ErrorType, ResultExt};

        let make_error = || Error::new(message, ErrorType::Render);
        let serialized_body = serde_json::to_string(&summary).or_raise(make_error)?;
        let body = serde_json::from_str(&serialized_body).or_raise(make_error)?;
        Ok(Self {
            body,
            success,
            serialized_body,
        })
    }
}

pub async fn promote_render_ahead_output(
    state: &crate::runtime::ServerState,
    page_ids: Option<&[i64]>,
) -> crate::error::prelude::Result<RenderAheadPromotion> {
    RenderAheadService::promote(state, page_ids).await
}

#[derive(Debug)]
pub struct RenderAheadRuntimeAction {
    settings: RenderAheadSettings,
}

impl RenderAheadRuntimeAction {
    pub fn from_env() -> crate::error::prelude::Result<Self> {
        Ok(Self {
            settings: RenderAheadSettings::from_env()?,
        })
    }

    pub fn from_getter(
        get_setting: impl FnMut(&str) -> Option<String>,
    ) -> crate::error::prelude::Result<Self> {
        Ok(Self {
            settings: RenderAheadSettings::from_getter(get_setting)?,
        })
    }

    pub async fn run(
        self,
        state: &crate::runtime::ServerState,
    ) -> crate::error::prelude::Result<RenderRuntimeActionOutput> {
        let summary = RenderAheadService::run(state, self.settings).await?;
        RenderRuntimeActionOutput::new(
            summary,
            true,
            "failed to serialize render-ahead summary",
        )
    }
}

#[derive(Debug)]
pub struct CorpusRenderFinalizerRuntimeAction {
    settings: RenderFinalizerSettings,
}

impl CorpusRenderFinalizerRuntimeAction {
    pub fn from_env() -> crate::error::prelude::Result<Self> {
        Ok(Self {
            settings: RenderFinalizerSettings::from_env()?,
        })
    }

    pub fn from_getter(
        get_setting: impl FnMut(&str) -> Option<String>,
    ) -> crate::error::prelude::Result<Self> {
        Ok(Self {
            settings: RenderFinalizerSettings::from_getter(get_setting)?,
        })
    }

    pub async fn run(
        self,
        state: &crate::runtime::ServerState,
    ) -> crate::error::prelude::Result<RenderRuntimeActionOutput> {
        let summary = CorpusRenderFinalizerService::run(state, self.settings).await?;
        RenderRuntimeActionOutput::new(
            summary,
            true,
            "failed to serialize render-finalize summary",
        )
    }
}

#[derive(Debug)]
pub struct CorpusRenderInventoryRuntimeAction {
    settings: RenderInventorySettings,
}

impl CorpusRenderInventoryRuntimeAction {
    pub fn from_env() -> crate::error::prelude::Result<Self> {
        Ok(Self {
            settings: RenderInventorySettings::from_env()?,
        })
    }

    pub async fn run(
        self,
        state: &crate::runtime::ServerState,
    ) -> crate::error::prelude::Result<RenderRuntimeActionOutput> {
        let summary = CorpusRenderInventoryService::run(state, self.settings).await?;
        let success = summary.passed();
        RenderRuntimeActionOutput::new(
            summary,
            success,
            "failed to serialize render-inventory summary",
        )
    }
}

#[derive(Debug)]
pub struct RenderReplayRuntimeAction {
    settings: RenderReplaySettings,
}

impl RenderReplayRuntimeAction {
    pub fn from_env() -> crate::error::prelude::Result<Self> {
        Ok(Self {
            settings: RenderReplaySettings::from_env()?,
        })
    }

    pub async fn run(
        self,
        state: &crate::runtime::ServerState,
    ) -> crate::error::prelude::Result<RenderRuntimeActionOutput> {
        let summary = RenderReplayService::run(state, self.settings).await?;
        let success = summary.gate_passed();
        RenderRuntimeActionOutput::new(
            summary,
            success,
            "failed to serialize render-replay summary",
        )
    }
}

pub fn run_render_replay_worker_action() -> i32 {
    run_worker_action()
}

#[cfg(test)]
mod literal_regions_scanner_tests {
    use super::list_pages::scanner::find_list_pages_module_matches;

    #[test]
    fn projected_comment_list_pages_module_remains_visible() {
        let comment_repro = r#"[`--x' [[module ListPages name="live"]]X[[/module]] --]"#;
        let modules = find_list_pages_module_matches(comment_repro);
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].head, r#"name="live""#);
    }

    #[test]
    fn projected_ellipsis_ownership_controls_raw_literal_visibility() {
        for source in [
            r#"a@b...@@ [[module ListPages name="hidden"]]x[[/module]] @@"#,
            r#"a@b...@< [[module ListPages name="hidden"]]x[[/module]] >@"#,
            r#"a@b.c. . .@@ [[module ListPages name="visible"]]x[[/module]] @@"#,
            r#"a@b.c. . .@< [[module ListPages name="visible"]]x[[/module]] >@"#,
        ] {
            assert!(
                find_list_pages_module_matches(source).is_empty(),
                "{source:?}"
            );
        }
    }

    #[test]
    fn projected_quote_replacements_hide_only_directly_surviving_candidates() {
        for source in [
            r#"[[span title='before `x' [[module ListPages name="hidden"]]x[[/module]] after']]"#,
            r#"[[span title='before ``x\'' [[module ListPages name="hidden"]]x[[/module]] after']]"#,
            r#"[[span title='before ,,x\'' [[module ListPages name="hidden"]]x[[/module]] after']]"#,
            r#"[[span `x' [[module ListPages name="visible"]]x[[/module]] after']]"#,
            r#"[[span ``x\'' [[module ListPages name="visible"]]x[[/module]] after']]"#,
            r#"[[span ,,x\'' [[module ListPages name="visible"]]x[[/module]] after']]"#,
        ] {
            assert!(
                find_list_pages_module_matches(source).is_empty(),
                "{source:?}"
            );
        }
    }
}
