/*
 * services/render/compat/preparation.rs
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

use super::super::iftags::{
    wikidot_category_conditions_match, wikidot_condition_tokens,
    wikidot_tag_conditions_match,
};
use super::super::list_pages::scanner::first_list_pages_module_opening_candidate;
use super::super::literal_regions::{LiteralRegionIndex, WikidotNativeQuoteIndex};
use super::super::module_tokens::module_owns_close;
use super::CompatHtmlFragments;
use super::text_fragments::CompatTextFragments;
use ftml::data::PageInfo;
use ftml::render::{Render, html::HtmlRender};
use ftml::settings::WikitextSettings;
use ftml::tree::{CodeBlock, Element, SyntaxTree};
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

static CSS_MODULE_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[module\s+(?:css|scss)(?:\s[^\]]*|\s*)\]\]").unwrap()
});
static CSS_MODULE_OPEN_HEAD_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)^\[\[module\s+(?P<module>css|scss)(?P<head>(?:\s[^\]]*|\s*))\]\]$")
        .unwrap()
});
static MODULE_CLOSE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[\[/module\]\]").unwrap());
static MODULE_OPEN_LINE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^\[\[module\s+[a-z0-9_\-\/]+").unwrap());
const EMPTY_CSS_MODULE: &str = "[[module CSS]]\n[[/module]]";
const CSS_PLACEHOLDER_BODY: &str = "/**/";
const CSS_MODULE_PLACEHOLDER: &str = "[[module CSS]]\n/**/\n[[/module]]";
static AUTHORED_WIKIDOT_COMPAT_MARKER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)data-wikijump-compat-(?P<kind>listpages-user|listpages|list|members|backlinks|new-page|clone|date|css-module)",
    )
    .unwrap()
});
static AUTHORED_WIKIDOT_COMPAT_OPEN_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<table class="wiki-content-table" data-wikijump-compat-listpages="1">|<ol data-wikijump-compat-listpages="1">|<div class="feedinfo" data-wikijump-compat-listpages-feed="1">|<span class="printuser avatarhover" data-wikijump-compat-listpages-user="1">|<ul data-wikijump-compat-list="1">|<div id="ml-[0-9]+" data-wikijump-compat-members="1"[^>]*>|<div class="backlinks-module-box" data-wikijump-compat-backlinks="1"[^>]*>|<div class="new-page-box" data-wikijump-compat-new-page="1"[^>]*>|<a class="button" data-wikijump-compat-clone="1"[^>]*>|<span class="odate time_-?[0-9]+ format_[A-Za-z0-9%_.-]+" data-wikijump-compat-date="1">|<span data-wikijump-compat-listpages-preview="1" style="white-space: pre-wrap;">|<style data-wikijump-compat-css-module="1">"#,
    )
    .unwrap()
});
static AUTHORED_RUNTIME_MARKER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)WIKIJUMPWIKIDOT(?:COMPAT(?:HTML|TEXT|LINK)|INLINEHTML|COLORSPAN|LISTPAGESELLIPSIS)[0-9a-f]{32}(?:I[0-9]+)?X",
    )
    .expect("the authored runtime marker regex is valid")
});

fn opens_its_line(source: &str, start: usize) -> bool {
    let line_start = source[..start].rfind('\n').map_or(0, |newline| newline + 1);
    source[line_start..start]
        .bytes()
        .all(|byte| byte == b' ' || byte == b'\t')
}

/// Whether a CSS module head forms a module at all under live
/// Wikidot's line rule (probes muse-probe-lpres-sameline-css,
/// muse-probe-lpres-tail-nextline, muse-probe-lpres-indented): the
/// head must begin its line with nothing before it, and a head
/// without arguments must have nothing but horizontal whitespace
/// after it on that line. An indented head, or a plain head carrying
/// body text on its own line (a same-line pair, a rule written after
/// the head), is literal text on live, so it must not be extracted
/// here either. Heads carrying arguments keep the existing
/// treatment: the `show` form is rendered from the extracted body.
fn css_module_head_forms(source: &str, open: &regex::Match<'_>) -> bool {
    if open.start() != 0 && !matches!(source.as_bytes()[open.start() - 1], b'\n' | b'\r')
    {
        return false;
    }
    let Some(captures) = CSS_MODULE_OPEN_HEAD_REGEX.captures(open.as_str()) else {
        return false;
    };
    let head_args = captures.name("head").map_or("", |head| head.as_str());
    if !head_args.trim().is_empty() {
        return true;
    }
    let line_end = source[open.end()..]
        .find('\n')
        .map_or(source.len(), |relative| open.end() + relative);
    source[open.end()..line_end]
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
}

fn css_module_body_start(source: &str, open_end: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut cursor = open_end;
    while matches!(bytes.get(cursor), Some(b' ' | b'\t')) {
        cursor += 1;
    }
    match bytes.get(cursor) {
        Some(b'\n') => Some(cursor + 1),
        Some(b'\r') if bytes.get(cursor + 1) == Some(&b'\n') => Some(cursor + 2),
        _ => None,
    }
}

fn css_module_placeholder_needed(source: &str, range: Range<usize>) -> bool {
    let before = source[..range.start].trim_end();
    if before.is_empty() {
        return false;
    }
    if !source[range.end..].trim().is_empty() {
        return true;
    }
    // FTML appends a stray line break after a trailing explicit list unless a
    // block-level module token follows it, and a trailing space-underscore
    // spacer line only groups into its paragraph when a block-level module
    // token follows it (the jp/reference:classification-header-iti shape).
    // The reference keeps the CSS module in its expansion, so keep the
    // placeholder when a list close or the spacer line precedes it, ignoring
    // any comments in between (the contest-archive shape carries a
    // "CSS below" warning comment there).
    let mut tail = before;
    loop {
        if tail.ends_with("--]") {
            match tail.rfind("[!--") {
                Some(start) => {
                    tail = tail[..start].trim_end();
                    continue;
                }
                None => return false,
            }
        }
        if tail.ends_with("[[/ul]]") || tail.ends_with("[[/ol]]") {
            return true;
        }
        let last_line = tail.rsplit('\n').next().unwrap_or(tail);
        let spacer = last_line.strip_suffix('_').is_some_and(|indent| {
            !indent.is_empty() && indent.bytes().all(|byte| byte == b' ' || byte == b'\t')
        });
        return spacer;
    }
}

