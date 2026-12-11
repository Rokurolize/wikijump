/*
 * services/render/service/tests.rs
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

use super::super::compat::WikidotCompatibilityFallbackDecision;
use super::super::compat::text_fragments::COMPAT_TEXT_MARKER_PREFIX;
use super::super::iftags::wikidot_tag_conditions_match;
use super::super::list_pages::content_sections::wikidot_content_section;
use super::super::list_pages::scanner::{
    find_list_pages_module_matches, first_list_pages_module_opening_candidate,
    has_count_pages_module_opening_candidate, has_list_pages_module_opening_candidate,
};
use super::super::list_pages::template::ListPagesTemplatePlan;
use super::super::list_pages::{
    AJAX_MODULE_LITERAL_MARKER_PREFIX, ListPagesBatchDisplayRequirements,
    ListPagesExpansionBudget, ListPagesOffsetOrigin, ListPagesPagerArgs,
    ListPagesPagerRoute, ListPagesParentDisplay, ListPagesRuntimeDisplay,
    ListPagesSnapshotDisplay, ListPagesSubstitutionContext, WikidotUserDisplay,
    advance_literal_cursor_and_check_count_pages_capture_containment,
    build_wikidot_list_pages_module_request, build_wikidot_list_pages_module_source,
    count_pages_exact_count_render_diagnostics, count_pages_required_tag_batch_result,
    count_pages_required_tag_batch_selector, count_pages_should_remain_literal,
    count_pages_unbounded_all_category_shape, current_page_info_list_pages_row,
    exact_name_list_pages_batch_key, format_list_pages_created_at,
    list_pages_author_cache_key, list_pages_body_is_no_visible_tracking_markup,
    list_pages_body_uses_content_variable, list_pages_body_variables_supported,
    list_pages_content_query_target, list_pages_feed_info_html,
    list_pages_has_unsupported_page_type_selector,
    list_pages_has_unsupported_parent_selector, list_pages_parent_fullname,
    list_pages_row_scan_target, list_pages_tag_link_href,
    page_query_cap_requires_original_module, parse_list_pages_arguments,
    parse_list_pages_arguments_with_url, parse_list_pages_date_selector,
    push_list_pages_pager, register_generated_list_pages_html, render_list_pages_tags,
    repair_list_pages_block_boundaries, requested_page_info_score,
    should_render_current_page_list_pages_row, substitute_count_pages_variables,
    substitute_list_pages_variables, substitute_list_pages_variables_with_fragments,
    unsupported_list_pages_replacement, url_offset_list_pages_content_bytes,
};
use super::super::literal_regions::ListPagesSourceProjection;
use super::super::new_page_module::{NewPageTemplateRendering, render_new_page_module};
use super::super::render_options::RenderLifecycle;
use super::super::runtime_page_queries::{
    CountPagesSample, count_pages_sample_from_raw_scan, random_page_query_scan_limit,
    render_page_query_batch_limit, render_page_query_uses_single_scan,
};
use super::{
    AttachmentOwner, AttachmentProvenanceRegistry, AttachmentVariableOwners,
    COUNTPAGES_MODULE_REGEX, CodeBlock, CollectingIncluder, CompatHtmlFragments,
    CompatTextFragments, CorpusReplayExpandedWikitext, CorpusReplayPreparationStage,
    CountPagesRequiredTagBatchResult, IncludeExpansionContext, IncludeSourceCache,
    LiteralRegionIndex, MAX_FTML_COMPAT_DENSE_PARSE_SCORE, MAX_FTML_COMPAT_PARSE_BYTES,
    MAX_LISTPAGES_CONTENT_MODULES_PER_RENDER, MAX_LISTPAGES_CONTENT_ROWS_PER_RENDER,
    MAX_LISTPAGES_RENDER_SCAN_ROWS, MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS,
    MIN_LARGE_FTML_COMPAT_PARSE_BYTES, MIN_URL_OFFSET_LISTPAGES_CONTENT_BYTES,
    MIN_URL_OFFSET_LISTPAGES_RENDER_TIMEOUT_SECS, PreparedIncluder,
    ProtectedWikidotColorSpans, RenderContext, RenderProtectionBundle, RenderService,
    WIKIDOT_COLOR_SPAN_SENTINEL_PREFIX, WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX,
    WIKIDOT_COMPAT_LINK_SENTINEL_PREFIX, WIKIDOT_INLINE_HTML_SENTINEL_PREFIX,
    WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX, WikidotCompatLinkTitleMap,
    extract_css_modules as extract_css_modules_with_registry, find_balanced_ul_end,
    has_include_opening_candidate, include_error, members_compat_html_fixture,
    native_list_page_link_default_label, parse_wikidot_compat_color_descriptor,
    protect_forwarded_attachment_variables, render_clone_module,
    render_list_pages_numbered_rows_with_titles, render_list_pages_table_rows,
    render_native_list_inline_wikidot_spans, render_native_list_page_link,
    wikidot_no_such_include_replacement,
};
use crate::config::Config;
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType};
use crate::models::site::Model as SiteModel;
use crate::services::PageExistenceSnapshot;
use crate::services::page_query::{
    ComparisonOperation, DataFormSelector, DateSelector, DateTimeResolution,
    FoundPageFields, FoundPageRow, FoundPages, MAX_PAGE_QUERY_SCORE_SELECTORS,
    OrderBySelector, OrderProperty, PageQueryResultMetadata,
    parse_static_wikidot_data_form_values, static_wikidot_data_form_matches,
};
use crate::services::render::rate_module::render_read_only_rate_module;
use crate::services::render::render_budget::RenderCostBudget;
use crate::services::render::runtime::AuthorizedIncludeSource;
use crate::services::render::runtime_modules::RateModuleContext;
use crate::services::render::{UrlArgumentPair, UrlArguments};
use crate::services::settings::PageRatingType;
use crate::types::{AccessPolicy, License, PageId};
use crate::utils::{locale_for_ftml, now};
use ftml::data::PageRef;
use ftml::includes::IncludeRef;
use ftml::layout::Layout;
use ftml::render::{Render, html::HtmlRender};
use ftml::settings::{WikitextMode, WikitextSettings};
use ftml::tree::VariableMap;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::time::Duration;

mod alignment;
mod fallback;
mod includes;
mod list_pages;
mod markup_compat;
mod postprocess;

#[test]
#[should_panic(expected = "render protection bundle dropped before restoration")]
fn dropping_prepared_wikitext_without_restoration_is_rejected() {
    let source = "plain source";
    let page_info = fallback_test_page_info("guard", "Guard");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let prepared = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikitext: source.to_owned(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
            wikidot_compat_html: CompatHtmlFragments::new(source),
            wikidot_compat_text: CompatTextFragments::new(source),
        },
        &page_info,
        &settings,
    );
    drop(prepared);
}

fn fallback_test_page_info(
    page: &'static str,
    title: &'static str,
) -> ftml::data::PageInfo<'static> {
    ftml::data::PageInfo {
        page: Cow::Borrowed(page),
        category: None,
        site: Cow::Borrowed("scp-wiki"),
        title: Cow::Borrowed(title),
        alt_title: None,
        score: ftml::data::ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    }
}

#[test]
fn scp9506_full_seed_survives_the_ftml_wikidot_pipeline() {
    let mut source = include_str!("../../../../seeder/scp-9506.ftml").to_owned();
    assert!(
        source.contains("San José Public Library"),
        "the full-page canary must retain the multibyte quoted-line witness"
    );

    let page_info = fallback_test_page_info("scp-9506", "National Fog Safety Initiative");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    ftml::preprocess_for_layout(&mut source, settings.layout);
    let tokens = ftml::tokenize(&source);
    let (tree, _errors) = ftml::parse(&tokens, &page_info, &settings).into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(
        rendered.contains("San José Public Library"),
        "the full page must reach HTML rendering without losing the multibyte canary"
    );
}

fn prepare_test_wikidot_conditionals(
    wikitext: &mut String,
    page_info: &ftml::data::PageInfo<'_>,
) {
    let mut preserved = CompatTextFragments::new(wikitext);
    RenderService::prepare_wikidot_conditionals_for_include_expansion(
        wikitext,
        page_info,
        &mut preserved,
    );
    *wikitext = preserved.restore(wikitext);
}

fn prepare_test_wikidot_conditionals_before_include_expansion(
    wikitext: &mut String,
    page_info: &ftml::data::PageInfo<'_>,
) {
    let mut preserved = CompatTextFragments::new(wikitext);
    RenderService::prepare_wikidot_conditionals_before_include_expansion(
        wikitext,
        page_info,
        &mut preserved,
        0,
    );
    *wikitext = preserved.restore(wikitext);
}

fn resolve_test_wikidot_iftags(
    wikitext: &mut String,
    page_info: &ftml::data::PageInfo<'_>,
) {
    let mut preserved = CompatTextFragments::new(wikitext);
    RenderService::resolve_wikidot_iftags(wikitext, page_info, &mut preserved);
    *wikitext = preserved.restore(wikitext);
}

#[test]
fn page_info_full_slug_uses_render_target_category() {
    let default = fallback_test_page_info("restored", "Restored");
    assert_eq!(RenderService::page_info_full_slug(&default), "restored");

    let mut categorized = fallback_test_page_info("restored", "Restored");
    categorized.category = Some(Cow::Borrowed("archive"));
    assert_eq!(
        RenderService::page_info_full_slug(&categorized),
        "archive:restored",
    );

    let mut explicit_default = fallback_test_page_info("restored", "Restored");
    explicit_default.category = Some(Cow::Borrowed("_default"));
    assert_eq!(
        RenderService::page_info_full_slug(&explicit_default),
        "restored",
    );
}

fn render_wikidot_page_body_after_compat_restore(wikitext: &str) -> String {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = wikitext.to_owned();
    let fragments =
        RenderService::protect_generated_wikidot_compat_html(&mut wikitext, &settings);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    RenderService::restore_protected_generated_wikidot_compat_html(rendered, &fragments)
}

fn render_saved_wikidot_page_body(page: &'static str, wikitext: &str) -> String {
    let page_info = fallback_test_page_info(page, page);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = wikitext.to_owned();
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    HtmlRender.render(&tree, &page_info, &settings).body
}

#[test]
fn saved_page_bare_attachment_images_follow_wikidot_file_type_default() {
    for (page, source, original) in [
        (
            "scp-9506",
            r#"[[image NFSI.png class="crom-thumbnail" style="display: none"]]"#,
            "/local--files/scp-9506/NFSI.png",
        ),
        (
            "1-hachiro",
            "[[=image Hachiro.png]]",
            "/local--files/1-hachiro/Hachiro.png",
        ),
        (
            "12-aromantic-abatement",
            "[[f>image AAG.png]]",
            "/local--files/12-aromantic-abatement/AAG.png",
        ),
    ] {
        let html = render_saved_wikidot_page_body(page, source);
        assert!(
            html.contains(&format!(r#"<img src="{original}""#)),
            "{html}"
        );
        assert!(!html.contains("local--resized-images"), "{html}");
        assert!(!html.contains("<a "), "{html}");
    }

    let html = render_saved_wikidot_page_body("scp-4875", "[[image ATACAMA.jpeg]]");
    assert_eq!(
        html,
        concat!(
            r#"<a href="/local--files/scp-4875/ATACAMA.jpeg">"#,
            r#"<img src="/local--resized-images/scp-4875/ATACAMA.jpeg/medium.jpg" alt="ATACAMA.jpeg" class="image">"#,
            "</a>",
        ),
    );
}

fn render_trusted_wikidot_block_html(html: String) -> String {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new("");
    let mut wikitext = fragments.push_block_html(html);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, errors) = result.into();
    assert!(errors.is_empty(), "{errors:#?}");
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    fragments.restore(&rendered)
}

fn render_wikidot_conditionals_with_tags(wikitext: &str, tags: &[&str]) -> String {
    let page_info = ftml::data::PageInfo {
        tags: tags
            .iter()
            .map(|tag| Cow::Owned((*tag).to_owned()))
            .collect(),
        ..fallback_test_page_info("conditional", "Conditional")
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(wikitext),
            wikidot_compat_text: CompatTextFragments::new(wikitext),
            wikitext: wikitext.to_owned(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{wikitext:?}: {errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    inner
        .protection
        .restore(|protection| protection.compat_text().restore(&html))
}

#[test]
fn compatibility_protection_preserves_ftml_lexical_ownership() {
    for (source, expected) in [
        ("##|A##", "<p>##|A##</p>"),
        ("##red|A", "<p>##red|A</p>"),
        (
            "##url(javascript:alert(1))|A##",
            "<p>##url(javascript:alert(1))|A##</p>",
        ),
        ("{{$x}}", "<p><tt>$x</tt></p>"),
    ] {
        assert_eq!(
            render_wikidot_conditionals_with_tags(source, &[]),
            expected,
            "{source:?}",
        );
    }
}

fn render_wikidot_page_body_with_compat_restore(wikitext: &str) -> String {
    let page_info = fallback_test_page_info("nav:top", "Top Bar");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut source = wikitext.to_owned();
    RenderService::trim_wikidot_document_leading_whitespace(&mut source);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&source),
            wikidot_compat_text: CompatTextFragments::new(&source),
            wikitext: source,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, _errors) = ftml::parse(&tokens, &page_info, &settings).into();
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    let html = inner
        .protection
        .restore(|protection| protection.compat_text().restore(&html));
    RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
        &html,
        None,
        &Config::integration_testing(),
        true,
        &[],
    )
}

fn render_wikidot_page_body_with_link_titles(
    wikitext: &str,
    link_titles: Option<&WikidotCompatLinkTitleMap>,
) -> String {
    let page_info = fallback_test_page_info("nav:top", "Top Bar");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut source = wikitext.to_owned();
    RenderService::trim_wikidot_document_leading_whitespace(&mut source);
    let outer = RenderService::prepare_outer_render_wikitext_with_link_titles(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&source),
            wikidot_compat_text: CompatTextFragments::new(&source),
            wikitext: source,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
        link_titles,
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, _errors) = ftml::parse(&tokens, &page_info, &settings).into();
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    let html = inner.protection.restore(|protection| {
        let body = protection.compat_html().restore(&html);
        let body = protection
            .compat_html()
            .restore_remaining_markers_as_text(&body);
        let body = RenderService::restore_protected_wikidot_color_spans(
            body,
            protection.color_spans(),
        );
        let body = RenderService::restore_protected_wikidot_inline_html(
            body,
            protection.inline_html(),
        );
        protection.compat_text().restore(&body)
    });
    RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
        &html,
        None,
        &Config::integration_testing(),
        true,
        &[],
    )
}

fn render_wikidot_trimmed_page_body(wikitext: &str) -> String {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut source = wikitext.to_owned();
    RenderService::trim_wikidot_document_leading_whitespace(&mut source);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&source),
            wikidot_compat_text: CompatTextFragments::new(&source),
            wikitext: source,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{wikitext:?}: {errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    inner
        .protection
        .restore(|protection| protection.compat_text().restore(&html))
}

#[test]
fn trims_the_leading_whitespace_of_a_page_source() {
    for (source, expected) in [
        (
            " * a\n * b\n\nz",
            "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul><p>z</p>",
        ),
        (
            "\n\n  \n * a\n * b\n\nz",
            "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul><p>z</p>",
        ),
        (
            "  + Heading\n\nz",
            "<h1 id=\"toc0\"><span>Heading</span></h1><p>z</p>",
        ),
        (
            " > quoted\n\nz",
            "<blockquote><p>quoted</p></blockquote><p>z</p>",
        ),
        ("   ----\n\nz", "<hr><p>z</p>"),
    ] {
        assert_eq!(
            render_wikidot_trimmed_page_body(source),
            expected,
            "{source:?}",
        );
    }
}

#[test]
fn keeps_indented_markers_after_content_literal() {
    assert_eq!(
        render_wikidot_trimmed_page_body("text\n * a\n * b\n\nz"),
        "<p>text<br />\n* a<br />\n* b</p><p>z</p>",
    );

    assert_eq!(
        render_wikidot_trimmed_page_body("[!-- c --]\n * a"),
        "<p>* a</p>",
    );
}

fn render_wikidot_fallback_after_generated_compat_restore(wikitext: &str) -> String {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = wikitext.to_owned();
    let fragments =
        RenderService::protect_generated_wikidot_compat_html(&mut wikitext, &settings);
    let rendered =
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(&wikitext);

    RenderService::restore_protected_generated_wikidot_compat_html(rendered, &fragments)
}

fn render_wikidot_css_after_extraction(
    wikitext: &str,
    fallback: bool,
) -> (String, Vec<String>) {
    let page_info = fallback_test_page_info("css", "CSS");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut protected = wikitext.to_owned();
    let styles = extract_wikidot_css_modules(&mut protected, &settings);
    let rendered = if fallback {
        RenderService::render_wikidot_compatibility_fallback_with_code_blocks(&protected)
    } else {
        ftml::preprocess_for_layout(&mut protected, settings.layout);
        let tokens = ftml::tokenize(&protected);
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        HtmlRender.render(&tree, &page_info, &settings).body
    };
    (rendered, styles)
}

fn extract_wikidot_css_modules(
    wikitext: &mut String,
    settings: &WikitextSettings,
) -> Vec<String> {
    let page_info = fallback_test_page_info("css", "CSS");
    let mut compat_html = CompatHtmlFragments::new(wikitext);
    extract_css_modules_with_registry(wikitext, &page_info, settings, &mut compat_html).0
}

#[test]
fn renders_nested_plain_parentheses_directly_through_ftml() {
    let rendered = render_wikidot_page_body_after_compat_restore("before (a (b)) after");

    assert!(rendered.contains("before (a (b)) after"));
}

#[test]
fn renders_large_dense_stray_bibcite_input_without_amplification() {
    let source = "))".repeat(MIN_LARGE_FTML_COMPAT_PARSE_BYTES / 2);
    let rendered = render_wikidot_page_body_after_compat_restore(&source);

    assert_eq!(source.len(), MIN_LARGE_FTML_COMPAT_PARSE_BYTES);
    assert!(rendered.contains(&source));
    assert!(rendered.len() <= source.len() + 64);
}

#[test]
fn preserves_valid_bibcite_after_removing_stray_closer_protection() {
    let rendered = render_wikidot_page_body_after_compat_restore(
        "[[bibliography]]\n: alpha : Entry\n[[/bibliography]]\n\
         ((bibcite alpha)) before (a (b)) after",
    );

    assert!(rendered.contains(r#"class="bibcite""#), "{rendered}");
    assert!(rendered.contains("before (a (b)) after"));
}

#[test]
fn preserves_unclosed_bibliography_after_footnote() {
    let rendered = render_wikidot_page_body_after_compat_restore(
        "A claim[[footnote]]with a note[[/footnote]].\n\n[[bibliography]]",
    );

    assert!(rendered.contains("<p>[[bibliography]]</p>"), "{rendered}");
    assert!(
        rendered.contains(r#"<div class="footnotes-footer">"#),
        "{rendered}"
    );
    assert!(
        !rendered.contains(r#"<div class="bibitems">"#),
        "{rendered}"
    );
}

#[test]
fn restores_wikidot_email_visibility() {
    let html = concat!(
        r#"<p><strong>Email:</strong> "#,
        r#"<span class="wiki-email" style="visibility: visible;">"#,
        r#"<a href="mailto:info@nfsi.gov">info@nfsi.gov</a></span><br /></p>"#,
    );

    assert_eq!(
        RenderService::restore_wikidot_email_obfuscation(html),
        concat!(
            r#"<p><strong>Email:</strong> "#,
            r#"<span class="wiki-email" style="visibility: visible;">"#,
            r#"<a href="mailto:info@nfsi.gov">info@nfsi.gov</a></span>"#,
            r#"<br /></p>"#,
        ),
    );
}

#[test]
fn include_preflight_requires_an_include_block_candidate() {
    assert!(has_include_opening_candidate("[[include component:thing]]"));
    assert!(has_include_opening_candidate(
        "[[  InClUdE component:thing]]"
    ));
    assert!(!has_include_opening_candidate("include component:thing"));
    assert!(!has_include_opening_candidate("[[module css]] .include {}"));
}

#[test]
fn renders_wikidot_read_only_rate_module_with_downvote() {
    let rendered = render_read_only_rate_module(
        ftml::data::ScoreValue::Integer(19),
        "en",
        PageRatingType::PlusMinus,
    );

    assert!(rendered.contains("<span class=\"rate-points\">rating:\u{00a0}"));
    assert!(rendered.contains(r#"<span class="number prw54353">+19</span>"#));
    assert!(rendered.contains(r#"<span class="rateup btn btn-default">"#));
    assert!(rendered.contains(r#"listeners.rate(event, 1)"#));
    assert!(rendered.contains(r#"</span><span class="rateup btn btn-default">"#));
    assert!(rendered.contains(r#"<span class="ratedown btn btn-default">"#));
    assert!(rendered.contains(r#"listeners.rate(event, -1)"#));
    assert!(rendered.contains(r#"</span><span class="ratedown btn btn-default">"#));
    assert!(rendered.contains(r#"title="I don't like it">–</a>"#));
    assert!(rendered.contains(r#"<span class="cancel btn btn-default">"#));
    assert!(rendered.contains(r#"listeners.cancelVote(event)"#));
    assert!(rendered.contains(r#"</span><span class="cancel btn btn-default">"#));
}

#[test]
fn renders_wikidot_plus_only_rate_module_without_downvote() {
    let rendered = render_read_only_rate_module(
        ftml::data::ScoreValue::Integer(0),
        "en",
        PageRatingType::Plus,
    );

    assert!(rendered.contains(r#"listeners.rate(event, 1)"#));
    assert!(!rendered.contains("ratedown"));
    assert!(!rendered.contains("rate(event, -1)"));
    assert!(rendered.contains(r#"listeners.cancelVote(event)"#));
}

#[test]
fn renders_japanese_wikidot_read_only_rate_module_labels() {
    let rendered = render_read_only_rate_module(
        ftml::data::ScoreValue::Integer(35),
        "ja",
        PageRatingType::PlusMinus,
    );

    assert!(rendered.contains("<span class=\"rate-points\">評価:\u{00a0}"));
    assert!(rendered.contains(r#"<span class="number prw54353">+35</span>"#));
    assert!(rendered.contains(r#"title="好き""#));
    assert!(rendered.contains(r#"title="好きじゃない""#));
    assert!(rendered.contains(r#"title="投票を取り消す""#));
}

#[test]
fn protects_wikidot_members_module_html_before_parsing() {
    let mut wikitext = members_compat_html_fixture("moderators");
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut wikitext,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert_eq!(fragments.len(), 1);
    assert!(wikitext.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
    let restored = RenderService::restore_protected_generated_wikidot_compat_html(
        wikitext, &fragments,
    );
    assert!(restored.contains(r#"<div id="ml-607935" data-group="moderators">"#));
    assert!(!restored.contains("data-wikijump-compat-members"));
}

#[test]
fn wikidot_compatibility_fallback_restores_generated_members_html_as_block() {
    let source = format!(
        concat!(
            "before\n",
            "[[div_ class=\"a-randomizer\"]]\n",
            "{}\n",
            "[[div class=\"dude\"]]\n",
            "[[/div]]\n",
            "[[/div]]\n",
            "after\n",
        ),
        members_compat_html_fixture("moderators"),
    );

    let rendered = render_wikidot_fallback_after_generated_compat_restore(&source);

    assert!(rendered.contains(
        r#"<div class="a-randomizer"><div id="ml-607935" data-group="moderators">"#
    ));
    assert!(rendered.contains("membership/MembersListModule"));
    assert!(rendered.contains(r#"<div class="dude"></div>"#));
    assert!(!rendered.contains(r#"data-wikijump-compat-members"#));
    assert!(!rendered.contains(r#"&lt;div id="ml-607935""#));
    assert!(!rendered.contains(r#"<p><div id="ml-607935""#));
    assert!(!rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn renders_wikidot_new_page_module_placeholder() {
    let rendered = RenderService::expand_new_page_modules(
        "[[module NewPage]]".to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(rendered.contains(
        r#"<div class="new-page-box" style="text-align: center; margin: 1em 0;">"#
    ));
    assert!(rendered.contains(r#"<form action="dummy.html" method="get" onsubmit="WIKIDOT.modules.NewPageHelperModule.listeners.create(event);">"#));
    assert!(
        rendered.contains(r#"<input class="text" name="pageName" type="text" size="30" maxlength="128" style="margin: 1px" aria-label="Name of the new page"/>"#)
    );
    assert!(
        rendered.contains(r#"<input type="submit" class="button" value="Create page" style="margin: 1px;"/>"#)
    );
    assert!(!rendered.contains("[[module NewPage"));
}

#[test]
fn multiple_new_page_modules_have_independent_accessible_names_without_ids() {
    let rendered = RenderService::expand_new_page_modules(
        "[[module NewPage]]\n[[module NewPage size=15]]".to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert_eq!(
        rendered
            .matches(r#"aria-label="Name of the new page""#)
            .count(),
        2
    );
    assert_eq!(rendered.matches(r#"name="pageName""#).count(), 2);
    assert!(!rendered.contains("id="));
}

#[test]
fn renders_wikidot_new_page_module_documented_hidden_fields() {
    let rendered = RenderService::expand_new_page_modules(
        r#"[[module NewPage size="30" category="band" parent="bands" tags="rock" format="/^[0-9]{5}$/" mode="save-and-go" goTo="target" button="Add a new rock band"]]"#
            .to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(
        rendered.contains(r#"<input type="hidden" name="mode" value="save-and-go"/>"#)
    );
    assert!(rendered.contains(r#"<input type="hidden" name="goTo" value="target"/>"#));
    assert!(
        rendered.contains(r#"<input type="hidden" name="categoryName" value="band"/>"#)
    );
    assert!(
        rendered.contains(r#"<input type="hidden" name="format" value="/^[0-9]{5}$/"/>"#)
    );
    assert!(rendered.contains(r#"<input type="hidden" name="tags" value="rock"/>"#));
    assert!(rendered.contains(r#"<input type="hidden" name="parent" value="bands"/>"#));
    assert!(
        rendered.contains(r#"<input type="submit" class="button" value="Add a new rock band" style="margin: 1px;"/>"#)
    );
}

#[test]
fn renders_wikidot_new_page_module_uses_live_argument_quirks() {
    let rendered = RenderService::expand_new_page_modules(
        r#"[[module NewPage size="999" button="   " SIZE="15" button='ignored' category=doc]]"#
            .to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(
        rendered.contains(r#"<input class="text" name="pageName" type="text" size="999" maxlength="128" style="margin: 1px" aria-label="Name of the new page"/>"#)
    );
    assert!(rendered.contains(
        r#"<input type="submit" class="button" value="   " style="margin: 1px;"/>"#
    ));
    assert!(!rendered.contains(r#"name="categoryName""#));
}

#[test]
fn renders_wikidot_clone_module_placeholder() {
    let rendered = RenderService::expand_clone_modules(
        "[[module Clone]]".to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(rendered.contains(
        r#"<a class="button" data-wikijump-compat-clone="1" href="javascript:;">Clone this site</a>"#
    ));
    assert!(!rendered.contains("[[module Clone"));
}

#[test]
fn renders_wikidot_clone_module_custom_button() {
    let rendered = RenderService::expand_clone_modules(
        "[[module Clone button=\"Clone <now>\"]]".to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(rendered.contains("Clone &lt;now&gt;"));
    assert!(!rendered.contains("[[module Clone"));
}

#[test]
fn renders_wikidot_join_module_anonymous_dom() {
    let rendered = RenderService::expand_join_modules(
        concat!(
            "[[module Join]]\n",
            "[[module Join button=\"Custom <join>\" class=\"join-module\" ",
            "id=\"ignored\" style=\"display: flex\"]]",
        )
        .to_owned(),
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(rendered.contains(r#"<div class="join-box">"#));
    assert!(rendered.contains(r#"<div class="join-module">"#));
    assert!(rendered.contains("Custom &lt;join&gt;"));
    assert!(!rendered.contains("id=\"ignored\""));
    assert!(!rendered.contains("display: flex"));
    assert_eq!(rendered.matches("WIKIDOT.page.listeners.join").count(), 2);
}

#[test]
fn clone_html_is_registered_only_by_its_runtime_producer() {
    let source = "[[module Clone button=\"Clone <now>\"]]";
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let protected = RenderService::expand_registry_modules_with_registry(
        source.to_owned(),
        &settings,
        &mut fragments,
    );

    assert!(!protected.contains("<a"));
    let restored = fragments.restore(&protected);
    assert!(restored.contains(
        r#"<a class="button" data-wikijump-compat-clone="1" href="javascript:;">"#,
    ));
    assert!(restored.contains("Clone &lt;now&gt;"));

    let forged = r#"<a class="button" data-wikijump-compat-clone="1"><img src=x onerror="alert(1)"></a>"#;
    assert_eq!(fragments.restore(forged), forged);
}

#[test]
fn registry_module_expansion_does_not_match_name_prefixes() {
    let source = concat!(
        "[[module MembershipByPassword]] ",
        "[[module MembershipEmailInvitation]] ",
        "[[module NewPageExtra]] ",
        "[[module Joinery]] ",
        "[[module CloneExtra]] ",
        "[[module Clone]]",
    );
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let protected = RenderService::expand_registry_modules_with_registry(
        source.to_owned(),
        &settings,
        &mut fragments,
    );

    assert_eq!(
        protected
            .matches(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX)
            .count(),
        1,
        "only the exact Clone module should be expanded:\n{protected}",
    );
    assert!(protected.contains("[[module MembershipByPassword]]"));
    assert!(protected.contains("[[module MembershipEmailInvitation]]"));
    assert!(protected.contains("[[module NewPageExtra]]"));
    assert!(protected.contains("[[module Joinery]]"));
    assert!(protected.contains("[[module CloneExtra]]"));

    let restored = fragments.restore(&protected);
    assert!(restored.contains(r#"data-wikijump-compat-clone="1""#));
    assert!(!restored.contains("[[module Clone]]"));
    assert!(!restored.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn registry_module_expansion_ignores_literal_attribute_and_comment_occurrences() {
    let modules = "[[module Clone]]";
    let source = format!(
        concat!(
            "@@{modules}@@\n",
            "[[code]]\n{modules}\n[[/code]]\n",
            "[[raw]]\n{modules}\n[[/raw]]\n",
            "[!-- {modules} --]\n",
            "[[div data-module=\"[[module Clone]]\"]]clone[[/div]]\n",
            "<div data-module=\"[[module Clone]]\">clone</div>\n",
            "<pre>{modules}</pre>\n",
            "<!-- {modules} -->\n",
            "[[module Clone button=\"clone-first\"]]\n",
        ),
        modules = modules
    );
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(&source);
    let protected = RenderService::expand_registry_modules_with_registry(
        source,
        &settings,
        &mut fragments,
    );

    assert_eq!(
        protected
            .matches(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX)
            .count(),
        1,
    );
    assert_eq!(protected.matches("[[module Clone]]").count(), 8);

    let restored = fragments.restore(&protected);
    assert!(restored.contains("clone-first"));
    assert!(!restored.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));

    let mut output =
        RenderService::render_wikidot_compatibility_fallback_output_for_context(
            &protected,
            Some("module-literal-boundary"),
            Some("scp-wiki"),
            None,
        );
    output.body = fragments.restore(&output.body);
    assert!(!output.body.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn registry_module_expansion_does_not_reclassify_a_later_literal_candidate() {
    let source = r#"[[module Clone button="@@"]][[module NewPage]]@@"#;
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let protected = RenderService::expand_registry_modules_with_registry(
        source.to_owned(),
        &settings,
        &mut fragments,
    );

    assert_eq!(
        protected
            .matches(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX)
            .count(),
        1,
    );
    assert!(protected.contains("[[module NewPage]]@@"));

    let restored = fragments.restore(&protected);
    assert!(restored.contains(r#"<a class="button""#));
    assert!(restored.contains("[[module NewPage]]@@"));
    assert!(!restored.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn protects_wikidot_clone_module_html_before_parsing() {
    let mut wikitext = render_clone_module("");
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut wikitext,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert_eq!(fragments.len(), 1);
    assert!(wikitext.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
    let restored = RenderService::restore_protected_generated_wikidot_compat_html(
        wikitext, &fragments,
    );
    assert!(
        restored.contains(r#"<a class="button" href="javascript:;">Clone this site</a>"#)
    );
    assert!(!restored.contains("data-wikijump-compat-clone"));
}

#[test]
fn protects_wikidot_new_page_module_html_before_parsing() {
    let mut wikitext = render_new_page_module(
        r#" size="15" button="new <page>""#,
        NewPageTemplateRendering::None,
        "Name of the new page",
    )
    .replacen(
        r#"<div class="new-page-box""#,
        r#"<div class="new-page-box" data-wikijump-compat-new-page="1""#,
        1,
    );
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut wikitext,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert_eq!(fragments.len(), 1);
    assert!(wikitext.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
    let restored = RenderService::restore_protected_generated_wikidot_compat_html(
        wikitext, &fragments,
    );
    assert!(restored.contains(
        r#"<div class="new-page-box" style="text-align: center; margin: 1em 0;">"#
    ));
    assert!(restored.contains(r#"value="new &lt;page&gt;""#));
    assert!(!restored.contains("data-wikijump-compat-new-page"));
}

#[test]
fn authored_compat_markers_are_neutralized_before_html_protection() {
    let forgeries = [
        r#"<table class="wiki-content-table" data-wikijump-compat-listpages="1"><tr><td><img src=x onerror="alert(1)"></td></tr></table>"#,
        r#"<ol data-wikijump-compat-listpages="1"><li><img src=x onerror="alert(1)"></li></ol>"#,
        r#"<ul data-wikijump-compat-list="1"><li><img src=x onerror="alert(1)"></li></ul>"#,
        r#"<div id="ml-1" data-wikijump-compat-members="1"><img src=x onerror="alert(1)"></div>"#,
        r#"<div class="backlinks-module-box" data-wikijump-compat-backlinks="1"><img src=x onerror="alert(1)"></div>"#,
        r#"<div class="new-page-box" data-wikijump-compat-new-page="1"><img src=x onerror="alert(1)"></div>"#,
        r#"<a class="button" data-wikijump-compat-clone="1"><img src=x onerror="alert(1)"></a>"#,
        "<style data-wikijump-compat-css-module=\"1\">\n</style><img src=x onerror=\"alert(1)\">",
    ];
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    for forged in forgeries {
        let mut neutralized = forged.to_owned();
        RenderService::neutralize_authored_wikidot_compat_markers(&mut neutralized);
        assert!(neutralized.contains("data-wikijump-authored-compat-"));

        let mut protected = neutralized.clone();
        let fragments = RenderService::protect_generated_wikidot_compat_html(
            &mut protected,
            &settings,
        );
        assert!(fragments.is_empty(), "forged source: {forged}");

        let rendered = render_wikidot_page_body_after_compat_restore(&neutralized);
        let fallback =
            render_wikidot_fallback_after_generated_compat_restore(&neutralized);
        for output in [&rendered, &fallback] {
            assert!(!output.contains(r#"<img src=x onerror="alert(1)">"#));
            assert!(!output.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
        }
    }
}

#[test]
fn authored_compat_marker_text_is_preserved_outside_candidate_html() {
    let mut source = concat!(
        "plain data-wikijump-compat-members text\n",
        "[[code]]\n<div data-wikijump-compat-backlinks=\"1\">code</div>\n[[/code]]\n",
        "[[html]]\n<div data-wikijump-compat-list=\"1\">html</div>\n[[/html]]\n",
        "@@<div data-wikijump-compat-new-page=\"1\">escaped</div>@@\n",
        "[!-- <div data-wikijump-compat-css-module=\"1\">comment</div> --]\n",
        "<a class=\"button\" data-wikijump-compat-clone=\"1\">candidate</a>",
    )
    .to_owned();

    RenderService::neutralize_authored_wikidot_compat_markers(&mut source);

    assert!(source.contains("plain data-wikijump-compat-members text"));
    assert!(source.contains("data-wikijump-compat-backlinks=\"1\""));
    assert!(source.contains("data-wikijump-compat-list=\"1\""));
    assert!(source.contains("data-wikijump-compat-new-page=\"1\""));
    assert!(source.contains("data-wikijump-compat-css-module=\"1\""));
    assert!(source.contains("data-wikijump-authored-compat-clone=\"1\""));
}

#[test]
fn malformed_outer_html_cannot_hide_a_forgeable_compat_fragment() {
    let forged = concat!(
        "<x a='<div id=\"ml-1\" data-wikijump-compat-members=\"1\">",
        "<img src=x onerror=\"alert(1)\"></div>",
    );
    let mut neutralized = forged.to_owned();
    RenderService::neutralize_authored_wikidot_compat_markers(&mut neutralized);

    assert!(neutralized.contains("data-wikijump-authored-compat-members"));
    let mut protected = neutralized.clone();
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut protected,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );
    assert!(fragments.is_empty());

    let rendered = render_wikidot_page_body_after_compat_restore(&neutralized);
    assert!(!rendered.contains(r#"<img src=x onerror="alert(1)">"#));
    assert!(!rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn generated_looking_compat_fragments_inside_code_remain_literal() {
    let source = concat!(
        "[[code]]\n",
        "<div id=\"ml-1\" data-wikijump-compat-members=\"1\">",
        "<img src=x onerror=\"alert(1)\"></div>\n",
        "<ul data-wikijump-compat-list=\"1\"><li>",
        "<img src=x onerror=\"alert(2)\"></li></ul>\n",
        "[[/code]]",
    );
    let mut neutralized = source.to_owned();
    RenderService::neutralize_authored_wikidot_compat_markers(&mut neutralized);
    assert_eq!(neutralized, source);

    let mut protected = neutralized.clone();
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut protected,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );
    assert!(fragments.is_empty());
    assert_eq!(protected, source);

    let rendered = render_wikidot_page_body_after_compat_restore(&neutralized);
    assert!(!rendered.contains(r#"<img src=x onerror="alert(1)">"#));
    assert!(!rendered.contains(r#"<img src=x onerror="alert(2)">"#));
}

#[test]
fn compat_html_restoration_ignores_authored_legacy_sentinel_text() {
    let authored_marker = format!("{WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX}0X");
    let mut wikitext = format!("{authored_marker}{}", render_clone_module(""));
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut wikitext,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert_eq!(fragments.len(), 1);
    assert!(wikitext.contains(&authored_marker));
    assert_ne!(fragments[0].marker, authored_marker);

    let restored = RenderService::restore_protected_generated_wikidot_compat_html(
        wikitext, &fragments,
    );
    assert!(restored.contains(&authored_marker));
    assert_eq!(restored.matches(r#"<a class="button""#).count(), 1);
}

#[test]
fn members_group_cannot_close_its_generated_script() {
    let rendered =
        members_compat_html_fixture("</script><img src=x onerror='alert(1)'>&\u{2028}");

    assert_eq!(rendered.matches("</script>").count(), 1);
    assert!(!rendered.contains("</script><img"));
    assert!(rendered.contains(r#"\x3C/script\x3E\x3Cimg"#));
    assert!(rendered.contains(r#"\x26\u2028"#));
}

#[test]
fn protects_only_generated_plain_text_wikidot_date_html() {
    let mut wikitext = r#"<span class="odate time_-123 format_%25Y%20%25b%20%25e" data-wikijump-compat-date="1">1 Jan &amp; 1970</span>"#.to_owned();
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut wikitext,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert_eq!(fragments.len(), 1);
    assert!(wikitext.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
    assert!(!fragments[0].html.contains("data-wikijump-compat-date"));
}

#[test]
fn forged_wikidot_date_html_is_not_restored_as_trusted_html() {
    let forged = r#"<span class="odate time_1 format_%25Y" data-wikijump-compat-date="1" style="cursor: help; display: inline;"><img src=x onerror="alert(1)"></span>"#;
    let mut protected = forged.to_owned();
    let fragments = RenderService::protect_generated_wikidot_compat_html(
        &mut protected,
        &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
    );

    assert!(fragments.is_empty());
    assert_eq!(protected, forged);

    let rendered = render_wikidot_page_body_after_compat_restore(forged);
    assert!(rendered.contains("&lt;span"));
    assert!(rendered.contains("&lt;img"));
    assert!(rendered.contains("onerror=&quot;alert(1)&quot;"));
    assert!(!rendered.contains("<img"));
    assert!(!rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX));
}

#[test]
fn optional_no_visible_wikidot_includes_do_not_render_missing_page_text() {
    assert_eq!(
        wikidot_no_such_include_replacement(
            &PageRef::page_and_site("drizzles", "raven"),
            "en"
        ),
        "",
    );
    assert_eq!(
        wikidot_no_such_include_replacement(
            &PageRef::page_and_site("crom", "pixel"),
            "en"
        ),
        "",
    );
    assert_eq!(
        wikidot_no_such_include_replacement(
            &PageRef::page_and_site("scp-jp", "missing"),
            "en"
        ),
        "[[div class=\"error-block\"]]\nIncluded page \"missing\" does not exist ([[a href=\"http://scp-jp.wikidot.com/missing/edit/true\"]]create it now[[/a]])\n[[/div]]",
    );

    let replacement =
        wikidot_no_such_include_replacement(&PageRef::page_only("banana"), "en");
    assert_eq!(
        render_wikidot_page_body_after_compat_restore(&replacement),
        r#"<div class="error-block"><p>Included page &quot;banana&quot; does not exist (<a href="/banana/edit/true">create it now</a>)</p></div>"#,
    );
}

#[test]
fn missing_include_message_renders_in_japanese_for_japanese_pages() {
    // Captured from the Japanese check wiki: a missing include on a
    // Japanese-language site renders the error block in Japanese.
    let replacement =
        wikidot_no_such_include_replacement(&PageRef::page_only("banana"), "ja");
    assert_eq!(
        replacement,
        "[[div class=\"error-block\"]]\nインクルードを行おうとしたページ、 bananaは存在しません([[a href=\"/banana/edit/true\"]]ページを作成する[[/a]])\n[[/div]]",
    );
    assert_eq!(
        render_wikidot_page_body_after_compat_restore(&replacement),
        r#"<div class="error-block"><p>インクルードを行おうとしたページ、 bananaは存在しません(<a href="/banana/edit/true">ページを作成する</a>)</p></div>"#,
    );
}

#[test]
fn missing_include_message_rendering_cannot_inject_attributes_or_directives() {
    for target in [
        "x\"class=\"evil",
        "x\"target=\"_blank",
        "x\"onclick=\"alert(1)",
        "x<svg/onload=alert(1)>",
        "x\u{0000}y",
    ] {
        let source = format!("[[include ::{target}]]");
        let mut rewritten = source.clone();
        super::super::include_resolution::expand_malformed_include_targets(
            &mut rewritten,
            "en",
        );
        assert_eq!(rewritten, source);
        let rendered = render_wikidot_page_body_after_compat_restore(&rewritten);
        assert!(
            !rendered.contains("<div class=\"error-block\""),
            "{rendered}"
        );
        assert!(!rendered.contains("class=\"evil"), "{rendered}");
        assert!(!rendered.contains("target=\"_blank"), "{rendered}");
        assert!(!rendered.contains(" onclick=\""), "{rendered}");
        assert!(!rendered.contains("<svg"), "{rendered}");
    }

    let mut ordinary = "[[include ::page]]".to_owned();
    super::super::include_resolution::expand_malformed_include_targets(
        &mut ordinary,
        "en",
    );
    assert_eq!(ordinary, "[[include ::page]]");
    let replacement = wikidot_no_such_include_replacement(
        &PageRef::parse_include("::page").expect("::page parses as a local page"),
        "en",
    );
    assert_eq!(
        render_wikidot_page_body_after_compat_restore(&replacement),
        r#"<div class="error-block"><p>Included page &quot;page&quot; does not exist (<a href="/page/edit/true">create it now</a>)</p></div>"#,
    );
}

#[test]
fn missing_cross_site_include_uses_raw_page_for_display_and_canonical_ref_for_lookup() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let source = "[[include :scp-wiki:deleted:protected:component:magic]]";
    let mut display_pages = super::collect_include_display_pages(source);
    let canonical =
        PageRef::page_and_site("scp-wiki", "deleted:protected:component:magic");
    let includes = vec![IncludeRef::page_only(canonical.clone())];
    let mut compat_text = CompatTextFragments::new(source);
    let missing_replacements = super::collect_missing_include_replacements(
        &includes,
        &[None],
        &mut display_pages,
        &mut compat_text,
        "en",
    );
    let (expanded, included_pages) = ftml::include(
        source,
        &settings,
        PreparedIncluder {
            pages: vec![None],
            missing_replacements,
            language: "en".to_owned(),
        },
        include_error,
    )
    .expect("missing include should render a live-compatible error");
    assert_eq!(included_pages, vec![canonical]);
    assert_eq!(
        expanded,
        concat!(
            "[[div class=\"error-block\"]]\n",
            "Included page \"deleted:protected:component:magic\" does not exist ",
            "([[a href=\"http://scp-wiki.wikidot.com/deleted:protected:component:magic/edit/true\"]]",
            "create it now[[/a]])\n",
            "[[/div]]",
        ),
    );
}

#[test]
fn missing_include_with_spaced_empty_separator_matches_live_browser_dom() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let page_info = fallback_test_page_info("debug", "Debug");
    let source = "[[include PAGE | ]]";
    let mut display_pages = super::collect_include_display_pages(source);
    let includes = vec![
        IncludeRef::page_only(PageRef::page_only("PAGE"))
            .with_spaced_empty_separator(true),
    ];
    let mut compat_text = CompatTextFragments::new(source);
    let missing_replacements = super::collect_missing_include_replacements(
        &includes,
        &[None],
        &mut display_pages,
        &mut compat_text,
        "en",
    );
    let (mut expanded, _) = ftml::include(
        source,
        &settings,
        PreparedIncluder {
            pages: vec![None],
            missing_replacements,
            language: "en".to_owned(),
        },
        include_error,
    )
    .expect("missing include should expand");

    ftml::preprocess_for_layout(&mut expanded, settings.layout);
    let tokens = ftml::tokenize(&expanded);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let restored =
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &rendered,
            None,
            &Config::integration_testing(),
            true,
            &[],
        );
    let restored = compat_text.restore(&restored);

    assert_eq!(
        restored,
        concat!(
            "<p>[[div class=&quot;error-block&quot;]]<br />\n",
            "Included page &quot;page&quot; does not exist ",
            "(<a href=\"/page/edit/true\">create it now</a>)</p>",
        ),
    );
}

fn render_wikidot_page_body_with_missing_includes(
    wikitext: &str,
    site: Option<&SiteModel>,
) -> String {
    let page_info = fallback_test_page_info("scp-1730", "SCP-1730");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = wikitext.to_owned();
    RenderService::mask_wikidot_literal_include_markers(&mut wikitext);
    let mut includes = Vec::new();
    ftml::include(
        &wikitext,
        &settings,
        CollectingIncluder {
            includes: &mut includes,
            language: "en",
        },
        include_error,
    )
    .expect("include collection should succeed");
    let mut display_pages = super::collect_include_display_pages(&wikitext);
    let mut compat_text = CompatTextFragments::new(&wikitext);
    let missing_replacements = super::collect_missing_include_replacements(
        &includes,
        &vec![None; includes.len()],
        &mut display_pages,
        &mut compat_text,
        "en",
    );
    let (mut expanded, _) = ftml::include(
        &wikitext,
        &settings,
        PreparedIncluder {
            pages: vec![None; includes.len()],
            missing_replacements,
            language: "en".to_owned(),
        },
        include_error,
    )
    .expect("missing includes should expand");
    RenderService::unmask_wikidot_literal_include_markers(&mut expanded);
    ftml::preprocess_for_layout(&mut expanded, settings.layout);
    let tokens = ftml::tokenize(&expanded);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let restored = compat_text.restore(&rendered);
    RenderService::localize_wikidot_local_file_urls(
        &restored,
        site,
        &Config::integration_testing(),
    )
}

#[test]
fn html5player_include_renders_audio_sourced_from_the_site_file_origin() {
    let source = concat!(
        "[[include :snippets:html5player\n",
        "|type=audio\n",
        "|url=https://scp-wiki.wdfiles.com/local--files/scp-1730/SOS.mp3]]",
    );
    let site = wikidot_site("scp-wiki", Some("scp-wiki.wikidot.com"));
    let html = render_wikidot_page_body_with_missing_includes(source, Some(&site));

    assert!(
        html.contains(r#"<audio preload="metadata" controls>"#),
        "{html}"
    );
    assert!(
        html.contains(
            r#"<source src="https://scp-wiki.wjfiles.com/local--files/scp-1730/SOS.mp3">"#,
        ),
        "{html}",
    );
    assert!(!html.contains("error-block"), "{html}");
    assert!(!html.contains("wdfiles.com"), "{html}");
}

#[test]
fn html5player_include_does_not_expand_inside_literal_regions() {
    let include = "[[include :snippets:html5player |type=audio |url=https://scp-wiki.wdfiles.com/local--files/scp-1730/SOS.mp3]]";
    for source in [
        format!("[[code]]\n{include}\n[[/code]]"),
        format!("@@{include}@@"),
        format!("[!-- {include} --]"),
        format!("[[html]]\n{include}\n[[/html]]"),
    ] {
        let html = render_wikidot_page_body_with_missing_includes(&source, None);
        assert!(!html.contains("<audio"), "{source}: {html}");
    }
}

#[test]
fn unrelated_missing_includes_keep_the_error_block_beside_the_audio_player() {
    let source = concat!(
        "[[include :snippets:html5player |type=audio ",
        "|url=https://scp-wiki.wdfiles.com/local--files/scp-1730/SOS.mp3]]\n",
        "[[include component:absent]]",
    );
    let html = render_wikidot_page_body_with_missing_includes(source, None);

    assert!(html.contains("<audio"), "{html}");
    assert!(
        html.contains(r#"Included page &quot;component:absent&quot; does not exist"#),
        "{html}",
    );
    assert!(!html.contains("html5player"), "{html}");
}

#[test]
fn html5player_include_with_unsafe_url_keeps_the_missing_include_error() {
    for url in ["javascript:alert(1)", "data:audio/mpeg;base64,AAAA"] {
        let source = format!("[[include :snippets:html5player |type=audio |url={url}]]");
        let html = render_wikidot_page_body_with_missing_includes(&source, None);
        assert!(!html.contains("<audio"), "{url}: {html}");
        assert!(!html.contains("javascript:"), "{url}: {html}");
        assert!(!html.contains("data:audio"), "{url}: {html}");
        assert!(html.contains("error-block"), "{url}: {html}");
    }
}

#[test]
fn page_view_and_nav_contexts_keep_current_page_without_text_block_target() {
    let expected = RenderContext {
        current_site_id: Some(7),
        current_category_id: Some(9),
        current_page_id: Some(11),
        text_block_page_id: None,
        html_block_owner_slug: None,
        lifecycle: RenderLifecycle::SavedPage,
        suppress_nested_list_pages: false,
    };

    for context in [
        RenderContext::page_view(7, 9, 11),
        RenderContext::page_nav(7, 9, 11, None),
    ] {
        assert_eq!(context, expected);
    }

    assert_eq!(
        RenderContext::page_nav(7, 9, 11, Some("nav:side".to_owned()))
            .html_block_owner_slug
            .as_deref(),
        Some("nav:side"),
    );
}

#[test]
fn page_render_context_uses_current_page_as_text_block_target() {
    assert_eq!(
        RenderContext::page(7, 9, 11),
        RenderContext {
            current_site_id: Some(7),
            current_category_id: Some(9),
            current_page_id: Some(11),
            text_block_page_id: Some(11),
            html_block_owner_slug: None,
            lifecycle: RenderLifecycle::SavedPage,
            suppress_nested_list_pages: false,
        },
    );
}

#[test]
fn wikidot_compatibility_fallback_centers_read_only_rate_module() {
    let source = "[[=]]\n[[module Rate]]\n[[/=]]\n";
    let mut page_info = fallback_test_page_info("scp-9506", "SCP-9506");
    page_info.score = ftml::data::ScoreValue::Integer(396);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    let mut output =
        RenderService::render_wikidot_compatibility_fallback_output_for_context(
            &protected,
            Some("scp-anthology-2024"),
            Some("scp-wiki"),
            None,
        );
    output.body = fragments.restore(&output.body);

    assert!(output.body.contains(
        r#"<div style="text-align: center;"><div class="page-rate-widget-box">"#
    ));
    assert!(output.body.contains("<span class=\"rate-points\">rating:\u{00a0}<span class=\"number prw54353\">+396</span></span>"));
    assert!(output.body.contains(r#"<span class="rateup btn btn-default"><a href="javascript:;" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)" title="I like it">+</a></span>"#));
    assert!(output.body.contains("</div></div>"));
    assert!(
        !output
            .body
            .contains(r#"<div class="page-rate-widget-box"><p>"#)
    );
    assert!(
        !output
            .body
            .contains(r#"<a href="javascript:;"><span class="rateup"#)
    );
    assert_eq!(output.body.matches(r#"class="rate-points""#).count(), 1);
    assert!(!output.body.contains("[[=]]"));
    assert!(!output.body.contains("[[/=]]"));
}

#[test]
fn rate_module_plusminus_body_is_consumed_like_live_wikidot() {
    let source = concat!(
        "[[module Rate]]\n",
        "Average Rating %%rating%% from %%rating_votes%% votes percent=%%rating_percent%% decimal=%%rating_decimal%%\n",
        "[[/module]]",
    );
    let page_info = fallback_test_page_info("rate-plusminus-body", "Rate plusminus body");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: Some(0),
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    let mut output =
        RenderService::render_wikidot_compatibility_fallback_output_for_context(
            &protected,
            Some("rate-plusminus-body"),
            Some("scp-wiki"),
            None,
        );
    output.body = fragments.restore(&output.body);

    assert_eq!(
        output
            .body
            .matches(r#"class="page-rate-widget-box""#)
            .count(),
        1
    );
    assert!(output.body.contains(r#"class="ratedown btn btn-default""#));
    assert!(!output.body.contains("Average Rating"));
    assert!(!output.body.contains("%%rating"));
    assert!(!output.body.contains("[[/module]]"));
}

#[test]
fn rate_module_balanced_scope_does_not_bind_nested_closer_to_outer_rate() {
    let source = concat!(
        "[[module Rate]]\n",
        "body before a later rate head\n",
        "[[module Rate]]\n",
        "body after the later rate head\n",
        "[[/module]]\n",
        "visible tail\n",
    );
    let page_info = fallback_test_page_info("rate-overlap", "Rate overlap");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);

    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: Some(0),
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    assert_eq!(protected.matches("WIKIJUMPWIKIDOTCOMPATHTML").count(), 2,);
    assert!(protected.ends_with("\nvisible tail\n"), "{protected}");
    assert!(!protected.contains("[[module Rate]]"), "{protected}");
    assert!(
        protected.contains("body before a later rate head"),
        "{protected}"
    );
}

#[test]
fn rate_module_block_fragment_restores_only_at_root_and_div_contexts() {
    let source = "[[module Rate]]\n";
    let mut page_info = fallback_test_page_info("scp-9506", "SCP-9506");
    page_info.score = ftml::data::ScoreValue::Integer(396);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    let root = fragments.restore(&format!("<p>{protected}</p>"));
    assert!(root.contains(r#"<div class="page-rate-widget-box">"#));
    assert!(!root.contains("<p><div"));

    let div = fragments.restore(&format!(
        "<div class=\"rate-shell\"><p>{protected}</p></div>"
    ));
    assert!(
        div.contains(r#"<div class="rate-shell"><div class="page-rate-widget-box">"#)
    );
    assert!(!div.contains("<p><div"));

    assert_eq!(
        fragments.restore(&format!("<span><p>{protected}</p></span>")),
        format!("<span><p>{protected}</p></span>"),
    );
}

fn render_rate_module_through_ftml(source: &str) -> String {
    let mut page_info = fallback_test_page_info("rate-containers", "Rate containers");
    page_info.score = ftml::data::ScoreValue::Integer(0);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let mut protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );
    ftml::preprocess_for_layout(&mut protected, settings.layout);
    let tokens = ftml::tokenize(&protected);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    fragments.restore(&rendered)
}

#[test]
fn standalone_rate_breaks_cross_tree_inline_scopes_but_inline_rate_stays_literal() {
    for source in [
        "before [[module Rate]] after",
        "[[span id=\"owned\"]]before [[module Rate]] after[[/span]]",
        "[[span id=\"owned\"]][[module Rate]][[/module]][[/span]]",
    ] {
        let rendered = render_rate_module_through_ftml(source);
        assert!(rendered.contains("[[module Rate]]"), "{source}\n{rendered}");
        assert!(
            !rendered.contains("class=\"page-rate-widget-box\""),
            "{rendered}"
        );
        assert!(
            !rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX),
            "{rendered}"
        );
    }

    for source in [
        "[[span id=\"owned\"]]\n[[module Rate]]\n[[/span]]",
        "[[span id=\"owned\"]]\n[[module Rate]]\n[[module Rate]]\n[[/span]]",
        "[[div]]\n[[span id=\"owned\"]]\nBEFORE\n[[module Rate]]\nAFTER\n[[/span]]\n[[/div]]",
        "[[size 120%]]\n[[module Rate]]\n[[/size]]",
        "[[a href=\"/target\" class=\"owned\"]]\n[[module Rate]]\n[[/a]]",
    ] {
        let rendered = render_rate_module_through_ftml(source);
        let expected = source.matches("[[module Rate]]").count();
        assert_eq!(
            rendered.matches("class=\"page-rate-widget-box\"").count(),
            expected,
            "{source}\n{rendered}",
        );
        assert!(
            !rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX),
            "{rendered}"
        );
        assert!(
            !rendered.contains("<p><div class=\"page-rate-widget-box\""),
            "{rendered}"
        );
    }

    let rendered = render_rate_module_through_ftml(
        "[[span id=\"owned\"]]\n[[module Rate]]\n[[/span]]",
    );
    assert!(
        rendered.contains(
            "<p><span id=\"u-owned\"></span></p><span id=\"u-owned\"><div class=\"page-rate-widget-box\">"
        ),
        "{rendered}"
    );

    let rendered = render_rate_module_through_ftml(
        "[[span]]\n[[module Rate]]\n[[module Rate]]\n[[/span]]",
    );
    assert_eq!(
        rendered
            .matches("<span><div class=\"page-rate-widget-box\">")
            .count(),
        1,
        "{rendered}"
    );
    assert_eq!(
        rendered
            .matches("</div><div class=\"page-rate-widget-box\">")
            .count(),
        1,
        "{rendered}"
    );
}

#[test]
fn rate_module_renders_when_only_close_is_inside_color_span_exhibit() {
    // theme:inkblot-jp's documentation exhibit shape; live renders the
    // widget and shows the exhibit as colored text (sandbox:
    // muse-probe-rate-farclose).
    let rendered = render_rate_module_through_ftml(concat!(
        "[[module Rate]]\n",
        "body text line\n",
        "**##var(--c-keyword)|[[/module]]##**\n",
    ));
    assert!(
        rendered.contains("<div class=\"page-rate-widget-box\">"),
        "{rendered}"
    );
    assert!(rendered.contains("body text line"), "{rendered}");
    assert!(rendered.contains("[[/module]]"), "{rendered}");
    assert!(!rendered.contains("TODO: module Rate"), "{rendered}");
}

#[test]
fn rate_module_renders_after_unclosed_footnote() {
    // theme:redsquare-jp's shape: the footnote close was eaten by an
    // include-argument truncation, so the opener is inert on live and
    // later modules render (sandbox: muse-probe-rate-unclosedfn).
    let rendered = render_rate_module_through_ftml(concat!(
        "caption [[footnote]]never closed\n",
        "\n",
        "[[module Rate]]\n",
    ));
    assert!(
        rendered.contains("<div class=\"page-rate-widget-box\">"),
        "{rendered}"
    );
    assert!(!rendered.contains("[[module Rate]]"), "{rendered}");
}

#[test]
fn rate_module_inside_closed_footnote_stays_literal() {
    // Sandbox: muse-probe-rate-infootnote (the module inside a closed
    // footnote stays footnote text; the one after it renders).
    let source = concat!(
        "intro [[footnote]]note [[module Rate]] inner[[/footnote]]\n",
        "[[module Rate]]\n",
    );
    let page_info =
        fallback_test_page_info("rate-footnote-closed", "Rate footnote closed");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );
    let mut protected = protected;
    ftml::preprocess_for_layout(&mut protected, settings.layout);
    let tokens = ftml::tokenize(&protected);
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let rendered = fragments.restore(&rendered);
    let rendered = compat_text.restore(&rendered);

    assert_eq!(
        rendered
            .matches("<div class=\"page-rate-widget-box\">")
            .count(),
        1,
        "{rendered}"
    );
    assert!(rendered.contains("[[module Rate]]"), "{rendered}");
}

#[test]
fn rate_module_renders_directly_inside_header_cells_and_list_items() {
    for (source, parent) in [
        (
            "[[table]]\n[[row]]\n[[hcell]]\n[[module Rate]]\n[[/hcell]]\n[[/row]]\n[[/table]]\n",
            "<th>",
        ),
        (
            "[[table]]\n[[row]]\n[[hcell class=\"namerow\" colspan=\"2\"]]\n[[module Rate]]\n[[/hcell]]\n[[/row]]\n[[/table]]\n",
            r#"<th class="namerow" colspan="2">"#,
        ),
        (
            "[[table]]\n[[row]]\n[[cell]]\n[[module Rate]]\n[[/cell]]\n[[/row]]\n[[/table]]\n",
            "<td>",
        ),
        (
            "[[ul]]\n[[li]]\n[[module Rate]]\n[[/li]]\n[[/ul]]\n",
            "<li>",
        ),
        (
            "[[ol]]\n[[li]]\n[[module Rate]]\n[[/li]]\n[[/ol]]\n",
            "<li>",
        ),
    ] {
        let rendered = render_rate_module_through_ftml(source);

        assert!(
            rendered.contains(&format!(r#"{parent}<div class="page-rate-widget-box">"#)),
            "{source}\n{rendered}"
        );
        assert_eq!(
            rendered.matches(r#"class="page-rate-widget-box""#).count(),
            1,
            "{rendered}"
        );
        assert!(
            !rendered.contains(WIKIDOT_COMPAT_HTML_SENTINEL_PREFIX),
            "{source}\n{rendered}"
        );
    }
}

#[test]
fn rate_module_expansion_leaves_wikidot_quote_depths_literal() {
    let source = concat!(
        "> [[module Rate show=\"DEPTH_ONE\"]]\n",
        ">> [[module Rate show=\"DEPTH_TWO\"]]\n",
        "[[module Rate]]\n",
    );
    let page_info = fallback_test_page_info("rate-quotes", "Rate quotes");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::Plus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    assert!(protected.contains("[[module Rate show=\"DEPTH_ONE\"]]"));
    assert!(protected.contains("[[module Rate show=\"DEPTH_TWO\"]]"));
    assert_eq!(protected.matches("WIKIJUMPWIKIDOTCOMPATHTML").count(), 1);
}

#[test]
fn rate_module_expansion_leaves_footnote_body_literal() {
    let source = "[[footnote]][[module Rate]][[/footnote]]";
    let page_info = fallback_test_page_info("rate-footnote", "Rate footnote");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    assert_ne!(protected, source);
    let mut protected = protected;
    ftml::preprocess_for_layout(&mut protected, settings.layout);
    let tokens = ftml::tokenize(&protected);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let rendered = fragments.restore(&rendered);
    let rendered = compat_text.restore(&rendered);

    assert!(rendered.contains("1</a>. [[module Rate]]"), "{rendered}",);
    assert!(!rendered.contains(r#"class="page-rate-widget-box""#));
}

#[test]
fn rate_module_expansion_ignores_literal_and_attribute_occurrences() {
    let source = concat!(
        "@@[[module Rate]]@@\n",
        "[[code]]\n[[module Rate]]\n[[/code]]\n",
        "[[raw]]\n[[module Rate]]\n[[/raw]]\n",
        "[!-- [[module Rate]] --]\n",
        "[[div data-rate=\"[[module Rate]]\"]]body[[/div]]\n",
        "<div data-rate=\"[[module Rate]]\">body</div>\n",
        "before [[module Rate]] after\n",
        "[[module Rate]][[module Rate]]\n",
    );
    let mut page_info = fallback_test_page_info("rate-boundary", "Rate boundary");
    page_info.score = ftml::data::ScoreValue::Integer(7);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut fragments = CompatHtmlFragments::new(source);
    let mut compat_text = CompatTextFragments::new(source);
    let protected = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &page_info,
        &settings,
        RateModuleContext {
            rating_type: PageRatingType::PlusMinus,
            score: page_info.score,
            rating_votes: None,
            nice_score_easter_egg: false,
        },
        &mut fragments,
        &mut compat_text,
    );

    assert_eq!(protected, source);

    let mut output =
        RenderService::render_wikidot_compatibility_fallback_output_for_context(
            &protected,
            Some("rate-boundary"),
            Some("scp-wiki"),
            None,
        );
    output.body = fragments.restore(&output.body);
    assert_eq!(output.body.matches(r#"class="rate-points""#).count(), 0);
    assert!(!output.body.contains("<p><div"));
    assert!(!output.body.contains(r#"data-rate="<div"#));
}

#[test]
fn normalizes_wikidot_div_style_url_quotes_for_acs_icon_markers() {
    let mut wikitext = concat!(
        "[[div_ class=\"icon-1\" style=\"background-image: url(\"",
        "https://scp-wiki.wdfiles.com/local--files/scp-7243/7243-godel-icon.svg",
        "\");\"]]\n",
        "[[/div]]\n",
    )
    .to_owned();

    RenderService::normalize_wikidot_div_style_url_quotes(&mut wikitext);

    assert!(wikitext.contains(
        "style=\"background-image: url('https://scp-wiki.wdfiles.com/local--files/scp-7243/7243-godel-icon.svg');\""
    ));

    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(rendered.contains(r#"<div class="icon-1""#));
    assert!(rendered.contains(
        "style=\"background-image: url(&#39;https://scp-wiki.wdfiles.com/local--files/scp-7243/7243-godel-icon.svg&#39;);\""
    ));
    assert!(!rendered.contains("[[div_"));
}

#[test]
fn protects_wikidot_div_class_include_variables_before_ftml() {
    let mut wikitext = concat!(
        r#"[[div_ class="anom-bar-container item-SCP-001 {$american}"]]"#,
        "\n",
        r#"[[span class="item"]]Item#:[[/span]]"#,
        "\n",
        r#"{$missing}"#,
        "\n[[/div]]\n",
    )
    .to_owned();
    let mut fragments = CompatTextFragments::new(&wikitext);

    RenderService::protect_wikidot_unbound_include_variables(
        &mut wikitext,
        &mut fragments,
    );

    assert!(wikitext.contains(COMPAT_TEXT_MARKER_PREFIX));
    let page_info = fallback_test_page_info("001-blank-i", "Proposal Blank the First");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    let restored = fragments.restore(&rendered);

    assert!(
        restored.contains(r#"<div class="anom-bar-container item-SCP-001 {$american}">"#)
    );
    assert!(restored.contains(r#"<span class="item">Item#:</span>"#));
    assert!(restored.contains("{$missing}"));
    assert!(!restored.contains("[[span"));
    assert!(!restored.contains(COMPAT_TEXT_MARKER_PREFIX));
}

#[test]
fn protects_unbound_include_variables_in_all_rendered_positions() {
    let authored_legacy = "wikijump-include-var-american";
    let mut wikitext = format!(
        concat!(
            "[[div class=\"valid {{$alpha_1-beta}} {}\"]]\n",
            "[[span class=\"valid {{$z9}}\"]]ok[[/span]]\n",
            "[[div class=\"invalid {{$space name}} {{$dot.name}} {{$}}\"]]\n",
            "[[div id=\"{{$id}}\" class='{{$single}}']]\n",
            "text class=\"{{$plain}}\"\n",
            "[[table class=\"{{$table}}\"]]\n",
        ),
        authored_legacy,
    );
    let original = wikitext.clone();
    let mut fragments = CompatTextFragments::new(&wikitext);

    RenderService::protect_wikidot_unbound_include_variables(
        &mut wikitext,
        &mut fragments,
    );

    assert_eq!(wikitext.matches(COMPAT_TEXT_MARKER_PREFIX).count(), 6);
    assert!(wikitext.contains(authored_legacy));
    assert!(wikitext.contains("{$space name}"));
    assert!(wikitext.contains("{$dot.name}"));
    assert!(!wikitext.contains("id=\"{$id}\""));
    assert!(!wikitext.contains("class='{$single}'"));
    assert!(!wikitext.contains("text class=\"{$plain}\""));
    assert!(!wikitext.contains("[[table class=\"{$table}\"]]"));
    assert_eq!(fragments.restore(&wikitext), original);
}

#[test]
fn table_of_contents_entry_names_do_not_inherit_protected_heading_markup() {
    // Regression (DOM-DEEP N10, theme-decoration-sample-foxtrot-jp):
    // a ##color|...## span inside a heading is protected before parsing,
    // so the heading's table-of-contents entry name -- built by rendering
    // the heading as text -- carried the protection markers, and the
    // post-render markup restore turned them into a live <span> inside
    // the entry's anchor. Live Wikidot entry names are plain text.
    let page_info = fallback_test_page_info("theme:foxtrot-jp", "Foxtrot");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "[[toc]]\n",
        "+ [[size 150%]]##crimson|1## @@ @@ テーマ設定[[/size]]\n",
        "++ 1##crimson|.1## @@ @@ @@ @@ オンガード43\n",
        "+ **##crimson|太字色##** 見出し\n",
        "+++ [[[scp-002-j|リンク]]] と **太字** と ",
        "[[span style=\"color:#0066cc\"]]色付きspan[[/span]] を含む見出し\n",
    )
    .to_owned();

    let inline_spans =
        RenderService::protect_wikidot_inline_html_spans(&mut wikitext, &settings);
    let color_spans =
        RenderService::protect_wikidot_color_spans(&mut wikitext, &settings);
    let mut compat_text = CompatTextFragments::new(&wikitext);
    wikitext = RenderService::protect_unrendered_wikidot_color_markers(
        wikitext,
        &settings,
        &mut compat_text,
    );
    let compat_html = CompatHtmlFragments::new(&wikitext);

    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let (mut tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    super::super::compat::link_targets::restore_compat_text_in_link_targets(
        &mut tree,
        &compat_text,
    );
    super::super::compat::link_targets::restore_html_fragments_as_text_in_table_of_contents(
        &mut tree,
        &color_spans,
        &compat_html,
        &inline_spans,
    );
    let output = HtmlRender.render(&tree, &page_info, &settings);
    let mut body =
        RenderService::restore_protected_wikidot_color_spans(output.body, &color_spans);
    body = RenderService::restore_protected_wikidot_inline_html(body, &inline_spans);
    body = compat_text.restore(&body);

    // Entry names are plain text, exactly as live renders them.
    assert!(
        body.contains(r##"<a href="#toc0">1 &#32; テーマ設定</a>"##),
        "{body}"
    );
    assert!(
        body.contains(r##"<a href="#toc1">1.1 &#32; &#32; オンガード43</a>"##),
        "{body}"
    );
    assert!(
        body.contains(r##"<a href="#toc2">太字色 見出し</a>"##),
        "{body}"
    );
    assert!(
        body.contains(
            r##"<a href="#toc3">リンク と 太字 と 色付きspan を含む見出し</a>"##
        ),
        "{body}"
    );
    // The headings themselves keep their markup.
    assert!(
        body.contains(r#"<span style="color: crimson">1</span>"#),
        "{body}"
    );
    assert!(
        body.contains(r#"<strong><span style="color: crimson">太字色</span></strong>"#),
        "{body}"
    );
    // No protection marker survives anywhere in the body.
    assert!(
        !body.to_ascii_uppercase().contains("WIKIJUMPWIKIDOTCOMPAT"),
        "{body}"
    );
}

fn render_protected_links(
    source: &str,
    restore_targets: bool,
) -> (String, ftml::data::Backlinks<'static>) {
    let mut wikitext = source.to_owned();
    let mut fragments = CompatTextFragments::new(&wikitext);
    RenderService::protect_wikidot_unbound_include_variables(
        &mut wikitext,
        &mut fragments,
    );
    wikitext = wikitext.replace("##", &fragments.push("##"));
    let page_info = fallback_test_page_info("component:links", "Links");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let (mut tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    if restore_targets {
        super::super::compat::link_targets::restore_compat_text_in_link_targets(
            &mut tree, &fragments,
        );
    }
    let output = HtmlRender.render(&tree, &page_info, &settings);
    let backlinks = ftml::data::Backlinks {
        included_pages: output.backlinks.included_pages.clone(),
        internal_links: output.backlinks.internal_links.clone(),
        external_links: output
            .backlinks
            .external_links
            .iter()
            .map(|link| Cow::Owned(link.to_string()))
            .collect(),
    };
    (fragments.restore(&output.body), backlinks)
}

#[test]
fn link_targets_keep_the_authored_text_of_protected_fragments() {
    let source = concat!(
        "[[[{$previous-url} | {$previous-title}]]]\n\n",
        "[[[adult:{$page} | Adult]]]\n\n",
        "[https://example.com/scp-7493## SCP-7493]\n",
    );

    let (html, links) = render_protected_links(source, true);

    assert!(html.contains(r#"href="/previous-url""#), "{html}");
    assert!(html.contains(">{$previous-title}</a>"), "{html}");
    assert!(html.contains(r#"href="/adult:page""#), "{html}");
    assert!(
        html.contains(r#"href="https://example.com/scp-7493##""#),
        "{html}"
    );
    assert!(
        !html
            .to_ascii_uppercase()
            .contains(COMPAT_TEXT_MARKER_PREFIX),
        "{html}"
    );
    let recorded = format!("{:?} {:?}", links.internal_links, links.external_links);
    assert!(
        !recorded
            .to_ascii_uppercase()
            .contains(COMPAT_TEXT_MARKER_PREFIX),
        "recorded links must not carry protection markers: {recorded}",
    );
    assert!(
        recorded.contains("https://example.com/scp-7493##"),
        "{recorded}"
    );

    let (unrestored, _) = render_protected_links(source, false);
    assert!(
        unrestored
            .to_ascii_uppercase()
            .contains(COMPAT_TEXT_MARKER_PREFIX),
        "{unrestored}",
    );
}

#[test]
fn link_labels_keep_the_authored_text_of_protected_fragments() {
    let source = concat!(
        "[[span class=\"ww-{$prev}\"]]<< [[[{$prev}|]]] |[[/span]]\n\n",
        "[[[{$link}]]]\n",
    );

    let (html, _) = render_protected_links(source, true);

    assert!(html.contains(r#"href="/prev">prev</a>"#), "{html}");
    assert!(html.contains(r#"href="/link">{$link}</a>"#), "{html}");
    assert!(html.contains(r#"class="ww-{$prev}""#), "{html}");
    assert!(
        !html
            .to_ascii_uppercase()
            .contains(COMPAT_TEXT_MARKER_PREFIX),
        "{html}"
    );
}

#[test]
fn densely_protects_and_restores_marker_class_variables() {
    let mut wikitext = String::from("[[div class=\"");
    for index in 0..10_000 {
        wikitext.push_str(&format!("item-{{$variable_{index}}} "));
    }
    wikitext.push_str("\"]]body[[/div]]\n");
    let original = wikitext.clone();
    let mut fragments = CompatTextFragments::new(&wikitext);

    RenderService::protect_wikidot_unbound_include_variables(
        &mut wikitext,
        &mut fragments,
    );

    assert_eq!(wikitext.matches(COMPAT_TEXT_MARKER_PREFIX).count(), 10_000);
    assert_eq!(fragments.restore(&wikitext), original);
}

#[test]
fn restores_marker_class_variables_after_fallback_rendering() {
    let mut wikitext = "[[div class=\"anom-bar {$american}\"]]body[[/div]]\n".to_owned();
    let mut fragments = CompatTextFragments::new(&wikitext);
    RenderService::protect_wikidot_unbound_include_variables(
        &mut wikitext,
        &mut fragments,
    );

    let fallback =
        RenderService::render_wikidot_compatibility_fallback_output_for_context(
            &wikitext,
            Some("fixture"),
            Some("fixture-site"),
            None,
        );
    let restored = fragments.restore(&fallback.body);

    assert!(
        restored.contains(r#"class="anom-bar {$american}""#),
        "{restored}",
    );
    assert!(!restored.contains(COMPAT_TEXT_MARKER_PREFIX));
}

#[test]
fn normalizes_wikidot_multiline_page_links_before_ftml() {
    let mut wikitext = concat!(
        "[[[an-incredibly-importanterest-announcement|",
        "Creck Fection Contest 2 (TWO DAY EXTRAVAGANZA!)\n",
        "]]]\n",
        "[!-- [[[literal|Nope\n]]] --]\n",
    )
    .to_owned();

    RenderService::normalize_wikidot_multiline_page_links(&mut wikitext);

    assert!(wikitext.contains(
        "[[[an-incredibly-importanterest-announcement|Creck Fection Contest 2 (TWO DAY EXTRAVAGANZA!)]]]"
    ));
    assert!(wikitext.contains("[!-- [[[literal|Nope\n]]] --]"));

    let page_info = fallback_test_page_info("049-x-minion-x-reader", "Reader");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(rendered.contains(r#"href="/an-incredibly-importanterest-announcement""#));
    assert!(rendered.contains("Creck Fection Contest 2 (TWO DAY EXTRAVAGANZA!)"));
    assert!(!rendered.contains("[[[an-incredibly-importanterest-announcement"));
}

#[test]
fn multiline_page_links_respect_canonical_literal_regions() {
    let mut wikitext = concat!(
        "[[code]]\n[[[code-link|Nope\nPlease]]]\n[[/code]]\n",
        "[[html]]\n[[[html-link|Nope\nPlease]]]\n[[/html]]\n",
        "[!-- [[[comment-link|Nope\nPlease]]] --]\n",
        "<pre>[[[pre-link|Nope\nPlease]]]</pre>\n",
        "[[[page-link|Yes\nPlease]]]\n",
    )
    .to_owned();

    RenderService::normalize_wikidot_multiline_page_links(&mut wikitext);

    for literal in [
        "[[[code-link|Nope\nPlease]]]",
        "[[[html-link|Nope\nPlease]]]",
        "[!-- [[[comment-link|Nope\nPlease]]] --]",
        "<pre>[[[pre-link|Nope\nPlease]]]</pre>",
    ] {
        assert!(
            wikitext.contains(literal),
            "missing literal region: {literal}"
        );
    }
    assert!(wikitext.contains("[[[page-link|Yes Please]]]"));
}

#[test]
fn raw_markers_on_separate_lines_do_not_protect_a_multiline_page_link() {
    let source = "@@[[[escape-link|Nope\nPlease]]]@@\n";
    let mut wikitext = source.to_owned();
    RenderService::normalize_wikidot_multiline_page_links(&mut wikitext);
    assert_eq!(wikitext, source);

    let mut wikitext =
        "@@raw@@\n[[[page-link|Yes\nPlease]]]\n@@[[[escape-link|Nope Please]]]@@\n"
            .to_owned();
    RenderService::normalize_wikidot_multiline_page_links(&mut wikitext);
    assert_eq!(
        wikitext,
        "@@raw@@\n[[[page-link|Yes Please]]]\n@@[[[escape-link|Nope Please]]]@@\n"
    );
}

#[test]
fn multiline_page_links_preserve_malformed_and_unicode_input() {
    let mut wikitext = concat!(
        "[[[\u{30da}\u{30fc}\u{30b8}|\u{4e00}\u{884c}\u{76ee}\n\u{4e8c}\u{884c}\u{76ee}]]]\n",
        "[[[missing-label|\n]]]\n",
    )
    .to_owned();

    RenderService::normalize_wikidot_multiline_page_links(&mut wikitext);

    assert!(wikitext.contains(
        "[[[\u{30da}\u{30fc}\u{30b8}|\u{4e00}\u{884c}\u{76ee} \u{4e8c}\u{884c}\u{76ee}]]]"
    ));
    assert!(wikitext.contains("[[[missing-label|\n]]]"));

    for malformed in [
        "[[[missing-close|line one\nline two\n",
        "[[[|empty target\nlabel]]]\n",
    ] {
        let mut value = malformed.to_owned();
        RenderService::normalize_wikidot_multiline_page_links(&mut value);
        assert_eq!(value, malformed);
    }
}

#[test]
fn multiline_page_link_normalization_handles_dense_literal_regions_linearly() {
    const COUNT: usize = 2_048;
    let mut wikitext = String::new();
    for index in 0..COUNT {
        if index % 2 == 0 {
            wikitext.push_str("[!-- [[[literal|");
            wikitext.push_str(&index.to_string());
            wikitext.push_str("\nvalue]]] --]\n");
        } else {
            wikitext.push_str("[[[page-");
            wikitext.push_str(&index.to_string());
            wikitext.push_str("|first\nsecond]]]\n");
        }
    }

    RenderService::normalize_wikidot_multiline_page_links(&mut wikitext);

    assert_eq!(wikitext.matches("\nvalue]]] --]").count(), COUNT / 2);
    assert_eq!(wikitext.matches("|first second]]]").count(), COUNT / 2);
}

#[test]
fn protects_wikidot_current_page_links_inside_inline_code() {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "{{[# phmd@scip.net]:// ./msg ",
        "[*/scp-6276 ext_server-6276] !undata recipient 0000}}",
    )
    .to_owned();

    let links = RenderService::protect_wikidot_compat_links(&mut wikitext, &settings);

    assert_eq!(links.len(), 2);
    assert!(wikitext.contains(WIKIDOT_COMPAT_LINK_SENTINEL_PREFIX));
    assert!(!wikitext.contains("[# phmd@scip.net]"));
    assert!(!wikitext.contains("[*/scp-6276 ext_server-6276]"));

    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let mut rendered = HtmlRender.render(&tree, &page_info, &settings).body;
    rendered = RenderService::restore_protected_wikidot_compat_links(rendered, &links);
    rendered = RenderService::restore_wikidot_email_obfuscation(&rendered);
    rendered = RenderService::remove_spurious_wikidot_email_classes(&rendered);

    assert!(rendered.contains(r#"<a href="javascript:;">phmd@scip.net</a>:// ./msg <a href="/scp-6276" target="_blank">ext_server-6276</a> !undata recipient 0000"#));
    assert!(!rendered.contains("//:]ten.pics|dmhp"));
    assert!(!rendered.contains("[# phmd@scip.net]"));
    assert!(!rendered.contains("[*/scp-6276 ext_server-6276]"));
}

#[test]
fn ftml_renders_valid_wikidot_named_anchor_markers_without_visible_brackets() {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = "[[# tabanchor]]\nVisible text".to_owned();

    let links = RenderService::protect_wikidot_compat_links(&mut wikitext, &settings);

    assert!(links.is_empty());
    assert!(wikitext.contains("[[# tabanchor]]"));

    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(rendered.contains(r#"<a name="tabanchor"></a>"#));
    assert!(rendered.contains("Visible text"));
    assert!(!rendered.contains("[tabanchor]"));
    assert!(!rendered.contains("[# tabanchor]"));
}

#[test]
fn named_anchor_candidates_reach_ftml_without_deepwell_preprotection() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    for source in [
        "[[# tabanchor]]",
        "[[# alpha beta]]",
        "[[# symbol$%_foo]]",
        "[[# 日本語🙂]]",
        "[[[scp-002|[[# alpha]]]]]",
        "[https://example.com [[# alpha]]]",
        "[[span title=\"[[# alpha]]\"]]X[[/span]]",
    ] {
        let mut protected = source.to_owned();
        let links =
            RenderService::protect_wikidot_compat_links(&mut protected, &settings);

        assert!(links.is_empty(), "{source:?}");
        assert_eq!(protected, source, "{source:?}");
    }
}

#[test]
fn compat_link_markers_do_not_restore_predictable_literal_sentinels() {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "[# safe label]\n",
        "[[span class=\"WIKIJUMPWIKIDOTCOMPATLINK0X\"]]hover[[/span]]",
    )
    .to_owned();

    let links = RenderService::protect_wikidot_compat_links(&mut wikitext, &settings);

    assert_eq!(links.len(), 1);
    assert_ne!(links[0].marker, "WIKIJUMPWIKIDOTCOMPATLINK0X");
    assert!(wikitext.contains(&links[0].marker));
    assert!(wikitext.contains("WIKIJUMPWIKIDOTCOMPATLINK0X"));

    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = RenderService::restore_protected_wikidot_compat_links(
        HtmlRender.render(&tree, &page_info, &settings).body,
        &links,
    );

    assert!(rendered.contains(r#"<a href="javascript:;">safe label</a>"#));
    assert!(
        rendered.contains(r#"<span class="WIKIJUMPWIKIDOTCOMPATLINK0X">hover</span>"#)
    );
    assert!(!rendered.contains(r#"<span class="<a name="#));
}

#[test]
fn named_anchor_candidates_inside_attributes_never_issue_compat_markers() {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "[[span class=\"[[# x onmouseover=alert(1) y]]\"]]",
        "hover",
        "[[/span]]",
    )
    .to_owned();

    let links = RenderService::protect_wikidot_compat_links(&mut wikitext, &settings);

    assert!(links.is_empty());
    assert!(wikitext.contains("[[# x onmouseover=alert(1) y]]"));

    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(rendered.contains("hover"), "{rendered}");
    assert!(!rendered.contains("onmouseover"));
    assert!(!rendered.contains(WIKIDOT_COMPAT_LINK_SENTINEL_PREFIX));
}

#[test]
fn protects_wikidot_wikipedia_links_before_ftml_parsing() {
    let page_info = fallback_test_page_info("scp-7243", "SCP-7243");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "\"Our Foundation\" of ",
        "[wikipedia:Canonical_bundle Canonical Bundle]",
        " DW17 Timeline Delta-Blue",
    )
    .to_owned();

    let links = RenderService::protect_wikidot_wikipedia_links(&mut wikitext, &settings);

    assert_eq!(links.len(), 1);
    assert!(wikitext.contains(WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX));
    assert!(!wikitext.contains("[wikipedia:Canonical_bundle"));

    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let mut html_output = HtmlRender.render(&tree, &page_info, &settings);
    html_output.body = RenderService::restore_protected_wikidot_wikipedia_links(
        html_output.body,
        &links,
    );
    RenderService::record_protected_wikidot_wikipedia_backlinks(
        &mut html_output.backlinks,
        &links,
    );

    assert!(html_output.body.contains(r#"<a href="https://en.wikipedia.org/wiki/Canonical_bundle" onclick="window.open(this.href, '_blank'); return false;">Canonical Bundle</a>"#));
    assert!(!html_output.body.contains("[wikipedia:Canonical_bundle"));
    assert_eq!(
        html_output.backlinks.external_links,
        vec![Cow::Borrowed(
            "https://en.wikipedia.org/wiki/Canonical_bundle"
        )],
    );
}

#[test]
fn wikipedia_link_restoration_only_replaces_issued_text_markers() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = "[wikipedia:Canonical_bundle Canonical Bundle]".to_owned();
    let links = RenderService::protect_wikidot_wikipedia_links(&mut wikitext, &settings);

    assert_eq!(links.len(), 1);
    let marker = &links[0].marker;
    let wrong_index = format!("{}9X", marker.strip_suffix("0X").unwrap());
    let legacy_marker = format!("{WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX}0X");
    let html = format!(
        r#"<span data-double=">{marker}" data-single='>{marker}'>{marker}</span>{wrong_index}{legacy_marker}"#,
    );

    let restored = RenderService::restore_protected_wikidot_wikipedia_links(html, &links);

    assert!(restored.contains(&format!(
        r#"<span data-double=">{marker}" data-single='>{marker}'>"#,
    )));
    assert!(restored.contains(&wrong_index));
    assert!(restored.contains(&legacy_marker));
    assert_eq!(restored.matches("<a href=").count(), 1);
}

#[test]
fn restores_dense_wikidot_wikipedia_links_without_repeated_scans() {
    const LINK_COUNT: usize = 10_000;

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = String::with_capacity(LINK_COUNT * 64);
    for index in 0..LINK_COUNT {
        wikitext.push_str(&format!(
            "[wikipedia:Canonical_bundle_{index} Canonical Bundle {index}]\n",
        ));
    }

    let links = RenderService::protect_wikidot_wikipedia_links(&mut wikitext, &settings);
    assert_eq!(links.len(), LINK_COUNT);

    let restored =
        RenderService::restore_protected_wikidot_wikipedia_links(wikitext, &links);

    assert_eq!(restored.matches("<a href=").count(), LINK_COUNT);
    assert!(!restored.contains(WIKIDOT_WIKIPEDIA_LINK_SENTINEL_PREFIX));
}

#[test]
fn renders_wikidot_wikipedia_links_without_language_split_and_verbatim_default_label() {
    assert_eq!(
        super::build_wikidot_wikipedia_link("it:Albert_Einstein", Some("Albert")).anchor,
        r#"<a href="https://en.wikipedia.org/wiki/it:Albert_Einstein" onclick="window.open(this.href, '_blank'); return false;">Albert</a>"#,
    );
    assert_eq!(
        super::build_wikidot_wikipedia_link("Canonical_bundle", None).anchor,
        r#"<a href="https://en.wikipedia.org/wiki/Canonical_bundle" onclick="window.open(this.href, '_blank'); return false;">Canonical_bundle</a>"#,
    );
}

/// Sealed live contract from issue #2576 (anonymous PagePreviewModule on
/// scp-wiki, 2026-10-19, record `list-wikipedia-links`): https on the fixed
/// host, no language-subdomain split, underscores preserved, explicit labels
/// passed through, and the recorded backlink follows the emitted href.
#[test]
fn renders_sealed_wikidot_wikipedia_link_shapes() {
    for (target, label, href, text) in [
        (
            "fr:Paris",
            Some("Paris"),
            "https://en.wikipedia.org/wiki/fr:Paris",
            "Paris",
        ),
        (
            "Rust_(lang)",
            None,
            "https://en.wikipedia.org/wiki/Rust_(lang)",
            "Rust_(lang)",
        ),
        (
            "Not_emitted",
            Some("Outside"),
            "https://en.wikipedia.org/wiki/Not_emitted",
            "Outside",
        ),
    ] {
        let link = super::build_wikidot_wikipedia_link(target, label);
        assert_eq!(link.href, href, "emitted href for {target:?}");
        assert!(
            link.anchor.contains(&format!(r#"<a href="{href}""#)),
            "anchor href for {target:?}: {}",
            link.anchor,
        );
        assert!(
            link.anchor.ends_with(&format!(">{text}</a>")),
            "anchor label for {target:?}: {}",
            link.anchor,
        );
    }
}

#[test]
fn leaves_wikidot_wikipedia_links_inside_literal_regions_unchanged() {
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut escaped = "@@[wikipedia:Canonical_bundle Canonical Bundle]@@".to_owned();
    let links = RenderService::protect_wikidot_wikipedia_links(&mut escaped, &settings);

    assert!(links.is_empty());
    assert_eq!(escaped, "@@[wikipedia:Canonical_bundle Canonical Bundle]@@",);

    let mut code = concat!(
        "[[code]]\n",
        "[wikipedia:Canonical_bundle Canonical Bundle]\n",
        "[[/code]]\n",
    )
    .to_owned();
    let links = RenderService::protect_wikidot_wikipedia_links(&mut code, &settings);

    assert!(links.is_empty());
    assert!(code.contains("[wikipedia:Canonical_bundle Canonical Bundle]"));
}

fn render_native_list_page_for_regression(
    source: &str,
    require_clean_parse: bool,
) -> String {
    let page_info = fallback_test_page_info("nav:top", "Top Bar");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(source),
            wikidot_compat_text: CompatTextFragments::new(source),
            wikitext: source.to_owned(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    assert!(!outer.compatibility_fallback);

    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    if require_clean_parse {
        assert!(errors.is_empty(), "{errors:#?}");
    }
    inner.protection.restore(|protection| {
        protection
            .compat_html()
            .restore(&HtmlRender.render(&tree, &page_info, &settings).body)
    })
}

fn collapse_html_whitespace(html: &str) -> String {
    html.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn long_bullet_lists_render_inline_syntax_like_wikidot() {
    let source = concat!(
        "* [*http://scp-jp.wikidot.com/example Example] -- by x\n",
        "* Murphy Law in... Type 3043 -- FOR MURDER!\n",
        "* All acroamatic material //in absentia// must be voided.\n",
        "* Source [http://example.com/a//b//c label]\n",
        "* Nested [[span class=\"outer\"]]a [[span class=\"inner\"]]b[[/span]] c[[/span]]\n",
        "* Safe [[span class=\"safe\" onclick=\"alert(1)\"]]span[[/span]]\n",
        "* Alarm clock of **{{normalcy}}**\n",
        "* **[HOMESCHOOLING]**\n",
    );
    let html =
        collapse_html_whitespace(&render_native_list_page_for_regression(source, false));

    for expected in [
        r#"<li><a href="http://scp-jp.wikidot.com/example" target="_blank">Example</a> &#8212; by x</li>"#,
        "<li>Murphy Law in&#8230; Type 3043 &#8212; FOR MURDER!</li>",
        "<li>All acroamatic material <em>in absentia</em> must be voided.</li>",
        r#"<li>Source <a href="http://example.com/a//b//c">label</a></li>"#,
        r#"<li>Nested <span class="outer">a <span class="inner">b</span> c</span></li>"#,
        r#"<li>Safe <span class="safe">span</span></li>"#,
        "<li>Alarm clock of <strong><tt>normalcy</tt></strong></li>",
        "<li><strong>[HOMESCHOOLING]</strong></li>",
    ] {
        assert!(html.contains(expected), "{expected}\n{html}");
    }
    assert!(html.starts_with("<ul> <li>"), "{html}");
    assert!(!html.contains("onclick"), "{html}");
    assert!(!html.contains("data-wikijump"), "{html}");
}

#[test]
fn seeded_topbar_ios_cache_notification_has_no_literal_div_markers() {
    let html = render_wikidot_page_body_with_compat_restore(include_str!(
        "../../../../seeder/scp-topbar.ftml"
    ));

    assert!(
        html.contains(r#"<div class="side-block ios-cache-issue-notification">"#),
        "{html}"
    );
    assert!(!html.contains("[[div_"), "{html}");
    assert!(!html.contains("[[/div]]"), "{html}");
}

#[test]
fn nested_top_bar_lists_keep_wikidot_server_markup() {
    let source = concat!(
        "[[div class=\"top-bar\"]]\n",
        "* About\n",
        " * [[[about-the-scp-foundation|About Us]]]\n",
        " * [[[faq|FAQ]]]\n",
        "* Community\n",
        " * [[[news|Site News]]]\n",
        "* Item 3\n",
        "* Item 4\n",
        "* Item 5\n",
        "* Item 6\n",
        "* Item 7\n",
        "* Item 8\n",
        "[[/div]]",
    );
    let html =
        collapse_html_whitespace(&render_native_list_page_for_regression(source, true));

    assert!(
        html.contains(concat!(
            r#"<div class="top-bar"><ul> <li>About <ul> "#,
            r#"<li><a href="/about-the-scp-foundation">About Us</a></li> "#,
            r#"<li><a href="/faq">FAQ</a></li> </ul> </li> <li>Community <ul> "#,
        )),
        "{html}"
    );
    assert!(!html.contains("javascript:"), "{html}");
    assert!(!html.contains("<p>"), "{html}");
    assert!(!html.contains("data-wikijump"), "{html}");
}

#[test]
fn indented_list_markers_after_a_block_stay_literal_in_long_runs() {
    let mut source = String::from("Paragraph.\n\n");
    for index in 0..8 {
        source.push_str(&format!(" * item {index}\n"));
    }
    let html = render_native_list_page_for_regression(&source, false);

    assert!(!html.contains("<ul"), "{html}");
    assert!(html.contains("* item 0"), "{html}");
}

#[test]
fn deeply_indented_list_items_stay_bounded() {
    let mut source = String::from("* Root\n");
    source.push_str(&" ".repeat(576));
    source.push_str("* Deep child\n");
    for index in 0..8 {
        source.push_str(&format!("* Item {index}\n"));
    }

    ftml::reset_work();
    ftml::work::observe_input(source.len());
    let html = render_native_list_page_for_regression(&source, false);

    assert!(
        ftml::work_within_linear_bound(256, 4096),
        "work {} exceeded linear bound for {} input bytes",
        ftml::work_units(),
        ftml::input_bytes(),
    );
    assert!(html.contains("Root"), "{html}");
    assert!(html.contains("Item 7"), "{html}");
}

#[test]
fn does_not_leak_long_native_list_markers_for_unclosed_or_aliased_inline_scopes() {
    let items = concat!(
        "* One\n",
        "* Two\n",
        "* Three\n",
        "* Four\n",
        "* Five\n",
        "* Six\n",
        "* Seven\n",
        "* Eight\n",
    );

    for (name, source) in [
        ("unclosed hidden", format!("[[hidden]]\n{items}")),
        ("bold alias", format!("[[bold]]\n{items}[[/b]]")),
        (
            "anchor score suffix",
            format!("[[a_ href=\"/target\"]]\n{items}[[/a]]"),
        ),
        (
            "starred anchor",
            format!("[[*a href=\"/target\"]]\n{items}[[/a]]"),
        ),
        (
            "starred anchor alias",
            format!("[[*anchor href=\"/target\"]]\n{items}[[/a]]"),
        ),
        (
            "spaced starred anchor",
            format!("[[* a href=\"/target\"]]\n{items}[[/a]]"),
        ),
        (
            "spaced starred anchor alias",
            format!("[[* anchor href=\"/target\"]]\n{items}[[/a]]"),
        ),
    ] {
        let restored = render_native_list_page_for_regression(&source, false);
        assert!(
            !restored.contains("WIKIJUMPWIKIDOTCOMPATHTML"),
            "scope: {name}; html: {restored}"
        );
        assert!(
            !restored.contains(r#"data-wikijump-compat-list="1""#),
            "scope: {name}; html: {restored}"
        );
    }
}

#[test]
fn leaves_many_unclosed_native_list_wikidot_spans_literal() {
    let mut item = String::from("attack ");
    for _ in 0..20_000 {
        item.push_str(r#"[[span class="safe"]]"#);
    }
    item.push_str("text");

    ftml::reset_work();
    ftml::work::observe_input(item.len());
    let rendered = render_native_list_inline_wikidot_spans(&item);

    assert!(
        ftml::work_within_linear_bound(256, 4096),
        "work {} exceeded linear bound for {} input bytes",
        ftml::work_units(),
        ftml::input_bytes(),
    );
    assert!(rendered.starts_with(r#"attack [[span class="safe"]]"#));
    assert!(rendered.ends_with("text"));
    assert!(!rendered.contains("<span"));
}

#[test]
fn leaves_an_unterminated_native_list_span_opener_literal() {
    let rendered = render_native_list_inline_wikidot_spans("prefix [[span");

    assert_eq!(rendered, "prefix [[span");
}

#[test]
fn resolves_parser_functions_only_outside_literal_regions() {
    let source = concat!(
        "[[code]]\n[[#expr 1+1]]\n[[/code]]\n",
        "@@[[#ifexpr 1 | escaped | hidden]]@@\n",
        "[[html]]\n[[#expr 2+2]]\n[[/html]]\n",
        "[!-- [[#expr 3+3]] --]\n",
        "<code>[[#expr 4+4]]</code>\n",
        "[[#ifexpr 1 | resolved | hidden]] [[#expr 5+5]]",
    );

    let restored = RenderService::resolve_wikidot_parser_functions(source);

    assert_eq!(
        restored,
        concat!(
            "[[code]]\n[[#expr 1+1]]\n[[/code]]\n",
            "@@[[#ifexpr 1 | escaped | hidden]]@@\n",
            "[[html]]\n[[#expr 2+2]]\n[[/html]]\n",
            "[!-- 6 --]\n",
            "<code>8</code>\n",
            "resolved 10",
        )
    );
}

#[test]
fn list_pages_parser_function_boundary_preserves_literal_examples() {
    let signed = concat!(
        "@@[[#ifexpr -3 > -1 | + | - ]][[#expr abs(-3)]]@@ ",
        "[[#ifexpr -3 > -1 | + | - ]][[#expr abs(-3)]]",
    );
    let signed = RenderService::resolve_wikidot_parser_functions(signed);
    assert_eq!(
        signed,
        "@@[[#ifexpr -3 > -1 | + | - ]][[#expr abs(-3)]]@@ -3"
    );

    let numeric = concat!(
        "[[code]]\n[[#ifexpr 2 > 1 | code | hidden]]\n[[/code]] ",
        "[[#ifexpr 2 > 1 | visible | hidden]]",
    );
    assert_eq!(
        RenderService::resolve_wikidot_parser_functions(numeric),
        "[[code]]\n[[#ifexpr 2 > 1 | code | hidden]]\n[[/code]] visible"
    );
}

#[test]
fn resolves_literal_wikidot_simple_if_before_ftml_parsing() {
    let mut source = "[[div class=\"[[#if 1 | folded | unfolded ]] [[#if 0 | inactive | active ]]\"]]\nbody\n[[/div]]".to_owned();
    let page_info = fallback_test_page_info("conditional", "Conditional");

    prepare_test_wikidot_conditionals(&mut source, &page_info);

    assert_eq!(source, "[[div class=\"folded active\"]]\nbody\n[[/div]]");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    ftml::preprocess_for_layout(&mut source, settings.layout);
    let tokens = ftml::tokenize(&source);
    let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn direct_root_source_unwraps_unbound_dynamic_iftags() {
    let mut source =
        "before [[ift{$mode}gs +theme]]root[[/ift{$mode}gs]] after".to_owned();
    let page_info = fallback_test_page_info("root", "Root");

    prepare_test_wikidot_conditionals_before_include_expansion(&mut source, &page_info);

    assert_eq!(source, "before root after");
}

#[test]
fn direct_inactive_iftags_closes_before_unclosed_code() {
    let mut source =
        "[[iftags +missing]]\n[[code]]\n[[/iftags]]\nunclosed code".to_owned();
    let page_info = fallback_test_page_info("root", "Root");

    prepare_test_wikidot_conditionals_before_include_expansion(&mut source, &page_info);
    prepare_test_wikidot_conditionals(&mut source, &page_info);

    assert_eq!(source, "\nunclosed code");

    let rendered = render_wikidot_conditionals_with_tags(&source, &[]);
    assert!(rendered.contains("unclosed code"), "{rendered}");
    assert!(!rendered.contains("[[iftags"), "{rendered}");
    assert!(!rendered.contains("[[code]]"), "{rendered}");
}

#[test]
fn direct_balanced_iftags_without_includes_are_evaluated_by_ftml() {
    let source = concat!(
        "[[iftags +missing]]\n",
        "hidden\n",
        "[[/iftags]]\n",
        "visible",
    );

    let rendered = render_wikidot_conditionals_with_tags(source, &[]);

    assert!(!rendered.contains("hidden"), "{rendered}");
    assert!(rendered.contains("visible"), "{rendered}");
}

#[test]
fn bodyless_module_does_not_take_a_later_modules_closer() {
    let css = "[[module CSS]]\n.x { color: red; }\n[[/module]]\n";
    for module in ["Rate", "PageTree"] {
        for later in [css, ""] {
            let source = format!(
                "[[iftags +component]]\nDOCS-SHOULD-HIDE\n[[module {module}]]\n[[/iftags]]\n{later}AFTER-MARK",
            );
            for (tags, shown) in [(&[][..], false), (&["component"][..], true)] {
                let mut prepared = source.clone();
                let page_info = ftml::data::PageInfo {
                    tags: tags.iter().map(|tag| Cow::Borrowed(*tag)).collect(),
                    ..fallback_test_page_info("root", "Root")
                };
                prepare_test_wikidot_conditionals_before_include_expansion(
                    &mut prepared,
                    &page_info,
                );
                prepare_test_wikidot_conditionals(&mut prepared, &page_info);

                assert!(
                    !prepared.contains("iftags"),
                    "{module} {tags:?}: {prepared}"
                );
                assert_eq!(
                    prepared.contains("DOCS-SHOULD-HIDE"),
                    shown,
                    "{module} {tags:?}: {prepared}",
                );
                assert_eq!(
                    prepared.contains(&format!("[[module {module}]]")),
                    shown,
                    "{module} {tags:?}: {prepared}",
                );
                assert!(
                    prepared.ends_with(&format!("{later}AFTER-MARK")),
                    "{prepared}"
                );
            }
        }
    }
}

#[test]
fn direct_theme_source_drops_unbound_empty_nested_iftags() {
    let mut source = concat!(
        ">[[ift{$mode}gs -override]]\n",
        ">[[iftags]]\n",
        "theme css\n",
        ">[[/iftags]]\n",
        ">[[/ift{$mode}gs]]",
    )
    .to_owned();
    let mut page_info = fallback_test_page_info("direct-theme", "Direct theme");
    page_info.category = Some(Cow::Borrowed("theme"));

    prepare_test_wikidot_conditionals_before_include_expansion(&mut source, &page_info);

    assert_eq!(source, "");
}

#[test]
fn direct_component_source_unwraps_balanced_and_preserves_malformed_dynamic_iftags() {
    let mut source =
        "[[ift{$mode}gs +component]]component body[[/ift{$mode}gs]]".to_owned();
    let mut page_info = fallback_test_page_info("direct-component", "Direct component");
    page_info.category = Some(Cow::Borrowed("component"));

    prepare_test_wikidot_conditionals(&mut source, &page_info);

    assert_eq!(source, "component body");

    let mut malformed =
        "[[ift{$mode}gs +component]]component body[[/ift{$other}gs]]".to_owned();
    let expected = malformed.clone();
    prepare_test_wikidot_conditionals(&mut malformed, &page_info);
    assert_eq!(malformed, expected);
}

#[test]
fn parser_functions_apply_first_closer_before_include_collection() {
    let mut source = concat!(
        "[[#if 0 | [[include component:hidden-if]] | ",
        "[[include component:visible-if]] ]]\n",
        "[[#if aroace | [[include component:visible-string]] | ",
        "[[include component:hidden-string]] ]]\n",
        "[[#if {$code} | [[include component:visible-placeholder]] | ",
        "[[include component:hidden-placeholder]] ]]\n",
        "[[#ifexpr 2 > 1 | [[include component:visible-ifexpr]] | ",
        "[[include component:hidden-ifexpr]] ]]\n",
    )
    .to_owned();
    let page_info = fallback_test_page_info("conditional", "Conditional");

    prepare_test_wikidot_conditionals(&mut source, &page_info);

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut includes = Vec::new();
    ftml::include(
        &source,
        &settings,
        CollectingIncluder {
            includes: &mut includes,
            language: "en",
        },
        include_error,
    )
    .expect("selected includes should remain valid include syntax");

    assert_eq!(
        includes
            .iter()
            .map(|include| include.page_ref().page())
            .collect::<Vec<_>>(),
        [
            "component:visible-string",
            "component:visible-placeholder",
            "component:visible-ifexpr",
        ],
    );
    assert_eq!(
        source,
        concat!(
            " | [[include component:visible-if]] ]]\n",
            "[[include component:visible-string | ",
            "[[include component:hidden-string]] ]]\n",
            "[[include component:visible-placeholder | ",
            "[[include component:hidden-placeholder]] ]]\n",
            "[[include component:visible-ifexpr | ",
            "[[include component:hidden-ifexpr]] ]]\n",
        ),
    );
}

#[test]
fn include_argument_pipes_are_collected_before_parser_function_evaluation() {
    let mut source =
        "[[include component:conditional |x=[[#if 1 | 1 | 0 ]]|n=1]]".to_owned();
    let page_info = fallback_test_page_info("conditional", "Conditional");

    prepare_test_wikidot_conditionals_before_include_expansion(&mut source, &page_info);

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut includes = Vec::new();
    ftml::include(
        &source,
        &settings,
        CollectingIncluder {
            includes: &mut includes,
            language: "en",
        },
        include_error,
    )
    .expect("include argument grammar should run before parser functions");

    assert_eq!(includes.len(), 1);
    assert_eq!(
        includes[0].variables().get("x").map(Cow::as_ref),
        Some("[[#if 1"),
    );
    assert_eq!(includes[0].variables().get("n").map(Cow::as_ref), Some("1"),);
}

#[test]
fn parser_functions_open_wikidot_comment_delimiters_before_ftml() {
    let mut source = concat!(
        "[!-- [[#if aroace | --] |  ]]OMEGA_TRUE[!-- --]\n",
        "[!-- [[#if 0 | --] |  ]]OMEGA_FALSE[!-- --]\n",
        "[!-- [[#expr 1+1]] OMEGA_COMMENT --]\n",
        "OMEGA_AFTER",
    )
    .to_owned();
    let page_info = fallback_test_page_info("conditional", "Conditional");

    prepare_test_wikidot_conditionals(&mut source, &page_info);
    ftml::preprocess_for_layout(&mut source, Layout::Wikidot);
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokens = ftml::tokenize(&source);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(html.contains("OMEGA_TRUE"), "{html}");
    assert!(html.contains("OMEGA_AFTER"), "{html}");
    for hidden in ["OMEGA_FALSE", "OMEGA_COMMENT", "[[#expr"] {
        assert!(!html.contains(hidden), "{hidden}: {html}");
    }
}

#[test]
fn render_preparation_resolves_generated_simple_if_with_link_branch() {
    let page_info = fallback_test_page_info("conditional", "Conditional");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikitext: concat!(
                "[[div class=\"colmod-block\"]]\n",
                "[[div]]link[[#if 0 | | [# fallback] ]][[/div]]\n",
                "[[/div]]",
            )
            .to_owned(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
            wikidot_compat_html: CompatHtmlFragments::new(""),
            wikidot_compat_text: CompatTextFragments::new(""),
        },
        &page_info,
        &settings,
    );

    assert!(!outer.wikitext.contains("[[#if"));
    assert!(
        outer.wikitext.contains("[[div]]link[[/div]]"),
        "{}",
        outer.wikitext
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    assert!(!inner.wikitext.contains("[[#if"));
    let tokens = ftml::tokenize(&inner.wikitext);
    let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    // The generated single-line [[div]] stays literal on live Wikidot
    // (its opener does not end its line), so the parse reports that
    // head's block-div failure plus fallback errors for the literal
    // tokens, and nothing else.
    assert_eq!(
        errors
            .iter()
            .filter(|error| error.rule() == "block-div")
            .count(),
        1,
        "{errors:#?}",
    );
    assert!(
        errors
            .iter()
            .all(|error| matches!(error.rule(), "block-div" | "fallback")),
        "{errors:#?}",
    );
    inner.protection.restore(|_| ());
}

#[test]
fn wikidot_japanese_corrections_locale_localizes_ftml_footnotes() {
    let mut page_info =
        fallback_test_page_info("localized-footnote", "Localized footnote");
    page_info.language = Cow::Borrowed(locale_for_ftml("ja-corrections"));
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = "本文[[footnote]]注記[[/footnote]]".to_owned();
    ftml::preprocess_for_layout(&mut wikitext, settings.layout);
    let tokens = ftml::tokenize(&wikitext);
    let result = ftml::parse(&tokens, &page_info, &settings);
    let (tree, _) = result.into();
    let rendered = HtmlRender.render(&tree, &page_info, &settings).body;

    assert!(
        rendered.contains(
            r#"<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;" class="footnoteref""#
        ),
        "{rendered}"
    );
    assert!(
        rendered
            .contains(r#"<div class="footnotes-footer"><div class="title">脚注</div>"#),
        "{rendered}"
    );

    assert!(rendered.contains(r#"<div class="footnote-footer" id="footnote-1">"#));
    assert!(rendered.contains(
        r#"onclick="WIKIDOT.page.utils.scrollToReference('footnoteref-1')">1</a>. 注記"#
    ));
    assert_eq!(rendered.matches("注記").count(), 1);
    assert!(!rendered.contains("wj-footnote"));
    assert!(!rendered.contains(">Footnotes<"));
}

#[test]
fn restores_wikidot_ta_badge_default_classes_after_render() {
    let html = concat!(
        r#"<div class="bg-frame bg-shadow-{$bg-shadow} plate-shadow-{$plate-shadow}">"#,
        r#"<div class="item-mobile-mode-{$item-mobile-mode} item-align-{$item-align}">"#,
        r#"<a class="{$badge-top-link}" href="{$badge-top-link}"></a>"#,
        r#"<a class="{$badge-right-link}" href="{$badge-right-link}"></a>"#,
        r#"<a class="{$badge-left-link}" href="{$badge-left-link}"></a>"#,
        r#"<a class="{$item-lt-link}" href="{$item-lt-link}"></a>"#,
        r#"<a class="{$item-lc-link}" href="{$item-lc-link}"></a>"#,
        r#"<a class="{$item-lb-link}" href="{$item-lb-link}"></a>"#,
        r#"<a class="{$item-rt-link}" href="{$item-rt-link}"></a>"#,
        r#"<a class="{$item-rc-link}" href="{$item-rc-link}"></a>"#,
        r#"<a class="{$item-rb-link}" href="{$item-rb-link}"></a>"#,
        "</div></div>",
    );

    let restored = RenderService::restore_wikidot_ta_badge_default_compatibility(html);

    assert_eq!(
        restored,
        concat!(
            r#"<div class="bg-frame bg-shadow-true plate-shadow-true">"#,
            r#"<div class="item-mobile-mode-true item-align-true">"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            r#"<a class="empty" href="empty"></a>"#,
            "</div></div>",
        ),
    );
}

#[test]
fn preserves_compact_ftml_dash_strikethrough_after_compat_cleanup() {
    let rendered =
        render_wikidot_page_body_after_compat_restore("before --removed-- after");

    assert_eq!(
        rendered,
        r#"<p>before <span style="text-decoration: line-through;">removed</span> after</p>"#
    );
}

#[test]
fn matches_live_wikidot_tag_predicate_matrix() {
    let tags = [Cow::Borrowed("alpha")];

    assert!(wikidot_tag_conditions_match("+alpha", &tags));
    assert!(!wikidot_tag_conditions_match("+beta", &tags));
    assert!(!wikidot_tag_conditions_match("-alpha", &tags));
    assert!(wikidot_tag_conditions_match("-beta", &tags));
    assert!(wikidot_tag_conditions_match("alpha beta", &tags));
    assert!(!wikidot_tag_conditions_match("beta gamma", &tags));
    assert!(!wikidot_tag_conditions_match("+alpha +beta", &tags));
    assert!(wikidot_tag_conditions_match("+alpha -beta", &tags));
    assert!(!wikidot_tag_conditions_match("+alpha -alpha", &tags));
    assert!(!wikidot_tag_conditions_match("", &tags));
    assert!(!wikidot_tag_conditions_match("", &[]));
    assert!(wikidot_tag_conditions_match("-", &tags));
}

#[test]
fn resolves_parser_generated_iftags_predicates_before_tag_matching() {
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("alpha")],
        ..fallback_test_page_info("tagged-page", "Tagged Page")
    };
    let mut wikitext = concat!(
        "[[iftags [[#ifexpr 1 == 1 | - ]]]]\n",
        "OMEGA_TRUE_MINUS\n",
        "[[/iftags]]\n",
        "[[iftags [[#ifexpr 1 == 0 | - ]]]]\n",
        "OMEGA_FALSE_EMPTY\n",
        "[[/iftags]]\n",
        "[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]\n",
        "OMEGA_TRUE_ALPHA\n",
        "[[/iftags]]\n",
        "[[iftags [[#ifexpr 1 == 0 | +alpha | +beta ]]]]\n",
        "OMEGA_FALSE_BETA\n",
        "[[/iftags]]\n",
        "[[iftags [[#if 1 | alpha beta | +gamma ]]]]\n",
        "OMEGA_BARE_OR\n",
        "[[/iftags]]\n",
        "[[iftags [[#if 0 | +gamma | -alpha ]]]]\n",
        "OMEGA_FALSE_MINUS_ALPHA\n",
        "[[/iftags]]\n",
    )
    .to_owned();

    prepare_test_wikidot_conditionals_before_include_expansion(&mut wikitext, &page_info);

    for visible in ["OMEGA_TRUE_MINUS", "OMEGA_TRUE_ALPHA", "OMEGA_BARE_OR"] {
        assert!(wikitext.contains(visible), "{visible}: {wikitext}");
    }
    for hidden in [
        "OMEGA_FALSE_EMPTY",
        "OMEGA_FALSE_BETA",
        "OMEGA_FALSE_MINUS_ALPHA",
    ] {
        assert!(!wikitext.contains(hidden), "{hidden}: {wikitext}");
    }
    assert!(!wikitext.contains("[[iftags"), "{wikitext}");
    assert!(!wikitext.contains("[[#if"), "{wikitext}");
}

#[test]
fn authored_and_generated_empty_iftags_specs_are_both_hidden() {
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("alpha")],
        ..fallback_test_page_info("tagged-page", "Tagged Page")
    };
    let mut wikitext = concat!(
        "[[iftags]]\n",
        "AUTHORED_BARE_TAGGED\n",
        "[[/iftags]]\n",
        "[[iftags [[#ifexpr 1 == 0 | - ]]]]\n",
        "GENERATED_EMPTY_TAGGED\n",
        "[[/iftags]]\n",
        "[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]\n",
        "GENERATED_ALPHA_TAGGED\n",
        "[[/iftags]]\n",
    )
    .to_owned();

    prepare_test_wikidot_conditionals_before_include_expansion(&mut wikitext, &page_info);

    assert!(!wikitext.contains("AUTHORED_BARE_TAGGED"), "{wikitext}");
    assert!(!wikitext.contains("GENERATED_EMPTY_TAGGED"), "{wikitext}");
    assert!(wikitext.contains("GENERATED_ALPHA_TAGGED"), "{wikitext}");
    assert!(!wikitext.contains("[[iftags"), "{wikitext}");
    assert!(!wikitext.contains("generated-spec"), "{wikitext}");
}

#[test]
fn authored_bare_iftags_stays_closed_on_a_tagless_page_in_preparation() {
    let page_info = fallback_test_page_info("plain-page", "Plain Page");
    let mut wikitext = concat!(
        "[[iftags]]\n",
        "AUTHORED_BARE_UNTAGGED\n",
        "[[/iftags]]\n",
        "[[iftags [[#ifexpr 1 == 1 | - ]]]]\n",
        "GENERATED_MINUS_UNTAGGED\n",
        "[[/iftags]]\n",
    )
    .to_owned();

    prepare_test_wikidot_conditionals_before_include_expansion(&mut wikitext, &page_info);

    assert!(!wikitext.contains("AUTHORED_BARE_UNTAGGED"), "{wikitext}");
    assert!(wikitext.contains("GENERATED_MINUS_UNTAGGED"), "{wikitext}");
    assert!(!wikitext.contains("[[iftags"), "{wikitext}");
}

#[test]
fn parser_generated_name_and_bracket_fragments_form_iftags_boundaries() {
    for (source, body) in [
        (
            concat!(
                "[[if[[#if 1 | tags +alpha | tags +beta]]]]\n",
                "OMEGA_KEYWORD_OPENER\n",
                "[[/iftags]]\n",
                "OMEGA_AFTER",
            ),
            "OMEGA_KEYWORD_OPENER",
        ),
        (
            concat!(
                "[[iftags +alpha]]\n",
                "OMEGA_KEYWORD_CLOSER\n",
                "[[/if[[#if 1 | tags | nope]]]]\n",
                "OMEGA_AFTER",
            ),
            "OMEGA_KEYWORD_CLOSER",
        ),
        (
            concat!(
                "[[iftags +alpha[[#if 1 | ] | X]]]\n",
                "OMEGA_RIGHT_BRACKET_OPENER\n",
                "[[/iftags]]\n",
                "OMEGA_AFTER",
            ),
            "OMEGA_RIGHT_BRACKET_OPENER",
        ),
        (
            concat!(
                "[[iftags +alpha]]\n",
                "OMEGA_LEFT_BRACKET_CLOSER\n",
                "[[[#if 1 | [/iftags | [/div]]]]\n",
                "OMEGA_AFTER",
            ),
            "OMEGA_LEFT_BRACKET_CLOSER",
        ),
    ] {
        for (tags, active) in [(&["alpha"][..], true), (&[][..], false)] {
            let html = render_wikidot_conditionals_with_tags(source, tags);

            assert_eq!(html.contains(body), active, "{source:?}: {html}");
            assert!(html.contains("OMEGA_AFTER"), "{source:?}: {html}");
            assert!(!html.contains("[[#if"), "{source:?}: {html}");
            assert!(!html.contains("[[iftags"), "{source:?}: {html}");
            assert!(!html.contains("[[/iftags]]"), "{source:?}: {html}");
        }
    }
}

#[test]
fn parser_generated_boundaries_participate_in_partial_iftags_recovery() {
    for source in [
        concat!(
            "[[iftags +alpha]]\n",
            "OMEGA_OUTER\n",
            "[[if[[#if 1 | tags +beta | tags +gamma]]]]\n",
            "OMEGA_INNER\n",
            "[[/iftags]]\n",
            "OMEGA_AFTER",
        ),
        concat!(
            "[[iftags +alpha]]\n",
            "OMEGA_OUTER\n",
            "[[iftags +beta]]\n",
            "OMEGA_INNER\n",
            "[[/if[[#if 1 | tags | nope]]]]\n",
            "OMEGA_AFTER",
        ),
    ] {
        let active = render_wikidot_conditionals_with_tags(source, &["alpha"]);
        assert!(active.contains("OMEGA_OUTER"), "{active}");
        assert!(active.contains("OMEGA_INNER"), "{active}");
        assert!(active.contains("[[iftags +beta]]"), "{active}");
        assert!(active.contains("OMEGA_AFTER"), "{active}");
        assert!(!active.contains("[[#if"), "{active}");
        assert!(!active.contains("[[/iftags]]"), "{active}");

        let inactive = render_wikidot_conditionals_with_tags(source, &[]);
        assert!(!inactive.contains("OMEGA_OUTER"), "{inactive}");
        assert!(!inactive.contains("OMEGA_INNER"), "{inactive}");
        assert!(!inactive.contains("[[iftags"), "{inactive}");
        assert!(inactive.contains("OMEGA_AFTER"), "{inactive}");
        assert!(!inactive.contains("[[#if"), "{inactive}");
        assert!(!inactive.contains("[[/iftags]]"), "{inactive}");
    }
}

#[test]
fn parser_generated_partial_recovery_preserves_native_quote_depth() {
    for (source, depth) in [
        (
            concat!(
                "> [[iftags +alpha]]\n",
                "> OMEGA_OUTER\n",
                "> [[iftags +beta]]\n",
                "> OMEGA_INNER\n",
                "> [[/if[[#if 1 | tags | nope]]]]\n",
                "OMEGA_AFTER",
            ),
            1,
        ),
        (
            concat!(
                ">> [[iftags +alpha]]\n",
                ">> OMEGA_OUTER\n",
                ">> [[if[[#if 1 | tags +beta | tags +gamma]]]]\n",
                ">> OMEGA_INNER\n",
                ">> [[/iftags]]\n",
                "OMEGA_AFTER",
            ),
            2,
        ),
    ] {
        let active = render_wikidot_conditionals_with_tags(source, &["alpha"]);
        assert!(active.contains("OMEGA_OUTER"), "{active}");
        assert!(active.contains("OMEGA_INNER"), "{active}");
        assert!(active.contains("OMEGA_AFTER"), "{active}");
        assert_eq!(active.matches("<blockquote>").count(), depth, "{active}");
        assert!(!active.contains("[[#if"), "{active}");
        assert!(!active.contains("[[/iftags]]"), "{active}");

        let inactive = render_wikidot_conditionals_with_tags(source, &[]);
        assert!(!inactive.contains("OMEGA_OUTER"), "{inactive}");
        assert!(!inactive.contains("OMEGA_INNER"), "{inactive}");
        assert!(inactive.contains("OMEGA_AFTER"), "{inactive}");
        assert_eq!(inactive.matches("<blockquote>").count(), 0, "{inactive}");
        assert!(!inactive.contains("[[#if"), "{inactive}");
        assert!(!inactive.contains("[[/iftags]]"), "{inactive}");
    }
}

#[test]
fn preserves_parser_generated_iftags_inside_literal_regions() {
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("alpha")],
        ..fallback_test_page_info("tagged-page", "Tagged Page")
    };
    let mut wikitext = concat!(
        "[[code]]\n",
        ">[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]\n",
        "OMEGA_CODE_BODY\n",
        ">[[/iftags]]\n",
        "[[/code]]\n",
        "@@[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]",
        "OMEGA_ESCAPE_BODY[[/iftags]]@@\n",
        "> [[raw]]\n",
        "> [[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]\n",
        "> OMEGA_RAW_BODY\n",
        "> [[/iftags]]\n",
        "> [[/raw]]\n",
        "[!-- [[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]",
        "OMEGA_COMMENT_BODY[[/iftags]] --]\n",
        "[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]",
        "OMEGA_VISIBLE_BODY[[/iftags]]\n",
    )
    .to_owned();

    prepare_test_wikidot_conditionals(&mut wikitext, &page_info);

    for literal in [
        ">[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]",
        "OMEGA_CODE_BODY",
        "@@[[iftags [[#ifexpr 1 == 1 | +alpha | +beta ]]]]",
        "OMEGA_ESCAPE_BODY",
        "> [[iftags +alpha]]",
        "OMEGA_RAW_BODY",
    ] {
        assert!(wikitext.contains(literal), "{literal}: {wikitext}");
    }
    assert!(
        wikitext.contains("[!-- [[iftags +alpha]]OMEGA_COMMENT_BODY[[/iftags]] --]"),
        "{wikitext}",
    );
    assert!(wikitext.contains("OMEGA_VISIBLE_BODY"), "{wikitext}");
}

#[test]
fn resolves_empty_and_empty_negative_iftags_like_saved_wikidot() {
    let page_info = fallback_test_page_info("tagged-page", "Tagged Page");
    let mut wikitext = concat!(
        "[[iftags]]OMEGA_NO_ARGUMENT[[/iftags]]\n",
        "[[iftags -]]OMEGA_EMPTY_NEGATIVE[[/iftags]]\n",
    )
    .to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert_eq!(wikitext, "\nOMEGA_EMPTY_NEGATIVE\n");
}

#[test]
fn hides_no_argument_iftags_on_a_tagged_page_like_saved_wikidot() {
    let mut page_info = fallback_test_page_info("tagged-page", "Tagged Page");
    page_info.tags = vec![Cow::Borrowed("essay"), Cow::Borrowed("_cc")];
    let mut wikitext = "[[iftags]]OMEGA_NO_ARGUMENT[[/iftags]]\n".to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert_eq!(wikitext, "\n");
}

#[test]
fn resolves_single_line_wikidot_iftags_fragments_in_source() {
    let page_info = ftml::data::PageInfo {
        page: Cow::Borrowed("some-page"),
        category: None,
        site: Cow::Borrowed("sandbox"),
        title: Cow::Borrowed("A page"),
        alt_title: None,
        score: ftml::data::ScoreValue::Float(0.0),
        tags: vec![Cow::Borrowed("active")],
        language: Cow::Borrowed("default"),
    };
    let mut wikitext = concat!(
        "[[div_ [[iftags +missing]]style=\"display: flex;\"[[/iftags]] class=\"Dendo\"]]\n",
        "[[/div]]\n",
        "[[span class=\"[[iftags +active]]visible[[/iftags]] [[iftags +missing]]hidden[[/iftags]]\"]]body[[/span]]\n",
        "[[iftags +missing]]\n",
        "multiline\n",
        "[[/iftags]]\n",
    )
    .to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert!(wikitext.contains("[[div_  class=\"Dendo\"]]"));
    assert!(wikitext.contains("[[span class=\"visible \"]]body[[/span]]"));
    assert!(!wikitext.contains("multiline"));
    assert!(!wikitext.contains("display: flex"));
    assert!(!wikitext.contains("hidden"));
}

#[test]
fn prepares_wikidot_unicode_iftags_component_with_cross_closed_collapsible() {
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("theme")],
        language: Cow::Borrowed("ja-JP"),
        ..fallback_test_page_info("ashes-to-ashes", "Ashes to Ashes")
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let source = concat!(
        "[[iftags +コンポーネント]]documentation[[/iftags]]\n",
        "[[div [[iftags -コンポーネント]]style=\"display: none\"[[/iftags]]]]\n",
        "-----\n",
        "[[collapsible show=\"+ show\" hide=\"- hide\"]]\n",
        "[[module CSS show=\"true\"]]\n",
        ".example { color: red; }\n",
        "[[/module]]\n",
        "[[/div]]\n",
        "[[/collapsible]]\n",
    )
    .to_owned();
    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(&source),
            wikidot_compat_text: CompatTextFragments::new(&source),
            wikitext: source,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        &page_info,
        &settings,
    );
    let prepared = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&prepared.wikitext);
    let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();

    assert!(errors.is_empty(), "{errors:#?}\n{}", prepared.wikitext);
    prepared.protection.restore(|_| ());
}

#[test]
fn preserves_wikidot_properly_nested_div_collapsible_markers() {
    let mut source = concat!(
        "[[div class=\"outer\"]]\n",
        "[[collapsible show=\"show\" hide=\"hide\"]]\n",
        "outer body\n",
        "[[/collapsible]]\n",
        "[[/div]]\n",
        "[[collapsible show=\"show\" hide=\"hide\"]]\n",
        "[[div class=\"inner\"]]\n",
        "inner body\n",
        "[[/div]]\n",
        "[[/collapsible]]\n",
        "[[code]]\n",
        "[[div]]\n",
        "[[collapsible]]\n",
        "[[/div]]\n",
        "[[/collapsible]]\n",
        "[[/code]]\n",
    )
    .to_owned();
    let expected = source.clone();

    RenderService::normalize_wikidot_cross_closed_div_collapsibles(&mut source);

    assert_eq!(source, expected);
}

#[test]
fn resolves_simple_multiline_wikidot_iftags_blocks_in_source() {
    let page_info = fallback_test_page_info("black-queen-hub", "Black Queen Hub");
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("theme")],
        ..page_info
    };
    let mut wikitext = concat!(
        "before\n",
        "[[iftags -component]]\n",
        "[[module css]]\n.a { color: red; }\n[[/module]]\n",
        "[[/iftags]]\n",
        "[[iftags +component]]\n",
        "documentation\n",
        "[[/iftags]]\n",
        "after\n",
    )
    .to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert!(wikitext.contains("[[module css]]"));
    assert!(wikitext.contains(".a { color: red; }"));
    assert!(!wikitext.contains("documentation"));
    assert!(!wikitext.contains("[[iftags"));
    assert!(!wikitext.contains("[[/iftags]]"));
}

#[test]
fn resolves_active_compound_multiline_wikidot_iftags_blocks_in_source() {
    let page_info = fallback_test_page_info("black-highlighter-theme", "BHL");
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("theme")],
        ..page_info
    };
    let mut wikitext = concat!(
        "before\n",
        "[[iftags +theme -nobhl]]\n",
        "[[module css]]\n.a { color: red; }\n[[/module]]\n",
        "[[/iftags]]\n",
        "after\n",
    )
    .to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert!(wikitext.contains("[[module css]]"));
    assert!(wikitext.contains(".a { color: red; }"));
    assert!(!wikitext.contains("[[iftags"));
    assert!(!wikitext.contains("[[/iftags]]"));
}

#[test]
fn removes_inactive_compound_multiline_wikidot_iftags_blocks_in_source() {
    let page_info = fallback_test_page_info("scp-5516", "SCP-5516");
    let mut wikitext = concat!(
        "before\n",
        "[[iftags +theme -nobhl]]\n",
        "[[module css]]\n.a { color: red; }\n[[/module]]\n",
        "[[/iftags]]\n",
        "after\n",
    )
    .to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert!(wikitext.contains("before\n"));
    assert!(wikitext.contains("after\n"));
    assert!(!wikitext.contains("[[module css]]"));
    assert!(!wikitext.contains(".a { color: red; }"));
    assert!(!wikitext.contains("[[iftags"));
    assert!(!wikitext.contains("[[/iftags]]"));
}

#[test]
fn include_expansion_cleanup_removes_includes_in_inactive_wikidot_iftags_blocks() {
    let page_info = fallback_test_page_info("scp-5516", "SCP-5516");
    let mut wikitext = concat!(
        "before\n",
        "[[iftags +theme -nobhl]]\n",
        "[[include component:hidden]]\n",
        "[[/iftags]]\n",
        "[[include component:visible]]\n",
    )
    .to_owned();

    prepare_test_wikidot_conditionals_before_include_expansion(&mut wikitext, &page_info);

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut includes = Vec::new();
    ftml::include(
        &wikitext,
        &settings,
        CollectingIncluder {
            includes: &mut includes,
            language: "en",
        },
        include_error,
    )
    .expect("include collection should parse visible includes only");

    assert_eq!(includes.len(), 1);
    assert_eq!(
        includes[0].page_ref(),
        &PageRef::page_only("component:visible")
    );
    assert!(!wikitext.contains("component:hidden"));
}

#[test]
fn active_outer_preserves_nested_multiline_wikidot_iftags_literal() {
    let page_info = fallback_test_page_info("black-queen-hub", "Black Queen Hub");
    let mut wikitext = concat!(
        "[[iftags -component]]\n",
        "[[iftags +theme]]nested[[/iftags]]\n",
        "[[/iftags]]\n",
    )
    .to_owned();

    resolve_test_wikidot_iftags(&mut wikitext, &page_info);

    assert!(!wikitext.contains("[[iftags -component]]"));
    assert!(wikitext.contains("[[iftags +theme]]nested[[/iftags]]"));
}

#[test]
fn repeated_render_preparation_preserves_nested_iftags_for_ftml() {
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("alpha")],
        ..fallback_test_page_info("nested", "Nested")
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "[[iftags +alpha]]\n",
        "outer-before\n",
        "[[iftags +beta]]inner[[/iftags]]\n",
        "outer-after\n",
        "[[/iftags]]\n",
        "root-after\n",
    )
    .to_owned();
    let mut wikidot_compat_text = CompatTextFragments::new(&wikitext);
    for _ in 0..2 {
        RenderService::prepare_wikidot_conditionals_for_include_expansion(
            &mut wikitext,
            &page_info,
            &mut wikidot_compat_text,
        );
    }
    assert!(wikitext.contains(COMPAT_TEXT_MARKER_PREFIX), "{wikitext}");

    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikitext,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
            wikidot_compat_html: CompatHtmlFragments::new(""),
            wikidot_compat_text,
        },
        &page_info,
        &settings,
    );
    assert!(!outer.wikitext.contains("[[iftags +alpha]]"));
    assert!(outer.wikitext.contains(COMPAT_TEXT_MARKER_PREFIX));
    assert!(outer.wikitext.contains("root-after"));

    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    let html = inner
        .protection
        .restore(|protection| protection.compat_text().restore(&html));
    assert!(html.contains("[[iftags +beta]]inner[[/iftags]]"), "{html}");
    assert!(html.contains("root-after"), "{html}");
}

#[test]
fn malformed_iftags_remain_literal_after_ftml_recovery() {
    let page_info = ftml::data::PageInfo {
        tags: vec![Cow::Borrowed("alpha")],
        ..fallback_test_page_info("malformed", "Malformed")
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut wikitext = concat!(
        "[[/iftags]]\n",
        "[[iftags +alpha]]selected[[/iftags]]\n",
        "[[iftags +alpha]]unclosed\n",
        "[[iftags -alpha]]repeated\n",
        "**later bold**\n",
    )
    .to_owned();
    let mut wikidot_compat_text = CompatTextFragments::new(&wikitext);
    for _ in 0..2 {
        RenderService::prepare_wikidot_conditionals_for_include_expansion(
            &mut wikitext,
            &page_info,
            &mut wikidot_compat_text,
        );
    }

    let outer = RenderService::prepare_outer_render_wikitext(
        super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikitext,
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
            wikidot_compat_html: CompatHtmlFragments::new(""),
            wikidot_compat_text,
        },
        &page_info,
        &settings,
    );
    let inner = RenderService::prepare_inner_render_wikitext(outer, &settings);
    let tokens = ftml::tokenize(&inner.wikitext);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;
    let html = inner
        .protection
        .restore(|protection| protection.compat_text().restore(&html));
    for literal in ["[[/iftags]]", "[[iftags +alpha]]", "[[iftags -alpha]]"] {
        assert!(html.contains(literal), "{literal}: {html}");
    }
    for marker in ["selected", "unclosed", "repeated"] {
        assert!(html.contains(marker), "{marker}: {html}");
    }
    assert!(html.contains("<strong>later bold</strong>"), "{html}");
}

fn wikidot_site(slug: &str, preferred_domain: Option<&str>) -> SiteModel {
    SiteModel {
        site_id: 1,
        created_at: now(),
        updated_at: None,
        deleted_at: None,
        from_wikidot: true,
        access_policy: AccessPolicy::Open,
        slug: slug.to_owned(),
        name: slug.to_owned(),
        tagline: String::new(),
        description: String::new(),
        locale: "en".to_owned(),
        default_page: "main".to_owned(),
        top_bar_page: "nav:top".to_owned(),
        side_bar_page: "nav:side".to_owned(),
        preferred_domain: preferred_domain.map(ToOwned::to_owned),
        favicon_source: None,
        ios_icon_source: None,
        windows_tile_source: None,
        settings_revision: 0,
        welcome_page: "system:welcome".to_owned(),
        google_analytics_enabled: false,
        google_analytics_profile: None,
        show_top_toolbar: false,
        show_bottom_toolbar: false,
        promote_on_other_sites: true,
        membership_by_application: false,
        ban_search_enabled: true,
        forum_enabled: true,
        mailto_enabled: true,
        forum_signatures_enabled: true,
        forum_allow_self_delete: false,
        forum_necropost_threshold_days: None,
        forum_necropost_block: false,
        forum_collapsible_word_limit: None,
        block_cross_site_includes: false,
        enable_legacy_includes: true,
        allow_ad_hoc_tags: true,
        enable_section_editing: true,
        enable_append_editing: true,
        enable_data_forms: true,
        page_tags_help_copy: None,
        initial_score: 0,
        require_deletion_message: false,
        restrict_new_category_creation: false,
        exclude_deleted_user_votes: false,
        exclude_banned_user_votes: false,
        exclude_departed_user_votes: false,
        nice_score_easter_egg: false,
        custom_js_enabled: false,
        custom_js: None,
        delete_fragments_with_parent: false,
        hide_individual_votes: false,
        karma_enabled: true,
        max_image_file_size_bytes: None,
        max_image_width: None,
        max_image_height: None,
        forum_summary_wrap_length: None,
        forum_post_wrap_length: None,
        hide_score_before_vote: false,
        self_vote_blocked_values: Vec::new(),
        editor_layout: None,
        deny_empty_pages: false,
        drafts_enabled: true,
        draft_expiry_days: None,
        draft_require_discard_confirm: false,
        membership_by_password: false,
        membership_password_hash: None,
        membership_application_passcode: None,
        membership_application_decline_message: None,
        membership_minimum_age: None,
        membership_application_cooldown_days: None,
        membership_application_instructions: None,
        membership_required_read_page: None,
        master_admin_user_id: None,
        educational: false,
        educational_organization: None,
        educational_purpose: None,
        layout: None,
        license: License::CcBySa30,
        forum_max_nest_level: 10,
        watchers_imported_at: None,
    }
}

fn empty_protection_bundle() -> RenderProtectionBundle {
    RenderProtectionBundle::new(
        Vec::new(),
        Vec::new(),
        ProtectedWikidotColorSpans::new(""),
        CompatHtmlFragments::new(""),
        CompatTextFragments::new(""),
        Vec::new(),
    )
}

#[test]
fn render_protection_bundle_drop_propagates_errors() {
    fn run_with_forced_error() -> Result<(), Box<Error>> {
        let bundle = empty_protection_bundle();
        Err::<(), _>(Error::new("forced render failure", ErrorType::Render))
            .inspect_err(|_| {
                bundle.defuse();
            })?;
        Ok(())
    }

    let error = run_with_forced_error()
        .expect_err("the forced error must propagate, not panic in Drop");
    assert_eq!(error.message, "forced render failure");
    assert!(matches!(error.error_type, ErrorType::Render));
}

#[test]
fn render_protection_bundle_restore_consumes_on_success_path() {
    let restored =
        empty_protection_bundle().restore(|protection| protection.inline_html().len());
    assert_eq!(restored, 0);
}

#[test]
fn renders_alignment_wrapped_collapsible_with_escaped_div_sample() {
    let source = concat!(
        "[[=]]\n",
        "[[collapsible show=\"+ More memos\" hide=\"- Hide\"]]\n",
        "\n",
        "With icons by [[*user EstrellaYoshte]] ([[[https://scp-wiki.wikidot.com/desk-of-junior-designer-s-yvonne|see here]]])\n",
        "\n",
        "[[div class=\"classification_memo\"]]\n",
        "**{{@@[[div class=\"classification_memo\"]]@@}}**\n",
        "[[/div]]\n",
        "\n",
        "[[div class=\"ettra_memo\"]]\n",
        "**{{@@[[div class=\"ettra_memo\"]]@@}}**\n",
        "[[/div]]\n",
        "\n",
        "[[div class=\"ethics_memo\"]]\n",
        "**{{@@[[div class=\"ethics_memo\"]]@@}}**\n",
        "[[/div]]\n",
        "\n",
        "[[div class=\"temporal_memo\"]]\n",
        "**{{@@[[div class=\"temporal_memo\"]]@@}}**\n",
        "[[/div]]\n",
        "\n",
        "[[div class=\"overwatch_memo\"]]\n",
        "**{{@@[[div class=\"overwatch_memo\"]]@@}}**\n",
        "[[/div]]\n",
        "\n",
        "[[div class=\"miscomm_memo\"]]\n",
        "**{{@@[[div class=\"miscomm_memo\"]]@@}}**\n",
        "[[/div]]\n",
        "\n",
        "[[/collapsible]]\n",
        "[[/=]]\n",
    );
    let html = render_wikidot_page_body_with_compat_restore(source);

    assert!(
        html.contains("collapsible-block"),
        "the collapsible must fold, not print literally:\n{html}"
    );
    assert!(
        html.contains("<div class=\"classification_memo\">")
            && html.contains("<div class=\"ettra_memo\">")
            && html.contains("<div class=\"ethics_memo\">")
            && html.contains("<div class=\"temporal_memo\">")
            && html.contains("<div class=\"overwatch_memo\">")
            && html.contains("<div class=\"miscomm_memo\">"),
        "every memo div must render:\n{html}"
    );
    assert!(
        !html.contains("[[collapsible"),
        "no collapsible marker may print literally:\n{html}"
    );
    assert!(
        !html.contains("[[/collapsible]]"),
        "no collapsible closer may print literally:\n{html}"
    );
    assert!(
        !html.contains("[[/div]]"),
        "no div closer may print literally:\n{html}"
    );
}

#[test]
fn localized_wikidot_local_file_url_uses_scpko_mirror() {
    let mut config = Config::integration_testing();
    config.files_domain = str!(".wjfiles.localhost");
    config.files_domain_no_dot = str!("wjfiles.localhost");
    let current_site = wikidot_site("scp-jp-sigma10", Some("scp-jp-sigma10.localhost"));

    // The scpko mirror tenant is a reserved local asset mirror, so code
    // URLs on either scpko host form localize to its files authority.
    // (The KO theme pages on the mirror carry their CSS in code blocks
    // addressed by absolute scpko.wikidot.com URLs; before this, the
    // URLs survived unchanged and the page CSP blocked them.)
    for host in ["scpko.wikidot.com", "scpko.wdfiles.com"] {
        assert_eq!(
            RenderService::localized_wikidot_local_file_url(
                host,
                "/local--code/theme%3Akcia10/1",
                &current_site,
                &config,
            ),
            Some(str!(
                "https://scpko.wjfiles.localhost/local--code/theme%3Akcia10/1"
            )),
            "{host}",
        );
    }

    // A Wikidot slug with no local mirror tenant keeps the original URL
    // for code paths (the localizer returns None).
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "pokm.wikidot.com",
            "/local--code/theme%3Astarry-library/1",
            &current_site,
            &config,
        ),
        None,
    );

    // Outside the local lab (the files domain is not a .localhost
    // domain), the reserved-mirror branch never fires.
    let config = Config::integration_testing();
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "scpko.wikidot.com",
            "/local--code/theme%3Akcia10/1",
            &current_site,
            &config,
        ),
        None,
    );
}