/// Whether a nested module opener inside the CSS body before `close_start`
/// owns that close. A head that leaves the close raw (a whitespace-only body)
/// or whose kind never reads a body does not own it, so the enclosing CSS
/// module keeps it. A runtime marker left by an already-expanded module
/// counts the same way when other body text surrounds it (#4531 Case A):
/// the expansion hid the nested opener, but the visible text after it means
/// the close is not this CSS module's. A sole marker (a projected runtime
/// CSS insertion) or markers amid whitespace alone do not count.
fn body_contains_nested_module_opener(
    source: &str,
    literal_regions: &LiteralRegionIndex,
    body_start: usize,
    close_start: usize,
) -> bool {
    if MODULE_OPEN_LINE_REGEX
        .find_iter(&source[body_start..close_start])
        .map(|nested| body_start + nested.start())
        .filter(|start| !literal_regions.contains(*start))
        .any(|start| module_owns_close(source, literal_regions, start, close_start))
    {
        return true;
    }
    let body = &source[body_start..close_start];
    let mut cursor = 0;
    let mut saw_marker = false;
    for marker in AUTHORED_RUNTIME_MARKER_REGEX.find_iter(body) {
        if literal_regions.contains(body_start + marker.start()) {
            continue;
        }
        saw_marker = true;
        if !body[cursor..marker.start()].trim().is_empty() {
            return true;
        }
        cursor = marker.end();
    }
    saw_marker && !body[cursor..].trim().is_empty()
}

fn owned_css_module_close<'a>(
    source: &'a str,
    syntax_literal_regions: &LiteralRegionIndex,
    open_end: usize,
) -> Option<(usize, regex::Match<'a>)> {
    let body_start = css_module_body_start(source, open_end)?;
    let mut close_cursor = body_start;
    loop {
        let candidate = MODULE_CLOSE_REGEX.find_at(source, close_cursor)?;
        close_cursor = candidate.end();
        // Live's module grammar does not anchor the closer to column 0
        // (#4531 Case B): an inline closer still ends the CSS body. Only
        // closers inside syntax literals stay skipped.
        if syntax_literal_regions.contains(candidate.start()) {
            continue;
        }
        if source[body_start..candidate.start()].trim().is_empty()
            || body_contains_nested_module_opener(
                source,
                syntax_literal_regions,
                body_start,
                candidate.start(),
            )
        {
            return None;
        }
        return Some((body_start, candidate));
    }
}

pub(in crate::services::render) fn protect_css_modules_before_first_list_pages(
    wikitext: &mut String,
    settings: &WikitextSettings,
) -> Option<CompatTextFragments> {
    if !settings.enable_page_syntax {
        return None;
    }
    let boundary = first_list_pages_module_opening_candidate(wikitext)?;
    if boundary == 0 || !CSS_MODULE_OPEN_REGEX.is_match(&wikitext[..boundary]) {
        return None;
    }

    let mut fragments = CompatTextFragments::new(wikitext);
    let suffix = wikitext.split_off(boundary);
    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new(source);
    let syntax_literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let native_quote_lines = WikidotNativeQuoteIndex::new(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    let mut protected_any = false;

    while let Some(open) = CSS_MODULE_OPEN_REGEX.find_at(source, cursor) {
        if literal_regions.contains(open.start())
            || native_quote_lines.contains(open.start())
            || !opens_its_line(source, open.start())
            || !css_module_head_forms(source, &open)
        {
            output.push_str(&source[cursor..open.end()]);
            cursor = open.end();
            continue;
        }
        let Some((_, close)) =
            owned_css_module_close(source, &syntax_literal_regions, open.end())
        else {
            output.push_str(&source[cursor..open.end()]);
            cursor = open.end();
            continue;
        };
        output.push_str(&source[cursor..open.start()]);
        output.push_str(&fragments.push(&source[open.start()..close.end()]));
        cursor = close.end();
        protected_any = true;
    }
    output.push_str(&source[cursor..]);
    *wikitext = output;
    wikitext.push_str(&suffix);
    protected_any.then_some(fragments)
}

/// One CSS module removed from the source by [`extract_css_modules`]: the
/// byte range it occupied in the original text and the length of the text
/// that replaced it (a compat HTML marker for `show` modules, empty
/// otherwise). Callers that hold byte ranges into the original text use
/// these edits to remap them onto the rewritten text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::services::render) struct CssModuleEdit {
    pub(in crate::services::render) range: std::ops::Range<usize>,
    pub(in crate::services::render) replacement_len: usize,
}

pub(in crate::services::render) fn extract_css_modules(
    wikitext: &mut String,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    compat_html: &mut CompatHtmlFragments,
) -> (Vec<String>, Vec<CssModuleEdit>) {
    if !settings.enable_page_syntax {
        return (Vec::new(), Vec::new());
    }

    let source = wikitext.as_str();
    let literal_regions = LiteralRegionIndex::new(source);
    let syntax_literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let native_quote_lines = WikidotNativeQuoteIndex::new(source);
    let mut output = String::with_capacity(source.len());
    let mut styles = Vec::new();
    let mut edits = Vec::new();
    let mut cursor = 0;

    while let Some(open) = CSS_MODULE_OPEN_REGEX.find_at(source, cursor) {
        if literal_regions.contains(open.start())
            || native_quote_lines.contains(open.start())
            || !opens_its_line(source, open.start())
            || !css_module_head_forms(source, &open)
        {
            output.push_str(&source[cursor..open.end()]);
            cursor = open.end();
            continue;
        }
        let Some((body_start, close)) =
            owned_css_module_close(source, &syntax_literal_regions, open.end())
        else {
            // No owned close (unclosed, empty body, or a nested module owns
            // the later close): live emits a body-less CSS token. Keep a
            // token so FTML preserves its block and paragraph boundaries.
            // An authored empty pair stays as written because live prints
            // its closer literally.
            match css_module_body_start(source, open.end()) {
                Some(opener_line_end) => {
                    output.push_str(&source[cursor..open.start()]);
                    let close = MODULE_CLOSE_REGEX
                        .find_at(source, opener_line_end)
                        .filter(|candidate| {
                            !syntax_literal_regions.contains(candidate.start())
                        });
                    if let Some(close) = close
                        && source[opener_line_end..close.start()].trim().is_empty()
                    {
                        output.push_str(EMPTY_CSS_MODULE);
                        edits.push(CssModuleEdit {
                            range: open.start()..close.end(),
                            replacement_len: EMPTY_CSS_MODULE.len(),
                        });
                        cursor = close.end();
                    } else {
                        let range = open.start()..opener_line_end;
                        if css_module_placeholder_needed(source, range.clone()) {
                            output.push_str(CSS_MODULE_PLACEHOLDER);
                            edits.push(CssModuleEdit {
                                range,
                                replacement_len: CSS_MODULE_PLACEHOLDER.len(),
                            });
                        } else {
                            edits.push(CssModuleEdit {
                                range,
                                replacement_len: 0,
                            });
                        }
                        cursor = opener_line_end;
                    }
                }
                None => {
                    output.push_str(&source[cursor..open.end()]);
                    cursor = open.end();
                }
            }
            continue;
        };
        let body = source[body_start..close.start()].trim_matches('\n');
        let flags = css_module_flags(open.as_str());
        output.push_str(&source[cursor..open.start()]);
        let replacement_start = output.len();
        if flags.show.is_visible(page_info) {
            output.push_str(&compat_html.push_block_html(render_css_module_code_block(
                body, page_info, settings,
            )));
        } else if css_module_placeholder_needed(source, open.start()..close.end())
            && !AUTHORED_RUNTIME_MARKER_REGEX.is_match(body.trim())
        {
            output.push_str(CSS_MODULE_PLACEHOLDER);
        }
        edits.push(CssModuleEdit {
            range: open.start()..close.end(),
            replacement_len: output.len() - replacement_start,
        });
        if !flags.disable && body.trim() != CSS_PLACEHOLDER_BODY {
            let compiled = if flags.scss {
                match super::super::scss::compile_scss(body) {
                    Ok(css) => css,
                    Err(err) => format!("/* scss error: {} */\n{}", err.message, body),
                }
            } else {
                body.to_owned()
            };
            styles.push(escape_css_module_body(&compiled));
        }
        cursor = close.end();
    }
    output.push_str(&source[cursor..]);
    *wikitext = output;
    (styles, edits)
}

#[derive(Debug)]
pub(in crate::services::render) struct RuntimeCssInsertion {
    pub(in crate::services::render) marker: String,
    pub(in crate::services::render) styles: Vec<String>,
}

pub(in crate::services::render) fn extract_css_modules_with_runtime_insertions(
    wikitext: &mut String,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    compat_html: &mut CompatHtmlFragments,
    insertions: Vec<RuntimeCssInsertion>,
) -> Vec<String> {
    if insertions.is_empty() {
        return extract_css_modules(wikitext, page_info, settings, compat_html).0;
    }

    for insertion in &insertions {
        if wikitext.matches(&insertion.marker).count() != 1 {
            continue;
        }
        let projected = format!("[[module CSS]]\n{}\n[[/module]]", insertion.marker,);
        if wikitext.contains(&projected) {
            // The ListPages block preparation already projected this marker
            // into a synthetic CSS module at the start of its block.
            // Projecting it again would nest a second module inside the
            // first, and the extraction below would pair the outer opener
            // with the inner closer, leaving the outer [[/module]] behind
            // as literal text.
            continue;
        }
        *wikitext = wikitext.replacen(&insertion.marker, &projected, 1);
    }

    let extracted = extract_css_modules(wikitext, page_info, settings, compat_html).0;
    let mut styles = Vec::new();
    let mut matched = HashSet::<String>::new();
    for style in extracted {
        if let Some(insertion) = insertions
            .iter()
            .find(|insertion| insertion.marker == style)
        {
            matched.insert(insertion.marker.clone());
            styles.extend(insertion.styles.iter().cloned());
        } else {
            styles.push(style);
        }
    }
    for insertion in insertions {
        if !matched.contains(&insertion.marker) {
            styles.extend(insertion.styles);
        }
    }
    styles
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum CssModuleShow {
    #[default]
    Hidden,
    Shown,
    IfTags(String),
    IfCategory(String),
}

impl CssModuleShow {
    fn is_visible(&self, page_info: &PageInfo<'_>) -> bool {
        match self {
            Self::Hidden => false,
            Self::Shown => true,
            Self::IfTags(spec) => {
                css_module_condition_spec_is_valid(spec)
                    && wikidot_tag_conditions_match(spec, &page_info.tags)
            }
            Self::IfCategory(spec) => {
                if !css_module_condition_spec_is_valid(spec) {
                    return false;
                }
                let category = page_info
                    .category
                    .as_ref()
                    .map_or("_default", |category| category.as_ref());
                wikidot_category_conditions_match(spec, category)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CssModuleFlags {
    show: CssModuleShow,
    disable: bool,
    scss: bool,
}

fn css_module_flags(open: &str) -> CssModuleFlags {
    let Some(captures) = CSS_MODULE_OPEN_HEAD_REGEX.captures(open) else {
        return CssModuleFlags::default();
    };
    let head = captures.name("head").map_or("", |head| head.as_str());
    let mut flags = CssModuleFlags {
        scss: captures
            .name("module")
            .is_some_and(|m| m.as_str().eq_ignore_ascii_case("scss")),
        ..CssModuleFlags::default()
    };
    let mut cursor = 0;
    while cursor < head.len() {
        skip_css_module_whitespace(head, &mut cursor);
        if cursor >= head.len() {
            break;
        }

        if let Some((key, value, next)) = css_module_exact_argument_at(head, cursor) {
            match key {
                "show" => flags.show = css_module_show_value(value),
                "disable" => flags.disable = matches!(value, "true" | "yes"),
                "lang" | "type" if value.eq_ignore_ascii_case("scss") => {
                    flags.scss = true;
                }
                _ => {}
            }
            cursor = next;
        } else {
            skip_css_module_non_whitespace(head, &mut cursor);
        }
    }
    flags
}

fn css_module_show_value(value: &str) -> CssModuleShow {
    if matches!(value, "true" | "yes") {
        return CssModuleShow::Shown;
    }
    if let Some(spec) = value.strip_prefix("iftags:") {
        return CssModuleShow::IfTags(spec.to_owned());
    }
    if let Some(spec) = value.strip_prefix("ifcategory:") {
        return CssModuleShow::IfCategory(spec.to_owned());
    }
    CssModuleShow::Hidden
}

fn css_module_condition_spec_is_valid(spec: &str) -> bool {
    let mut tokens = wikidot_condition_tokens(spec);
    let Some(first) = tokens.next() else {
        return false;
    };
    std::iter::once(first).chain(tokens).all(|condition| {
        usize::from(condition.starts_with('+') || condition.starts_with('-'))
            < condition.len()
    })
}

pub(in crate::services::render) fn css_module_arguments_have_conditional_show(
    head: &str,
) -> bool {
    let mut cursor = 0;
    while cursor < head.len() {
        skip_css_module_whitespace(head, &mut cursor);
        if cursor >= head.len() {
            break;
        }
        if let Some((key, value, next)) = css_module_exact_argument_at(head, cursor) {
            if key == "show"
                && (value.starts_with("iftags:") || value.starts_with("ifcategory:"))
            {
                return true;
            }
            cursor = next;
        } else {
            skip_css_module_non_whitespace(head, &mut cursor);
        }
    }
    false
}

fn css_module_exact_argument_at(
    head: &str,
    cursor: usize,
) -> Option<(&str, &str, usize)> {
    for (key, prefix) in [
        ("show", r#"show=""#),
        ("disable", r#"disable=""#),
        ("lang", r#"lang=""#),
        ("type", r#"type=""#),
    ] {
        let value_start = cursor.checked_add(prefix.len())?;
        if !head[cursor..].starts_with(prefix) {
            continue;
        }
        let relative_end = head[value_start..].find('"')?;
        let value_end = value_start + relative_end;
        let next = value_end + '"'.len_utf8();
        if next < head.len()
            && !head[next..].chars().next().is_some_and(char::is_whitespace)
        {
            continue;
        }
        return Some((key, &head[value_start..value_end], next));
    }
    None
}

fn skip_css_module_whitespace(head: &str, cursor: &mut usize) {
    while *cursor < head.len()
        && head[*cursor..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace)
    {
        *cursor += head[*cursor..]
            .chars()
            .next()
            .expect("cursor should point at a character")
            .len_utf8();
    }
}

fn skip_css_module_non_whitespace(head: &str, cursor: &mut usize) {
    while *cursor < head.len()
        && head[*cursor..]
            .chars()
            .next()
            .is_some_and(|character| !character.is_whitespace())
    {
        *cursor += head[*cursor..]
            .chars()
            .next()
            .expect("cursor should point at a character")
            .len_utf8();
    }
}

fn render_css_module_code_block(
    body: &str,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
) -> String {
    let tree = SyntaxTree {
        elements: vec![Element::Code(Box::new(CodeBlock {
            contents: Cow::Borrowed(body),
            language: Some(Cow::Borrowed("css")),
            wikidot_block_open_elements: Vec::new(),
            wikidot_label_spans: Vec::new(),
            wikidot_code_format_wrappers: Vec::new(),
            ..CodeBlock::default()
        }))],
        wikitext_len: body.len(),
        ..SyntaxTree::default()
    };
    HtmlRender.render(&tree, page_info, settings).body
}

fn escape_css_module_body(body: &str) -> String {
    // Escape only a `<` that could open markup in a raw-text `<style>`
    // element (a tag name, `/`, `!`, or `?` follows), which keeps
    // `</style>` breakout neutralized case-insensitively. Media/container
    // range operators (`width <= 767px`, `width<40rem`, `width < 40rem`)
    // have whitespace, `=`, or a digit after `<` and stay intact (#4528).
    let bytes = body.as_bytes();
    let mut escaped = String::with_capacity(body.len());
    let mut start = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'<'
            && matches!(
                bytes.get(index + 1),
                Some(next)
                    if next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')
            )
        {
            escaped.push_str(&body[start..index]);
            escaped.push_str(r"\3C ");
            start = index + 1;
        }
    }
    escaped.push_str(&body[start..]);
    escaped
}

pub(in crate::services::render) fn neutralize_authored_markers(wikitext: &mut String) {
    if !AUTHORED_WIKIDOT_COMPAT_MARKER_REGEX.is_match(wikitext) {
        return;
    }
    let source = wikitext.clone();
    let literal_regions = LiteralRegionIndex::new(&source);
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();

    for candidate in AUTHORED_WIKIDOT_COMPAT_OPEN_TAG_REGEX.find_iter(&source) {
        if literal_regions.contains(candidate.start()) {
            continue;
        }
        for captures in
            AUTHORED_WIKIDOT_COMPAT_MARKER_REGEX.captures_iter(candidate.as_str())
        {
            let full_match = captures.get(0).expect("compat marker capture exists");
            let start = candidate.start() + full_match.start();
            replacements.push((
                start..candidate.start() + full_match.end(),
                format!(
                    "data-wikijump-authored-compat-{}",
                    captures["kind"].to_ascii_lowercase(),
                ),
            ));
        }
    }

    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

pub(in crate::services::render) fn protect_authored_runtime_marker_literals(
    wikitext: &mut String,
    compat_text: &mut CompatTextFragments,
) {
    if !AUTHORED_RUNTIME_MARKER_REGEX.is_match(wikitext) {
        return;
    }

    let source = wikitext.clone();
    let module_regions = LiteralRegionIndex::new_wikidot_module_body(&source);
    let ranges = AUTHORED_RUNTIME_MARKER_REGEX
        .find_iter(&source)
        .filter(|candidate| {
            !module_regions.contains(candidate.start())
                && compat_text
                    .issued_marker_len_at(&source[candidate.start()..])
                    .is_none()
        })
        .map(|candidate| candidate.range())
        .collect::<Vec<_>>();
    let replacements = ranges
        .into_iter()
        .map(|range| {
            let marker =
                compat_text.push_authored_runtime_marker_literal(&source[range.clone()]);
            (range, marker)
        })
        .collect::<Vec<_>>();

    for (range, marker) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &marker);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CSS_MODULE_PLACEHOLDER, CssModuleFlags, CssModuleShow, EMPTY_CSS_MODULE,
        LiteralRegionIndex, Regex, RuntimeCssInsertion,
        body_contains_nested_module_opener, css_module_arguments_have_conditional_show,
        css_module_body_start, css_module_flags, css_module_head_forms,
        extract_css_modules, extract_css_modules_with_runtime_insertions,
        neutralize_authored_markers, protect_authored_runtime_marker_literals,
        protect_css_modules_before_first_list_pages, render_css_module_code_block,
    };
    use crate::services::render::compat::CompatHtmlFragments;
    use crate::services::render::compat::text_fragments::CompatTextFragments;
    use ftml::data::{PageInfo, ScoreValue};
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    #[test]
    fn authored_ordered_list_marker_cannot_enter_the_listpages_compatibility_boundary() {
        let mut source =
            r#"<ol data-wikijump-compat-listpages="1"><li>authored</li></ol>"#.to_owned();

        neutralize_authored_markers(&mut source);

        assert_eq!(
            source,
            r#"<ol data-wikijump-authored-compat-listpages="1"><li>authored</li></ol>"#,
        );
    }

    #[test]
    fn authored_runtime_markers_are_protected_in_text_and_html_attributes() {
        let marker = "WIKIJUMPWIKIDOTCOMPATTEXTffffffffffffffffffffffffffffffffI0X";
        let mut source = format!("raw {marker} <span title=\"{marker}\">text</span>");
        let mut compat_text = CompatTextFragments::new(&source);

        protect_authored_runtime_marker_literals(&mut source, &mut compat_text);
        let rendered =
            compat_text.restore_with_cleanup(&source, |text| text.replace(marker, ""));

        assert_eq!(
            rendered,
            format!("raw {marker} <span title=\"{marker}\">text</span>"),
        );
    }

    #[test]
    fn runtime_css_insertions_keep_their_listpages_cascade_position() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut source = concat!(
            "[[module CSS]]\n.parent-before { color: red; }\n[[/module]]\n",
            "BODY\n",
            "[[module CSS]]\n.parent-after { color: blue; }\n[[/module]]",
        )
        .to_owned();
        let mut compat_html = CompatHtmlFragments::new(&source);
        let marker = compat_html.push_html(String::new());
        source = source.replace("BODY", &marker);

        let styles = extract_css_modules_with_runtime_insertions(
            &mut source,
            &page_info,
            &settings,
            &mut compat_html,
            vec![RuntimeCssInsertion {
                marker,
                styles: vec![
                    ".child-one { color: green; }".to_owned(),
                    ".child-two { color: purple; }".to_owned(),
                ],
            }],
        );

        assert_eq!(
            styles,
            [
                ".parent-before { color: red; }",
                ".child-one { color: green; }",
                ".child-two { color: purple; }",
                ".parent-after { color: blue; }",
            ],
        );
        assert!(!source.contains("[[module CSS]]"));
    }

    #[test]
    fn runtime_css_insertions_already_projected_by_listpages_are_not_reprojected() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        // The shape the ListPages block preparation produces for a row whose
        // only content is a CSS module (component:af2021theme-source): the
        // insertion marker already wrapped in a synthetic CSS module at the
        // start of the block, followed by the rendered block marker.
        let marker = "WIKIJUMPWIKIDOTCOMPATTEXTdcd458543cd34e63970aa0fa1481b070I1X";
        let mut source = format!("[[module CSS]]\n{marker}\n[[/module]]\nBODY\n");
        let mut compat_html = CompatHtmlFragments::new(&source);

        let styles = extract_css_modules_with_runtime_insertions(
            &mut source,
            &page_info,
            &settings,
            &mut compat_html,
            vec![RuntimeCssInsertion {
                marker: marker.to_owned(),
                styles: vec!["#page-content {\n    opacity: 0;\n}".to_owned()],
            }],
        );

        assert_eq!(styles, ["#page-content {\n    opacity: 0;\n}"]);
        assert!(!source.contains("[[/module]]"), "source: {source}");
        assert!(!source.contains("[[module"), "source: {source}");
        assert!(source.contains("BODY"), "source: {source}");
    }

    #[test]
    fn visible_css_module_code_uses_wikidot_css_highlighting() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        assert_eq!(
            render_css_module_code_block(
                ":root {\n     --right-1: 0%;\n}",
                &page_info,
                &settings,
            ),
            concat!(
                r#"<div class="code">
<div class="hl-main">
<pre>"#,
                r#"<span class="hl-special">:root</span>"#,
                r#"<span class="hl-code"> </span>"#,
                r#"<span class="hl-brackets">{</span>"#,
                "<span class=\"hl-code\">\n     --</span>",
                r#"<span class="hl-reserved">right-1:</span>"#,
                r#"<span class="hl-code"> </span>"#,
                r#"<span class="hl-number">0</span>"#,
                r#"<span class="hl-string">%</span>"#,
                "<span class=\"hl-code\">;\n</span>",
                r#"<span class="hl-brackets">}</span>"#,
                "</pre></div>\n</div>",
            ),
        );
    }

    #[test]
    fn conditional_css_module_show_evaluates_page_tags_and_category() {
        fn page_info(tags: &[&str], category: Option<&str>) -> PageInfo<'static> {
            PageInfo {
                page: Cow::Borrowed("test"),
                category: category.map(|category| Cow::Owned(category.to_owned())),
                site: Cow::Borrowed("test"),
                title: Cow::Borrowed("Test"),
                alt_title: None,
                score: ScoreValue::Integer(0),
                tags: tags
                    .iter()
                    .map(|tag| Cow::Owned((*tag).to_owned()))
                    .collect(),
                language: Cow::Borrowed("en"),
            }
        }

        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        for (show, tags, category, visible) in [
            ("iftags:+alpha", &["alpha"][..], None, true),
            ("iftags:+alpha", &["beta"][..], None, false),
            ("iftags:alpha -beta", &["alpha"][..], None, true),
            ("iftags:alpha -beta", &["alpha", "beta"][..], None, false),
            ("iftags:+alpha +beta", &["alpha"][..], None, false),
            ("iftags:+ALPHA,+beta", &["alpha", "beta"][..], None, true),
            ("iftags:alpha,gamma", &["alpha"][..], None, true),
            ("ifcategory:fragment", &[][..], Some("fragment"), true),
            ("ifcategory:+fragment", &[][..], Some("fragment"), true),
            (
                "ifcategory:fragment -fragment",
                &[][..],
                Some("fragment"),
                false,
            ),
            ("ifcategory:_default", &[][..], None, true),
            ("ifcategory:fragment", &[][..], None, false),
        ] {
            let source = format!(
                "[[module CSS show=\"{show}\"]]\n.conditional {{ color: red; }}\n[[/module]]"
            );
            let mut wikitext = source.clone();
            let info = page_info(tags, category);
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (styles, edits) =
                extract_css_modules(&mut wikitext, &info, &settings, &mut compat_html);
            assert_eq!(styles, [".conditional { color: red; }"], "{show}");
            assert_eq!(edits.len(), 1, "{show}");
            assert_eq!(edits[0].replacement_len > 0, visible, "{show}");
        }
    }

    #[test]
    fn malformed_conditional_css_module_show_is_hidden() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: Some(Cow::Borrowed("fragment")),
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: vec![Cow::Borrowed("alpha")],
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        for show in [
            "iftags:",
            "iftags:   ",
            "iftags:+",
            "iftags:-",
            "iftags:+alpha -",
            "iftags:,",
            "ifcategory:",
            "ifcategory:+",
            "ifcategory:fragment -",
            "ifTags:+alpha",
            "yes please",
        ] {
            let source = format!(
                "[[module CSS show=\"{show}\"]]\n.conditional {{ color: red; }}\n[[/module]]"
            );
            let mut wikitext = source.clone();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (_, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            assert_eq!(edits.len(), 1, "{show}");
            assert_eq!(edits[0].replacement_len, 0, "{show}");
            assert_eq!(wikitext, "", "{show}");
        }
    }

    #[test]
    fn legacy_boolean_css_module_show_is_unchanged() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: vec![Cow::Borrowed("alpha")],
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        for (show, visible) in [
            ("true", true),
            ("yes", true),
            ("false", false),
            ("no", false),
            ("1", false),
            ("TRUE", false),
        ] {
            let source = format!(
                "[[module CSS show=\"{show}\"]]\n.legacy {{ color: red; }}\n[[/module]]"
            );
            let mut wikitext = source.clone();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (_, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            assert_eq!(edits.len(), 1, "{show}");
            assert_eq!(edits[0].replacement_len > 0, visible, "{show}");
        }
    }

    #[test]
    fn non_forming_css_heads_are_not_extracted() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        // A same-line pair (muse-probe-lpres-sameline-css), a tailed
        // opener whose close sits on the next line
        // (muse-probe-lpres-tail-nextline), and an indented opener
        // (muse-probe-lpres-indented) are all literal text on live
        // Wikidot; none of them may be extracted as a CSS module.
        for source in [
            "BEFORE\n[[module CSS]].seg-s { color: rgb(9, 9, 9); }[[/module]]\nAFTER",
            "BEFORE\n[[module CSS]].seg-u { color: rgb(5, 5, 5); }\n[[/module]]\nAFTER",
            "BEFORE\n  [[module CSS]]\n.seg-i { color: rgb(8, 8, 8); }\n[[/module]]\nAFTER",
        ] {
            let mut wikitext = source.to_owned();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (styles, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            assert!(styles.is_empty(), "source: {source}");
            assert!(edits.is_empty(), "source: {source}");
            assert_eq!(wikitext, source);
        }

        // Control: an own-line module still extracts.
        let mut wikitext = "[[module CSS]]\n.x { color: red; }\n[[/module]]".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let (styles, edits) =
            extract_css_modules(&mut wikitext, &page_info, &settings, &mut compat_html);
        assert_eq!(styles, [".x { color: red; }"]);
        assert_eq!(edits.len(), 1);
        assert_eq!(wikitext, "");
    }

    #[test]
    fn trailing_css_after_spacer_line_keeps_placeholder() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        // The jp/reference:classification-header-iti shape: without the
        // placeholder the spacer line renders as two bare breaks instead
        // of the paragraph live prints.
        let mut wikitext = concat!(
            "[[div]]\nx\n[[/div]]\n\n _\n\n",
            "[[module CSS]]\n.x { color: red; }\n[[/module]]",
        )
        .to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let (styles, edits) =
            extract_css_modules(&mut wikitext, &page_info, &settings, &mut compat_html);
        assert_eq!(styles, [".x { color: red; }"]);
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].replacement_len, CSS_MODULE_PLACEHOLDER.len());
        assert_eq!(
            wikitext,
            format!("[[div]]\nx\n[[/div]]\n\n _\n\n{CSS_MODULE_PLACEHOLDER}"),
        );
    }

    #[test]
    fn unclosed_css_opener_does_not_consume_a_later_unrelated_close() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let source = concat!(
            "BEFORE\n",
            "[[module CSS]]\n",
            ".unclosed { color: red; }\n",
            "[[module ListPages]]\n",
            "%%title%%\n",
            "[[/module]]\n",
            "AFTER",
        );
        let mut wikitext = source.to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let (styles, edits) =
            extract_css_modules(&mut wikitext, &page_info, &settings, &mut compat_html);

        // #4531 Case A: the unclosed opener is a body-less token, so its
        // placeholder remains visible and the intervening module and body
        // stay visible instead of being cross-consumed to the later close.
        assert!(styles.is_empty());
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].replacement_len, CSS_MODULE_PLACEHOLDER.len());
        assert_eq!(
            wikitext,
            concat!(
                "BEFORE\n",
                "[[module CSS]]\n/**/\n[[/module]]",
                ".unclosed { color: red; }\n",
                "[[module ListPages]]\n",
                "%%title%%\n",
                "[[/module]]\n",
                "AFTER",
            )
        );
    }

    #[test]
    fn hidden_css_modules_leave_empty_tokens_between_wikitext_blocks() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        for (source, expected) in [
            (
                "[[div]]\n[[module CSS]]\n.x{}\n[[/module]]\n[[/div]]",
                "[[div]]\n[[module CSS]]\n/**/\n[[/module]]\n[[/div]]",
            ),
            (
                "a\n[[module CSS]]\n.x{}\n[[/module]]\nb",
                "a\n[[module CSS]]\n/**/\n[[/module]]\nb",
            ),
            (
                "a\n[[module CSS]]\nb",
                "a\n[[module CSS]]\n/**/\n[[/module]]b",
            ),
            (
                "a\n[[module CSS]]\n\n[[/module]]\nb",
                "a\n[[module CSS]]\n[[/module]]\nb",
            ),
            (
                "[[table]]\n[[module CSS]]\n.x{}\n[[/module]]\n[[/table]]",
                "[[table]]\n[[module CSS]]\n/**/\n[[/module]]\n[[/table]]",
            ),
            (
                "* item\n[[module CSS]]\n.x{}\n[[/module]]\n* next",
                "* item\n[[module CSS]]\n/**/\n[[/module]]\n* next",
            ),
            (
                "> quote\n[[module CSS]]\n.x{}\n[[/module]]\n> next",
                "> quote\n[[module CSS]]\n/**/\n[[/module]]\n> next",
            ),
        ] {
            let mut wikitext = source.to_owned();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (styles, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            if source.contains(".x{}") {
                assert_eq!(styles, [".x{}"], "{source}");
            } else {
                assert!(styles.is_empty(), "{source}");
            }
            assert_eq!(edits.len(), 1, "{source}");
            let replacement_len = if source.contains("\n\n") {
                EMPTY_CSS_MODULE.len()
            } else {
                CSS_MODULE_PLACEHOLDER.len()
            };
            assert_eq!(edits[0].replacement_len, replacement_len, "{source}");
            assert_eq!(wikitext, expected, "{source}");

            let (styles, _) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            assert!(styles.is_empty(), "{source}");
            assert_eq!(wikitext, expected, "{source}");
        }
    }

    #[test]
    fn unclosed_css_opener_does_not_steal_a_following_valid_css_close() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let unclosed = "[[module CSS]]\n.unclosed { color: red; }\n";
        let valid = "[[module CSS]]\n.valid { color: blue; }\n[[/module]]";
        let source = format!("{unclosed}\n{valid}");
        let mut wikitext = source.clone();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let (styles, edits) =
            extract_css_modules(&mut wikitext, &page_info, &settings, &mut compat_html);

        assert_eq!(styles, [".valid { color: blue; }"]);
        assert_eq!(edits.len(), 2);
        assert_eq!(wikitext, ".unclosed { color: red; }\n\n");
    }

    #[test]
    fn css_close_is_not_anchored_and_empty_body_is_kept() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

        // #4531 Case B: an inline closer ends the CSS body.
        let mut wikitext =
            "[[module CSS]]\nbody { color: red; }[[/module]]\nAfter".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let (styles, edits) =
            extract_css_modules(&mut wikitext, &page_info, &settings, &mut compat_html);
        assert_eq!(styles, ["body { color: red; }"]);
        assert_eq!(edits.len(), 1);
        assert_eq!(wikitext, "\nAfter");

        let mut wikitext = "[[module CSS]]\n\n[[/module]]".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let (styles, edits) =
            extract_css_modules(&mut wikitext, &page_info, &settings, &mut compat_html);
        assert!(styles.is_empty());
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].replacement_len, EMPTY_CSS_MODULE.len());
        assert_eq!(wikitext, EMPTY_CSS_MODULE);
    }

    #[test]
    fn css_prefixes_ranges_and_expanded_markers_follow_issue_4531_and_4528() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let extract = |source: &str| {
            let mut wikitext = source.to_owned();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (styles, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            (wikitext, styles, edits)
        };

        // #4531 Case C: `cssfoo`/`css-foo` are other module names, not CSS.
        for name in ["cssfoo", "css-foo", "css/bar"] {
            let source =
                format!("[[module {name}]]\nbody {{ color: red; }}\n[[/module]]");
            let (wikitext, styles, edits) = extract(&source);
            assert!(styles.is_empty(), "{name}");
            assert!(edits.is_empty(), "{name}");
            assert_eq!(wikitext, source, "{name}");
        }

        // #4528: range operators survive; tag/comment breakouts do not.
        let source = concat!(
            "[[module CSS]]\n",
            "@media (width <= 767px) { .a { color: red; } }\n",
            "@container (width < 40rem) { .b { color: blue; } }\n",
            ".x::after { content: \"</STYLE><!--<meta>\"; }\n",
            "[[/module]]",
        );
        let (_, styles, _) = extract(source);
        assert_eq!(styles.len(), 1);
        assert!(styles[0].contains("(width <= 767px)"), "{}", styles[0]);
        assert!(styles[0].contains("(width < 40rem)"), "{}", styles[0]);
        assert!(styles[0].contains(r"\3C /STYLE>"), "{}", styles[0]);
        assert!(styles[0].contains(r"\3C !--"), "{}", styles[0]);
        assert!(styles[0].contains(r"\3C meta>"), "{}", styles[0]);
        assert!(!styles[0].to_ascii_lowercase().contains("</style"));

        // #4531 Case A (raw openers): Rate/ListPages stay outside the CSS.
        let source = concat!(
            "[[module CSS]]\n",
            "[[module Rate]]\n",
            "Visible body\n",
            "[[module ListPages range=\".\"]]\n",
            "> %%title_linked%%\n",
            "[[/module]]",
        );
        let (wikitext, styles, edits) = extract(source);
        assert!(styles.is_empty());
        assert_eq!(edits.len(), 1);
        assert!(wikitext.starts_with("[[module Rate]]"), "{wikitext}");
        assert!(wikitext.contains("Visible body"), "{wikitext}");

        // #4531 Case A (already-expanded markers): same outcome, while a
        // sole projection marker still extracts as the CSS body.
        let marker = format!("WIKIJUMPWIKIDOTCOMPATHTML{}X", "a".repeat(32));
        let source =
            format!("[[module CSS]]\n{marker}\nVisible body\n[[/module]]\nAFTER");
        let (wikitext, styles, _) = extract(&source);
        assert!(styles.is_empty());
        assert!(wikitext.contains(&marker), "{wikitext}");
        assert!(wikitext.contains("Visible body"), "{wikitext}");

        let source = format!("[[module CSS]]\n{marker}\n[[/module]]");
        let (wikitext, styles, edits) = extract(&source);
        assert_eq!(styles, [marker.as_str()]);
        assert_eq!(edits.len(), 1);
        assert_eq!(wikitext, "");
    }

    #[test]
    fn css_module_owns_a_close_left_raw_by_a_whitespace_body_head() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        for source in [
            "[[module CSS]]\n[[module ListPages name=\"missing-x\"]]\n[[/module]]\n\nz",
            "[[module CSS]]\n.a{color:red}\n[[module ListPages name=\"missing-x\"]]\n \n[[/module]]\n\nz",
        ] {
            let mut wikitext = source.to_owned();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (styles, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            assert_eq!(styles.len(), 1, "source: {source}");
            assert_eq!(edits.len(), 1, "source: {source}");
            assert_eq!(wikitext, "\n\nz", "source: {source}");
        }
    }

    #[test]
    fn scss_module_and_css_lang_scss_compile_to_css() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

        for source in [
            "[[module scss]]\n$c: #901;\n.box { color: $c; &:hover { opacity: 0.8; } }\n[[/module]]\nbody",
            "[[module css lang=\"scss\"]]\n$c: #901;\n.box { color: $c; &:hover { opacity: 0.8; } }\n[[/module]]\nbody",
        ] {
            let mut wikitext = source.to_owned();
            let mut compat_html = CompatHtmlFragments::new(&wikitext);
            let (styles, edits) = extract_css_modules(
                &mut wikitext,
                &page_info,
                &settings,
                &mut compat_html,
            );
            assert_eq!(styles.len(), 1, "source: {source}");
            assert_eq!(edits.len(), 1, "source: {source}");
            assert!(
                styles[0].contains(".box {\n  color: #901;"),
                "{}",
                styles[0]
            );
            assert!(
                styles[0].contains(".box:hover {\n  opacity: 0.8;"),
                "{}",
                styles[0]
            );
            assert_eq!(wikitext, "\nbody");
        }
    }

    fn sample_page(
        category: Option<&'static str>,
        tags: &[&'static str],
    ) -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("test"),
            category: category.map(Cow::Borrowed),
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: tags.iter().copied().map(Cow::Borrowed).collect(),
            language: Cow::Borrowed("en"),
        }
    }

    fn page_settings() -> WikitextSettings {
        WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot)
    }

    /// The styles of `source` and the text left behind.
    fn extracted(source: &str, settings: &WikitextSettings) -> (Vec<String>, String) {
        let mut wikitext = source.to_owned();
        let mut compat_html = CompatHtmlFragments::new(source);
        let (styles, edits) = extract_css_modules(
            &mut wikitext,
            &sample_page(None, &[]),
            settings,
            &mut compat_html,
        );
        assert_eq!(edits.is_empty(), wikitext == source, "{edits:?}");
        (styles, wikitext)
    }

    #[test]
    fn css_modules_stay_text_where_page_syntax_is_off() {
        let settings = WikitextSettings {
            enable_page_syntax: false,
            ..page_settings()
        };
        let source = "[[module CSS]]\na {}\n[[/module]]\n[[module ListPages]][[/module]]";
        assert_eq!(
            extracted(source, &settings),
            (Vec::new(), source.to_owned()),
        );
        let mut wikitext = source.to_owned();
        assert!(
            protect_css_modules_before_first_list_pages(&mut wikitext, &settings)
                .is_none()
        );
        assert_eq!(wikitext, source);
    }

    #[test]
    fn a_page_list_with_no_css_before_it_needs_no_protection() {
        for source in [
            "[[module ListPages]][[/module]]\n[[module CSS]]\na {}\n[[/module]]",
            "text\n[[module ListPages]][[/module]]",
            "[[module CSS]]\na {}\n[[/module]]",
        ] {
            let mut wikitext = source.to_owned();
            assert!(
                protect_css_modules_before_first_list_pages(
                    &mut wikitext,
                    &page_settings()
                )
                .is_none(),
                "{source}",
            );
            assert_eq!(wikitext, source);
        }
    }

    #[test]
    fn a_css_body_starts_on_the_line_after_its_head() {
        for (after_head, expected) in [
            ("\nb", Some(1)),
            (" \t\nb", Some(3)),
            ("\t\r\nb", Some(3)),
            ("\rb", None),
            (" b\n", None),
            ("", None),
        ] {
            assert_eq!(
                css_module_body_start(after_head, 0),
                expected,
                "{after_head:?}"
            );
        }
        let inline = "[[module CSS show=\"yes\"]] a {}\n[[/module]]";
        assert_eq!(
            extracted(inline, &page_settings()),
            (Vec::new(), inline.to_owned()),
        );
    }

    #[test]
    fn only_a_css_head_at_the_start_of_a_line_forms_a_css_module() {
        let forms = |pattern: &str, source: &str| {
            let head = Regex::new(pattern).unwrap();
            css_module_head_forms(source, &head.find(source).unwrap())
        };
        let any = r"\[\[module[^\]]*\]\]";
        for (source, expected) in [
            ("[[module CSS]]\na {}", true),
            ("x\n[[module CSS]] \t\r\na {}", true),
            ("[[module CSS show=\"yes\"]]a {}", true),
            ("[[module CSS]]a {}", false),
            (" [[module CSS]]\na {}", false),
            ("[[module Rate]]\n", false),
        ] {
            assert_eq!(forms(any, source), expected, "{source:?}");
        }
    }

    #[test]
    fn text_beside_an_expanded_module_means_the_close_belongs_to_it() {
        let marker = "WIKIJUMPWIKIDOTCOMPATTEXTdcd458543cd34e63970aa0fa1481b070I1X";
        for (body, expected) in [
            (format!(" {marker}\n{marker} "), false),
            (format!("a {marker}"), true),
            (format!("{marker} a"), true),
            (format!("[!-- {marker} --] a"), false),
            ("a".to_owned(), false),
        ] {
            assert_eq!(
                body_contains_nested_module_opener(
                    &body,
                    &LiteralRegionIndex::new(&body),
                    0,
                    body.len(),
                ),
                expected,
                "{body}",
            );
        }
    }

    #[test]
    fn broken_scss_is_kept_behind_a_comment_with_the_error() {
        let (styles, _) = extracted(
            "[[module SCSS]]\n.a { color: \n[[/module]]",
            &page_settings(),
        );
        assert_eq!(styles.len(), 1);
        assert!(styles[0].starts_with("/* scss error: "), "{}", styles[0]);
        assert!(styles[0].ends_with(" */\n.a { color: "), "{}", styles[0]);

        let (styles, _) = extracted(
            "[[module CSS lang=\"scss\"]]\n.a { .b { color: red; } }\n[[/module]]",
            &page_settings(),
        );
        assert_eq!(styles.len(), 1);
        assert!(styles[0].contains(".a .b"), "{}", styles[0]);
    }

    #[test]
    fn runtime_styles_whose_marker_is_gone_come_last() {
        let mut source = "[[module CSS]]\n.own {}\n[[/module]]".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&source);
        let styles = extract_css_modules_with_runtime_insertions(
            &mut source,
            &sample_page(None, &[]),
            &page_settings(),
            &mut compat_html,
            vec![RuntimeCssInsertion {
                marker: "WIKIJUMPWIKIDOTCOMPATTEXTdcd458543cd34e63970aa0fa1481b070I1X"
                    .to_owned(),
                styles: vec![".child {}".to_owned()],
            }],
        );
        assert_eq!(styles, [".own {}", ".child {}"]);
    }

    #[test]
    fn css_head_arguments_set_visibility_language_and_loading() {
        let flags = |show, disable, scss| CssModuleFlags {
            show,
            disable,
            scss,
        };
        for (head, expected) in [
            ("[[module CSS]]", CssModuleFlags::default()),
            ("[[module Rate]]", CssModuleFlags::default()),
            ("[[module SCSS]]", flags(CssModuleShow::Hidden, false, true)),
            (
                "[[module CSS show=\"yes\" disable=\"true\" ]]",
                flags(CssModuleShow::Shown, true, false),
            ),
            (
                "[[module CSS disable=\"no\" type=\"SCSS\"]]",
                flags(CssModuleShow::Hidden, false, true),
            ),
            (
                "[[module CSS lang=\"css\" show=\"true\"]]",
                flags(CssModuleShow::Shown, false, false),
            ),
            ("[[module CSS show=\"true\"x]]", CssModuleFlags::default()),
            (
                "[[module CSS media=\"print\" show=\"iftags:+a -b\"]]",
                flags(CssModuleShow::IfTags("+a -b".to_owned()), false, false),
            ),
            (
                "[[module CSS show=\"ifcategory:docs\"]]",
                flags(CssModuleShow::IfCategory("docs".to_owned()), false, false),
            ),
            ("[[module CSS show=\"maybe\"]]", CssModuleFlags::default()),
            ("[[module CSS show=\"true]]", CssModuleFlags::default()),
        ] {
            assert_eq!(css_module_flags(head), expected, "{head}");
        }
    }

    #[test]
    fn conditional_visibility_follows_the_page() {
        let page = sample_page(Some("docs"), &["a"]);
        let default_category = sample_page(None, &[]);
        for (show, on_page, on_default) in [
            (CssModuleShow::Hidden, false, false),
            (CssModuleShow::Shown, true, true),
            (CssModuleShow::IfTags("+a".to_owned()), true, false),
            (CssModuleShow::IfTags("-a".to_owned()), false, true),
            (CssModuleShow::IfTags(String::new()), false, false),
            (CssModuleShow::IfTags("+".to_owned()), false, false),
            (CssModuleShow::IfCategory("docs".to_owned()), true, false),
            (
                CssModuleShow::IfCategory("_default".to_owned()),
                false,
                true,
            ),
            (CssModuleShow::IfCategory("-".to_owned()), false, false),
        ] {
            assert_eq!(show.is_visible(&page), on_page, "{show:?}");
            assert_eq!(show.is_visible(&default_category), on_default, "{show:?}");
        }
        for (arguments, expected) in [
            ("", false),
            (" show=\"yes\" ", false),
            (" show=\"iftags:+a\"", true),
            (" media=\"print\" show=\"ifcategory:docs\"", true),
            (" disable=\"iftags:+a\"", false),
        ] {
            assert_eq!(
                css_module_arguments_have_conditional_show(arguments),
                expected,
                "{arguments}",
            );
        }
    }
}