#[test]
fn localized_wikidot_local_file_url_uses_scp_wiki_cn_mirror() {
    let mut config = Config::integration_testing();
    config.files_domain = str!(".wjfiles.localhost");
    config.files_domain_no_dot = str!("wjfiles.localhost");
    let current_site = wikidot_site("scp-jp-sigma10", Some("scp-jp-sigma10.localhost"));

    // The scp-wiki-cn mirror tenant is a reserved local asset mirror, so
    // code URLs on either scp-wiki-cn host form localize to its files
    // authority. (The CN theme pages on the mirror carry their CSS in
    // code blocks addressed by absolute scp-wiki-cn.wikidot.com URLs;
    // theme:nameless-jp @imports theme:nameless blocks 1-3 that way,
    // and the tenant serves all three.)
    for host in ["scp-wiki-cn.wikidot.com", "scp-wiki-cn.wdfiles.com"] {
        assert_eq!(
            RenderService::localized_wikidot_local_file_url(
                host,
                "/local--code/theme%3Anameless/1",
                &current_site,
                &config,
            ),
            Some(str!(
                "https://scp-wiki-cn.wjfiles.localhost/local--code/theme%3Anameless/1"
            )),
            "{host}",
        );
    }

    // A Wikidot slug with no local mirror tenant keeps the original URL
    // for code paths (the localizer returns None).
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "pokm.wikidot.com",
            "/local--code/theme%3Astarry-library/1",
            &current_site,
            &config,
        ),
        None,
    );

    // Outside the local lab (the files domain is not a .localhost
    // domain), the reserved-mirror branch never fires.
    let config = Config::integration_testing();
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "scp-wiki-cn.wikidot.com",
            "/local--code/theme%3Anameless/1",
            &current_site,
            &config,
        ),
        None,
    );
}

#[test]
fn localized_wikidot_local_file_url_uses_etinjat_mirror() {
    let mut config = Config::integration_testing();
    config.files_domain = str!(".wjfiles.localhost");
    config.files_domain_no_dot = str!("wjfiles.localhost");
    let current_site = wikidot_site("scp-jp-sigma10", Some("scp-jp-sigma10.localhost"));

    // The etinjat mirror tenant is a reserved local asset mirror, so
    // code URLs on either etinjat host form localize to its files
    // authority. (theme:brokedown-database and theme:magazine-jp
    // @import etinjat component code blocks by absolute
    // etinjat.wikidot.com /code/ URLs, which the code-URL localizer
    // converts to the local--code path used here; the tenant serves
    // both components' blocks.)
    for host in ["etinjat.wikidot.com", "etinjat.wdfiles.com"] {
        assert_eq!(
            RenderService::localized_wikidot_local_file_url(
                host,
                "/local--code/component%3Acollapsible-sidebar/1",
                &current_site,
                &config,
            ),
            Some(str!(
                "https://etinjat.wjfiles.localhost/local--code/component%3Acollapsible-sidebar/1"
            )),
            "{host}",
        );
    }

    // A Wikidot slug with no local mirror tenant keeps the original URL
    // for code paths (the localizer returns None).
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "pokm.wikidot.com",
            "/local--code/theme%3Astarry-library/1",
            &current_site,
            &config,
        ),
        None,
    );

    // Outside the local lab (the files domain is not a .localhost
    // domain), the reserved-mirror branch never fires.
    let config = Config::integration_testing();
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "etinjat.wikidot.com",
            "/local--code/component%3Acollapsible-sidebar/1",
            &current_site,
            &config,
        ),
        None,
    );
}
#[test]
fn localized_wikidot_local_file_url_uses_evernight_aquarium_mirror() {
    let mut config = Config::integration_testing();
    config.files_domain = str!(".wjfiles.localhost");
    config.files_domain_no_dot = str!("wjfiles.localhost");
    let current_site = wikidot_site("scp-jp-sigma10", Some("scp-jp-sigma10.localhost"));

    // The evernight-aquarium mirror tenant is a reserved local asset
    // mirror, so its code URLs localize to its files authority on
    // either host form. (theme:andesite-jp @imports
    // component:non-savingpage block 1 by absolute
    // evernight-aquarium.wikidot.com /code/ URL, which the code-URL
    // localizer converts to the local--code path used here, and the
    // tenant serves the block.)
    for host in [
        "evernight-aquarium.wikidot.com",
        "evernight-aquarium.wdfiles.com",
    ] {
        assert_eq!(
            RenderService::localized_wikidot_local_file_url(
                host,
                "/local--code/component%3Anon-savingpage/1",
                &current_site,
                &config,
            ),
            Some(str!(
                "https://evernight-aquarium.wjfiles.localhost/local--code/component%3Anon-savingpage/1"
            )),
            "{host}",
        );
    }

    // File URLs on the wikidot.com host form localize the same way.
    // (The paradigm, dream-of-the-stars and progress-institute
    // themes address the tenant's attachments by /local--files/
    // URLs on this host form; every referenced attachment has been
    // mirrored onto the tenant and verified serving, so localizing
    // them is safe. CN-MIRROR-LISTS deferred this slug until that
    // mirroring was done.)
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "evernight-aquarium.wikidot.com",
            "/local--files/files/wl_border.png",
            &current_site,
            &config,
        ),
        Some(str!(
            "https://evernight-aquarium.wjfiles.localhost/local--files/files/wl_border.png"
        )),
    );

    // File URLs on the wdfiles.com host form are claimed by the
    // current site instead: the cross-site wdfiles rule for
    // /local--files/ paths runs before the reserved-mirror branch
    // and is slug-independent (it resolves file references in
    // imported content to the importing site's own attachments).
    // That precedence is unchanged by this slug's admission.
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "evernight-aquarium.wdfiles.com",
            "/local--files/files/wl_border.png",
            &current_site,
            &config,
        ),
        Some(str!(
            "https://scp-jp-sigma10.wjfiles.localhost/local--files/files/wl_border.png"
        )),
    );

    // A Wikidot slug with no local mirror tenant keeps the original URL
    // for code paths (the localizer returns None).
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "pokm.wikidot.com",
            "/local--code/theme%3Astarry-library/1",
            &current_site,
            &config,
        ),
        None,
    );

    // Outside the local lab (the files domain is not a .localhost
    // domain), the reserved-mirror branch never fires.
    let config = Config::integration_testing();
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "evernight-aquarium.wikidot.com",
            "/local--code/component%3Anon-savingpage/1",
            &current_site,
            &config,
        ),
        None,
    );
}

#[test]
fn localized_wikidot_local_file_url_uses_scp_int_mirror() {
    let mut config = Config::integration_testing();
    config.files_domain = str!(".wjfiles.localhost");
    config.files_domain_no_dot = str!("wjfiles.localhost");
    let current_site = wikidot_site("scp-jp-sigma10", Some("scp-jp-sigma10.localhost"));

    // The scp-int mirror tenant is a reserved local asset mirror, so code
    // URLs on either scp-int host form localize to its files authority.
    // (SCP themes @import component:colstyle's fold-state stylesheet by
    // absolute scp-int.wikidot.com page-code URL, e.g. theme:zattou;
    // before this, the URL survived unchanged and the page CSP blocked
    // it, leaving coltop collapsibles permanently open.)
    for host in ["scp-int.wikidot.com", "scp-int.wdfiles.com"] {
        assert_eq!(
            RenderService::localized_wikidot_local_file_url(
                host,
                "/local--code/component%3Acolstyle/1",
                &current_site,
                &config,
            ),
            Some(str!(
                "https://scp-int.wjfiles.localhost/local--code/component%3Acolstyle/1"
            )),
            "{host}",
        );
    }

    // Outside the local lab (the files domain is not a .localhost
    // domain), the reserved-mirror branch never fires.
    let config = Config::integration_testing();
    assert_eq!(
        RenderService::localized_wikidot_local_file_url(
            "scp-int.wikidot.com",
            "/local--code/component%3Acolstyle/1",
            &current_site,
            &config,
        ),
        None,
    );
}

#[test]
fn cross_tree_rate_span_matches_live_three_span_shape() {
    // Live Wikidot renders a span wrapping only a Rate module as three
    // spans (leading empty, filled, trailing empty). ftml also emits a
    // separate empty paragraph for the span's opening segment; the
    // restore must not let it become a fourth span.
    let rendered = render_rate_module_through_ftml(
        "[[span id=\"activeRate\"]]\n[[module Rate]]\n[[/span]]",
    );
    assert_eq!(
        rendered.matches("<span id=\"u-activeRate\">").count(),
        3,
        "{rendered}"
    );
    assert!(
        rendered.starts_with(
            "<p><span id=\"u-activeRate\"></span></p><span id=\"u-activeRate\">"
        ),
        "{rendered}"
    );
    assert!(
        rendered.ends_with("</span><p><span id=\"u-activeRate\"></span></p>"),
        "{rendered}"
    );
}
