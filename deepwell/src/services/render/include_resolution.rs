use super::compat::text_fragments::CompatTextFragments;
use super::include_attachment_owners::wikidot_include_directive_ranges_with_work;
use super::list_pages::content_sections::ContentSectionSelector;
use super::literal_regions::LiteralRegionIndex;
use super::service::escape_list_pages_html_attr;
#[cfg(test)]
use crate::error::prelude::{Error, ErrorType, ExnError, Result};
use crate::utils::locale_is_japanese;
use ftml::data::PageRef;
#[cfg(test)]
use ftml::includes::FetchedPage;
use ftml::includes::IncludeRef;
use ftml::layout::Layout;
#[cfg(test)]
use ftml::prelude::Includer;
use regex::{Regex, RegexBuilder};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::LazyLock;

static EMPTY_INCLUDE_TARGET_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"^[ \t]*(?P<opening>\[\[include[ \t]+\]\])[ \t]*(?:\r?\n|$)")
        .case_insensitive(true)
        .multi_line(true)
        .build()
        .unwrap()
});
static INCLUDE_TARGET_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"^[ \t]*(?P<opening>\[\[[ \t\n]*include\s+(?P<target>[^\s|\]]+))")
        .case_insensitive(true)
        .multi_line(true)
        .build()
        .unwrap()
});

pub(super) fn missing_include_source(
    page: &str,
    site: Option<&str>,
    language: &str,
) -> String {
    let message = missing_include_message(page, site, language);
    format!("[[div class=\"error-block\"]]\n{message}\n[[/div]]")
}

fn missing_site_include_source(site: &str) -> String {
    let site = escape_missing_include_component(site);
    format!("[[div class=\"error-block\"]]\nSite {site} cannot be found.\n[[/div]]")
}

fn spaced_empty_separator_missing_include_source(
    page: &str,
    site: Option<&str>,
    compat_text: &mut CompatTextFragments,
    language: &str,
) -> String {
    let opener = compat_text.push_escaped_html_text(r#"[[div class="error-block"]]"#);
    let message = missing_include_message(page, site, language);
    format!("{opener}\n{message}")
}

fn escape_missing_include_component(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("&#34;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '[' => escaped.push_str("&#91;"),
            ']' => escaped.push_str("&#93;"),
            character if character.is_control() => {
                write!(escaped, "&#{};", character as u32)
                    .expect("String write cannot fail");
            }
            character => escaped.push(character),
        }
    }
    escaped
}

fn missing_include_message(page: &str, site: Option<&str>, language: &str) -> String {
    let (edit_url, absolute) = match site {
        Some(site) => (format!("https://{site}.wikidot.com/{page}/edit/true"), true),
        None => (format!("/{page}/edit/true"), false),
    };
    let page = escape_missing_include_component(page);
    let edit_url = escape_missing_include_component(&edit_url);
    let create = if locale_is_japanese(language) {
        "ページを作成する"
    } else {
        "create it now"
    };
    // Live Wikidot generates the single-bracket link form for the
    // absolute cross-site edit URL. The [[a href="..."]] form used
    // for the root-relative same-site URL cannot carry an absolute
    // URL: the parser autolinks the URL inside the attribute and
    // leaves the element brackets literal (jp/scp-oct-hub).
    let link = if absolute {
        format!("[{edit_url} {create}]")
    } else {
        format!("[[a href=\"{edit_url}\"]]{create}[[/a]]")
    };
    if locale_is_japanese(language) {
        // Wikidot's Japanese rendering of this message, as served by
        // Japanese-language sites: the page name follows the topic
        // marker with no quotation marks, and the create-page link
        // directly abuts the closing parenthesis.
        format!("インクルードを行おうとしたページ、 {page}は存在しません({link})")
    } else {
        format!("Included page \"{page}\" does not exist ({link})")
    }
}

pub(super) fn split_include_target_section(
    target: &str,
) -> Option<(&str, ContentSectionSelector)> {
    let (base_target, raw_selector) = target.strip_suffix('}')?.rsplit_once('{')?;
    if base_target.is_empty() {
        return None;
    }
    let selector = ContentSectionSelector::parse(raw_selector)?;
    PageRef::parse_include(base_target).ok()?;
    Some((base_target, selector))
}

const REVISION_SUFFIX: &str = "@rev=";

pub(super) fn may_have_pinned_includes(wikitext: &str, layout: Layout) -> bool {
    layout == Layout::Wikijump && wikitext.contains(REVISION_SUFFIX)
}

pub(crate) fn may_compose_pinned_includes(source: &str, layout: Layout) -> bool {
    layout == Layout::Wikijump
        && (source.contains(REVISION_SUFFIX)
            || super::service::has_include_opening_candidate(source))
}

/// Whether the source includes a page from a site other than the current
/// one. The rendered output of such an include depends on the other site's
/// content, revisions, and permission fences, so a caller whose freshness
/// guarantees cover only the current site must not reuse it.
pub(crate) fn has_include_from_other_site(
    source: &str,
    current_site_slug: &str,
    settings: &ftml::settings::WikitextSettings,
) -> bool {
    if !super::service::has_include_opening_candidate(source) {
        return false;
    }
    let current_site_slug = current_site_slug.trim().to_ascii_lowercase();
    collect_include_display_pages(source, settings)
        .keys()
        .any(|page| match page.site() {
            Some(site) => site.to_ascii_lowercase() != current_site_slug,
            None => false,
        })
}

fn include_target_matches(wikitext: &str) -> Vec<regex::Captures<'_>> {
    let (matches, work) = include_target_matches_with_work(wikitext);
    crate::scan_work::record_scan_work_units(work);
    matches
}

pub(super) fn include_target_matches_with_work(
    wikitext: &str,
) -> (Vec<regex::Captures<'_>>, usize) {
    let (ranges, directive_work) = wikidot_include_directive_ranges_with_work(wikitext);
    let (matches, match_work) = include_target_matches_in_ranges(wikitext, &ranges);
    (matches, directive_work + match_work)
}

fn include_target_matches_in_ranges<'a>(
    wikitext: &'a str,
    directive_ranges: &[std::ops::Range<usize>],
) -> (Vec<regex::Captures<'a>>, usize) {
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut literals = literal_regions.monotone_cursor();
    let mut directives = directive_ranges.iter().peekable();
    let mut work = wikitext.len() * 2;
    let mut matches = Vec::new();
    for captures in INCLUDE_TARGET_REGEX.captures_iter(wikitext) {
        let start = captures
            .name("opening")
            .expect("include capture has an opening")
            .start();
        work += 1;
        while directives.next_if(|range| range.start < start).is_some() {
            work += 1;
        }
        if directives.peek().is_some_and(|range| range.start == start)
            && !literals.contains(start)
        {
            matches.push(captures);
        }
    }
    (matches, work + literals.advances())
}

pub(super) fn collect_include_display_pages(
    wikitext: &str,
    settings: &ftml::settings::WikitextSettings,
) -> HashMap<PageRef, VecDeque<String>> {
    let mut pages = HashMap::<PageRef, VecDeque<String>>::new();
    let scan = include_scan(wikitext, settings);
    for scanned in scan.occurrences() {
        let page_ref = scanned.include.page_ref().clone();
        let target = strip_typed_include_suffixes(scanned.raw_target);
        let raw_page = match target
            .strip_prefix(':')
            .and_then(|value| value.split_once(':'))
        {
            Some((site, page)) if page.is_empty() && !site.is_empty() => site,
            Some((_site, page)) => page,
            None => target,
        };
        let raw_page = raw_page
            .find(['#', '/'])
            .map_or(raw_page, |index| &raw_page[..index]);
        pages
            .entry(page_ref)
            .or_default()
            .push_back(raw_page.to_ascii_lowercase());
    }
    pages
}

pub(super) fn include_scan_settings(
    settings: &ftml::settings::WikitextSettings,
) -> ftml::settings::WikitextSettings {
    let mut settings = settings.clone();
    settings.layout = Layout::Wikijump;
    settings
}

pub(super) fn include_scan<'source>(
    source: &'source str,
    settings: &ftml::settings::WikitextSettings,
) -> ftml::includes::IncludeScan<'source> {
    let scan_settings = include_scan_settings(settings);
    ftml::includes::IncludeScan::new_with_syntax(
        source,
        source,
        &scan_settings,
        |range| !settings.layout.legacy() || !include_target_has_revision(&source[range]),
    )
}

pub(super) fn scan_include_refs(
    source: &str,
    settings: &ftml::settings::WikitextSettings,
) -> Vec<IncludeRef<'static>> {
    include_scan(source, settings)
        .occurrences()
        .iter()
        .map(|scanned| super::service::own_include_ref(&scanned.include))
        .collect()
}

fn include_target_has_revision(directive: &str) -> bool {
    let Some((_, target)) = directive.split_once(char::is_whitespace) else {
        return false;
    };
    let target = target.trim_start();
    let target = target
        .split(|character: char| character.is_ascii_whitespace() || character == '|')
        .next()
        .unwrap_or_default();
    target.contains(REVISION_SUFFIX)
}

fn has_cross_site_fullnames(display_pages: &HashMap<PageRef, VecDeque<String>>) -> bool {
    display_pages.iter().any(|(page, names)| {
        page.site().is_some()
            && names.iter().any(|name| name.matches(':').nth(1).is_some())
    })
}

pub(super) fn requires_fullname_lookup(
    source: &str,
    settings: &ftml::settings::WikitextSettings,
) -> bool {
    source.matches(':').nth(3).is_some()
        && super::service::has_include_opening_candidate(source)
        && has_cross_site_fullnames(&collect_include_display_pages(source, settings))
}

pub(super) fn resolve_cross_site_fullnames(
    includes: &mut [IncludeRef<'_>],
    display_pages: &mut HashMap<PageRef, VecDeque<String>>,
) {
    if !has_cross_site_fullnames(display_pages) {
        return;
    }

    let mut originals = std::mem::take(display_pages);
    for include in includes {
        let parsed = include.page_ref();
        let Some(name) = originals.get_mut(parsed).and_then(VecDeque::pop_front) else {
            continue;
        };
        if parsed.site().is_some()
            && let Some((prefix, suffix)) = name.rsplit_once(':')
            && prefix.contains(':')
            && !name.split(':').any(str::is_empty)
            && parsed
                .page()
                .rsplit_once(':')
                .is_some_and(|(category, page)| {
                    page == suffix && category == prefix.replace(':', "-")
                })
        {
            let mut page = parsed.clone();
            page.page.clone_from(&name);
            *include = IncludeRef::with_arguments(
                page,
                include.variables().clone(),
                include.arguments().clone(),
            )
            .with_spaced_empty_separator(include.has_spaced_empty_separator())
            .with_revision(include.revision())
            .with_section(
                include
                    .section()
                    .map(|section| Cow::Owned(section.to_owned())),
            );
        }
        display_pages
            .entry(include.page_ref().clone())
            .or_default()
            .push_back(name);
    }
}

pub(super) fn align_include_directive_ranges(
    wikitext: &str,
    includes: &[IncludeRef<'_>],
) -> Option<Vec<std::ops::Range<usize>>> {
    let (directive_ranges, work) = wikidot_include_directive_ranges_with_work(wikitext);
    crate::scan_work::record_scan_work_units(work);
    if directive_ranges.len() == includes.len() {
        return Some(directive_ranges);
    }
    if directive_ranges.len() < includes.len() {
        return None;
    }
    // The textual directive scan also counts include-shaped text that
    // ftml never collects (prose mentions of an include, blockquote
    // examples), so a plain count comparison cannot align the two
    // enumerations. Realign by page reference instead: keep the
    // directives whose line-start targets parse to exactly the
    // collected references, in order.
    let (matches, work) = include_target_matches_in_ranges(wikitext, &directive_ranges);
    crate::scan_work::record_scan_work_units(work);
    let mut parsed = Vec::new();
    for captures in matches {
        let opening = captures
            .name("opening")
            .expect("include capture has an opening");
        let target = &captures["target"];
        let revision = include_target_revision(target);
        let target = strip_typed_include_suffixes(target);
        let Ok(page_ref) = PageRef::parse_include(target) else {
            continue;
        };
        parsed.push((opening.start(), page_ref, revision));
    }
    let mut aligned = Vec::with_capacity(includes.len());
    let mut include_index = 0;
    for (start, parsed_ref, revision) in parsed {
        let Some(include) = includes.get(include_index) else {
            break;
        };
        if parsed_ref == *include.page_ref() && revision == include.revision() {
            aligned.push(start);
            include_index += 1;
        }
    }
    if include_index != includes.len() {
        return None;
    }
    let by_start = directive_ranges
        .iter()
        .map(|range| (range.start, range.clone()))
        .collect::<HashMap<_, _>>();
    aligned
        .iter()
        .map(|start| by_start.get(start).cloned())
        .collect()
}

fn include_target_revision(target: &str) -> Option<u32> {
    let (_, revision) = target.rsplit_once(REVISION_SUFFIX)?;
    revision.parse().ok()
}

fn strip_typed_include_suffixes(target: &str) -> &str {
    let mut target = target;
    if let Some(without_close) = target.strip_suffix('}')
        && let Some((base, selector)) = without_close.rsplit_once('{')
        && ContentSectionSelector::parse(selector).is_some()
    {
        target = base;
    }
    if let Some((base, revision)) = target.rsplit_once(REVISION_SUFFIX)
        && !revision.is_empty()
        && revision.bytes().all(|byte| byte.is_ascii_digit())
    {
        target = base;
    }
    target
}

pub(super) fn wikitext_has_executable_include(
    wikitext: &str,
    settings: &ftml::settings::WikitextSettings,
) -> bool {
    !collect_include_display_pages(wikitext, settings).is_empty()
}

pub(super) fn collect_missing_include_replacements(
    includes: &[IncludeRef<'_>],
    fetched_pages: &[Option<String>],
    missing_sites: &[bool],
    include_display_pages: &mut HashMap<PageRef, VecDeque<String>>,
    compat_text: &mut CompatTextFragments,
    language: &str,
) -> VecDeque<String> {
    includes
        .iter()
        .zip(fetched_pages)
        .enumerate()
        .rev()
        .filter(|(_, (_, fetched_page))| fetched_page.is_none())
        .map(|(index, (include, _))| {
            let site_missing = missing_sites.get(index).copied().unwrap_or(false);
            let display_page = include_display_pages
                .get_mut(include.page_ref())
                .and_then(VecDeque::pop_back)
                .unwrap_or_else(|| include.page_ref().page().to_owned());
            if let Some(replacement) =
                wikidot_html5player_include_replacement(include, compat_text)
            {
                replacement
            } else if is_optional_no_visible_wikidot_include(include.page_ref()) {
                String::new()
            } else if site_missing && let Some(site) = include.page_ref().site() {
                missing_site_include_source(site)
            } else if include.has_spaced_empty_separator() {
                spaced_empty_separator_missing_include_source(
                    &display_page,
                    include.page_ref().site(),
                    compat_text,
                    language,
                )
            } else {
                missing_include_source(&display_page, include.page_ref().site(), language)
            }
        })
        .collect()
}

/// Expands Wikidot's `:snippets:html5player` cross-site include into the
/// HTML5 audio player its snippet pages produce. The snippet lives on
/// snippets.wikidot.com, so a local include lookup cannot fetch it; the
/// argument expansion below reproduces the html5audio snippet: a
/// metadata-preload audio element with controls, optional autoplay, and a
/// source child for the URL.
fn wikidot_html5player_include_replacement(
    include: &IncludeRef<'_>,
    compat_text: &mut CompatTextFragments,
) -> Option<String> {
    let page_ref = include.page_ref();
    if !page_ref
        .site()
        .is_some_and(|site| site.eq_ignore_ascii_case("snippets"))
        || !page_ref.page().eq_ignore_ascii_case("html5player")
    {
        return None;
    }

    let argument = |name: &str| {
        include
            .arguments()
            .iter()
            .find(|(key, _)| key.as_ref() == name)
            .map(|(_, value)| value.as_ref())
    };
    if !argument("type")
        .is_some_and(|media_type| media_type.eq_ignore_ascii_case("audio"))
    {
        return None;
    }

    let url = safe_html5player_media_url(argument("url")?)?;
    let autoplay = argument("autoplay").is_some_and(|value| value == "true");
    let audio = format!(
        r#"<audio preload="metadata" controls{}><source src="{}"></audio>"#,
        if autoplay { " autoplay" } else { "" },
        escape_list_pages_html_attr(url),
    );
    // Registered as a raw HTML fragment so FTML renders the marker as plain
    // text and the final restore inserts the element verbatim.
    Some(compat_text.push_raw_html_fragment(&audio))
}

/// Accepts only the URL shapes the player may load: absolute http(s) URLs
/// with a non-empty authority, or site-relative `/local--files/...` paths.
/// Everything else (other schemes, protocol-relative hosts, control
/// characters, embedded whitespace) is rejected so the include falls back to
/// the ordinary missing-include rendering instead of emitting markup.
fn safe_html5player_media_url(url: &str) -> Option<&str> {
    if url.is_empty()
        || url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return None;
    }
    if url.starts_with('/') {
        return url.starts_with("/local--files/").then_some(url);
    }

    let lowercase = url.to_ascii_lowercase();
    let rest = lowercase
        .strip_prefix("https://")
        .or_else(|| lowercase.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (!authority.is_empty()).then_some(url)
}

#[derive(Debug)]
#[cfg(test)]
pub(super) struct PreparedIncluder {
    pub(super) pages: Vec<Option<String>>,
    pub(super) missing_replacements: VecDeque<String>,
    pub(super) language: String,
}

#[cfg(test)]
impl<'t> Includer<'t> for PreparedIncluder {
    type Error = ExnError;

    fn include_pages(
        &mut self,
        includes: &[IncludeRef<'t>],
    ) -> Result<Vec<FetchedPage<'t>>> {
        if includes.len() != self.pages.len() {
            return Err(Error::new(
                "include expansion returned mismatched page references",
                ErrorType::Render,
            )
            .into());
        }

        Ok(includes
            .iter()
            .zip(std::mem::take(&mut self.pages))
            .map(|(include, content)| FetchedPage {
                page_ref: include.page_ref().clone(),
                content: content.map(Cow::Owned),
            })
            .collect())
    }

    fn no_such_include(&mut self, page_ref: &PageRef) -> Result<Cow<'t, str>> {
        let Some(replacement) = self.missing_replacements.pop_front() else {
            return Ok(wikidot_no_such_include_replacement(
                page_ref,
                &self.language,
            ));
        };
        Ok(Cow::Owned(replacement))
    }
}

#[cfg(test)]
pub(super) fn wikidot_no_such_include_replacement(
    page_ref: &PageRef,
    language: &str,
) -> Cow<'static, str> {
    if is_optional_no_visible_wikidot_include(page_ref) {
        Cow::Borrowed("")
    } else {
        Cow::Owned(missing_include_source(
            page_ref.page(),
            page_ref.site(),
            language,
        ))
    }
}

fn is_optional_no_visible_wikidot_include(page_ref: &PageRef) -> bool {
    let Some(site) = page_ref.site() else {
        return false;
    };
    let page = page_ref.page();
    (site.eq_ignore_ascii_case("drizzles") && page.eq_ignore_ascii_case("raven"))
        || (site.eq_ignore_ascii_case("crom") && page.eq_ignore_ascii_case("pixel"))
}

pub(super) fn normalize_trailing_colon_include_targets(wikitext: &mut String) {
    let mut replacements = Vec::new();
    for captures in include_target_matches(wikitext) {
        let target = captures
            .name("target")
            .expect("include capture has a target");
        if let Some(normalized) = strip_trailing_colon_include_target(target.as_str()) {
            replacements.push((target.range(), normalized));
        }
    }
    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

fn strip_trailing_colon_include_target(target: &str) -> Option<String> {
    if !target.ends_with(':') {
        return None;
    }
    let page = match target.strip_prefix(':') {
        Some(qualified) if !qualified.starts_with(':') => {
            match qualified.split_once(':') {
                Some((_site, page)) => page,
                None => return None,
            }
        }
        Some(_) => return None,
        None => target,
    };
    let stripped = page.trim_end_matches(':');
    if stripped.is_empty() || stripped.len() == page.len() {
        return None;
    }
    let prefix_len = target.len() - page.len();
    let mut normalized = String::with_capacity(prefix_len + stripped.len());
    normalized.push_str(&target[..prefix_len]);
    normalized.push_str(stripped);
    Some(normalized)
}

pub(super) fn expand_malformed_include_targets(wikitext: &mut String, language: &str) {
    normalize_trailing_colon_include_targets(wikitext);
    if !EMPTY_INCLUDE_TARGET_REGEX.is_match(wikitext) {
        return;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut replacements = EMPTY_INCLUDE_TARGET_REGEX
        .captures_iter(wikitext)
        .filter_map(|captures| captures.name("opening"))
        .filter(|opening| {
            !opening.as_str().eq_ignore_ascii_case("[[include ]]")
                && !literal_regions.contains(opening.start())
        })
        .map(|opening| (opening.range(), missing_include_source("", None, language)))
        .collect::<Vec<_>>();
    replacements.sort_by_key(|(range, _)| range.start);
    for (range, replacement) in replacements.into_iter().rev() {
        wikitext.replace_range(range, &replacement);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display_pages_for(
        source: &str,
        layout: Layout,
    ) -> HashMap<PageRef, VecDeque<String>> {
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            layout,
        );
        collect_include_display_pages(source, &settings)
    }

    fn display_pages(source: &str) -> HashMap<PageRef, VecDeque<String>> {
        display_pages_for(source, Layout::Wikijump)
    }

    #[test]
    fn wikidot_display_scan_filters_revision_targets_before_fullname_alignment() {
        let source = concat!(
            "[[include :other:foo:bar:baz@rev=2]]\n",
            "[[include :other:foo-bar:baz]]",
        );
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            Layout::Wikidot,
        );
        let mut includes = scan_include_refs(source, &settings);
        let mut display_pages = collect_include_display_pages(source, &settings);

        assert_eq!(includes.len(), 1);
        resolve_cross_site_fullnames(&mut includes, &mut display_pages);
        assert_eq!(includes[0].page_ref().page(), "foo-bar:baz");
        assert!(has_include_from_other_site(source, "current", &settings));
        assert_eq!(display_pages.len(), 1);
        assert_eq!(
            display_pages[includes[0].page_ref()]
                .front()
                .map(String::as_str),
            Some("foo-bar:baz"),
        );

        let pinned_only = "[[include :other:foo:bar:baz@rev=2]]";
        assert!(!has_include_from_other_site(
            pinned_only,
            "current",
            &settings
        ));
        assert!(collect_include_display_pages(pinned_only, &settings).is_empty());

        let includes = vec![IncludeRef::page_only(includes[0].page_ref().clone())];
        let mut compat_text = CompatTextFragments::new(source);
        let replacements = collect_missing_include_replacements(
            &includes,
            &[None],
            &[],
            &mut display_pages,
            &mut compat_text,
            "en",
        );
        assert!(replacements[0].contains("Included page \"foo-bar:baz\" does not exist"));
        assert!(!replacements[0].contains("foo:bar:baz"));
    }

    #[test]
    fn wikidot_fullname_resolution_preserves_cross_site_section_selectors() {
        let source = "[[include :other:part:group:cell{2}]]";
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            Layout::Wikidot,
        );
        let mut includes = scan_include_refs(source, &settings);
        let mut display_pages = collect_include_display_pages(source, &settings);

        assert_eq!(includes.len(), 1);
        resolve_cross_site_fullnames(&mut includes, &mut display_pages);
        assert_eq!(includes[0].page_ref().page(), "part:group:cell");
        assert_eq!(includes[0].section(), Some("2"));
    }

    #[test]
    fn only_active_cross_site_fullnames_require_lookup_before_using_stored_html() {
        use super::super::url_arguments::wikitext_requires_runtime_render;

        for (source, expected) in [
            ("[[include :other:part:group:cell]]", true),
            ("[[include :other:part-group:cell]]", false),
            ("[[include part:group:cell]]", false),
            (
                "[[code]]\n[[include :other:part:group:cell]]\n[[/code]]",
                false,
            ),
        ] {
            assert_eq!(wikitext_requires_runtime_render(source), expected);
        }
    }

    #[test]
    fn cross_site_fullnames_distinguish_colliding_targets_in_source_order() {
        let targets = [
            ":other:part-a:body",
            ":other:Part:A:Body",
            ":other:part-a:body",
            ":other:part:a:body",
            "part:a:body",
            ":other:part::body",
            ":other:part:a:some_title",
        ];
        let source = targets
            .map(|target| format!("[[include {target}]]"))
            .join("\n");
        let mut pages = display_pages(&source);
        let mut includes = targets
            .map(|target| IncludeRef::page_only(PageRef::parse_include(target).unwrap()));
        let unchanged = includes[4..].to_vec();
        includes[1] = IncludeRef::new(
            includes[1].page_ref().clone(),
            [(Cow::Borrowed("param"), Cow::Borrowed("value"))].into(),
        )
        .with_spaced_empty_separator(true);
        let original = includes[1].clone();
        resolve_cross_site_fullnames(&mut includes, &mut pages);
        assert_eq!(includes[0].page_ref().page(), "part-a:body");
        assert_eq!(includes[1].page_ref().page(), "part:a:body");
        assert_eq!(includes[1].page_ref().site(), Some("other"));
        assert_eq!(includes[1].variables(), original.variables());
        assert_eq!(includes[1].arguments(), original.arguments());
        assert!(includes[1].has_spaced_empty_separator());
        assert_eq!(includes[0], includes[2]);
        assert_eq!(includes[1].page_ref(), includes[3].page_ref());
        assert_eq!(includes[4..], unchanged);
        assert_eq!(pages[includes[0].page_ref()].len(), 2);
        assert_eq!(pages[includes[1].page_ref()].len(), 2);

        let mut fragments = CompatTextFragments::new(&source);
        let missing = collect_missing_include_replacements(
            &includes[..2],
            &[None, None],
            &[false, false],
            &mut pages,
            &mut fragments,
            "en",
        );
        assert!(missing[0].contains("part:a:body"));
        assert!(missing[1].contains("part-a:body"));
    }

    #[test]
    fn cross_site_fullnames_leave_unmatched_references_untouched() {
        let mut pages = display_pages("[[include :other:a:b:c]]");
        let mut includes = [IncludeRef::page_only(PageRef::page_only("example"))];
        let original = includes.clone();
        resolve_cross_site_fullnames(&mut includes, &mut pages);
        assert_eq!(includes, original);
        let mut pages = display_pages("[[include :other:a-b:c]]");
        let copy = pages.clone();
        resolve_cross_site_fullnames(&mut includes, &mut pages);
        assert_eq!(pages, copy);
    }

    #[test]
    fn trailing_colon_include_targets_resolve_to_normalized_pages() {
        let mut source = concat!(
            "[[include :scp-wiki:component:license-box:]]\n",
            "[[include component:license-box-end:]]\n",
            "[[include :scp-wiki:theme:basalt: centertitle=a|acs-itemnum=a]]\n",
            "[[include :destinox:metodologia:]]\n",
        )
        .to_owned();
        expand_malformed_include_targets(&mut source, "en");
        assert!(source.contains("[[include :scp-wiki:component:license-box]]"));
        assert!(source.contains("[[include component:license-box-end]]"));
        assert!(
            source.contains(
                "[[include :scp-wiki:theme:basalt centertitle=a|acs-itemnum=a]]"
            )
        );
        assert!(source.contains("[[include :destinox:metodologia]]"));
        assert!(!source.contains(":]]"));

        let pages = display_pages(&source);
        let license = PageRef::page_and_site("scp-wiki", "component:license-box");
        assert_eq!(
            pages
                .get(&license)
                .and_then(|values| values.front())
                .map(String::as_str),
            Some("component:license-box"),
        );
        let basalt = PageRef::page_and_site("scp-wiki", "theme:basalt");
        assert_eq!(
            pages
                .get(&basalt)
                .and_then(|values| values.front())
                .map(String::as_str),
            Some("theme:basalt"),
        );

        let mut missing_source = "[[include :destinox:metodologia:]]".to_owned();
        normalize_trailing_colon_include_targets(&mut missing_source);
        let mut display_pages = display_pages(&missing_source);
        let includes = vec![IncludeRef::page_only(PageRef::page_and_site(
            "destinox",
            "metodologia",
        ))];
        let mut compat_text = CompatTextFragments::new(&missing_source);
        let replacements = collect_missing_include_replacements(
            &includes,
            &[None::<String>],
            &[],
            &mut display_pages,
            &mut compat_text,
            "en",
        );
        let replacement = replacements.front().expect("replacement exists");
        assert!(
            replacement.contains("Included page \"metodologia\" does not exist"),
            "{replacement}",
        );
        assert!(!replacement.contains("metodologia:"), "{replacement}");
    }

    #[test]
    fn optional_tracking_includes_stay_invisible_when_their_site_is_missing() {
        let source = "[[include :crom:pixel]]";
        let mut display_pages = display_pages(source);
        let includes = vec![IncludeRef::page_only(
            PageRef::parse_include(":crom:pixel").expect("include target parses"),
        )];
        let mut compat_text = CompatTextFragments::new(source);
        let replacements = collect_missing_include_replacements(
            &includes,
            &[None::<String>],
            &[true],
            &mut display_pages,
            &mut compat_text,
            "en",
        );
        assert_eq!(replacements.front().map(String::as_str), Some(""));
    }

    #[test]
    fn missing_site_includes_report_the_site_not_found() {
        for (target, site) in [
            (":no-such-site-xyz123:some-page", "no-such-site-xyz123"),
            (
                ":scp-wiki.wikidot.com.:component:license-box",
                "scp-wiki.wikidot.com.",
            ),
        ] {
            let source = format!("[[include {target}]]");
            let mut display_pages = display_pages(&source);
            let includes = vec![IncludeRef::page_only(
                PageRef::parse_include(target).expect("include target parses"),
            )];
            let mut compat_text = CompatTextFragments::new(&source);
            let replacements = collect_missing_include_replacements(
                &includes,
                &[None::<String>],
                &[true],
                &mut display_pages,
                &mut compat_text,
                "en",
            );
            let replacement = replacements.front().expect("replacement exists");
            assert_eq!(
                replacement,
                &format!(
                    "[[div class=\"error-block\"]]\nSite {site} cannot be found.\n[[/div]]"
                ),
                "missing site target: {target}",
            );
        }
    }

    #[test]
    fn trailing_colon_normalization_leaves_other_shapes_alone() {
        for source in [
            "[[include :scp-wiki:]]",
            "[[include ::page]]",
            "[[include ::page:]]",
            "[[include :scp-wiki:component:license-box-]]",
            "[[include :scp-wiki:component:license-box]]",
            "[[code]]\n[[include component:license-box:]]\n[[/code]]",
        ] {
            let mut rewritten = source.to_owned();
            normalize_trailing_colon_include_targets(&mut rewritten);
            assert_eq!(rewritten, source, "shape must be preserved: {source}");
        }
        let mut doubled = "[[include component:license-box::]]".to_owned();
        normalize_trailing_colon_include_targets(&mut doubled);
        assert_eq!(doubled, "[[include component:license-box]]");
    }

    #[test]
    fn targetless_include_spacing_matches_each_live_shape() {
        let mut source =
            "[[include ]]\n[[include  ]]\n[[include   ]]\n[[include     ]]\n[[include\t]]"
                .to_owned();
        expand_malformed_include_targets(&mut source, "en");
        assert!(source.starts_with("[[include ]]\n"));
        assert_eq!(
            source.matches("Included page \"\" does not exist").count(),
            4
        );
        assert_eq!(source.matches("href=\"//edit/true\"").count(), 4);
    }

    #[test]
    fn argumentless_include_without_spacing_remains_literal() {
        let mut source = "[[include]] [[INCLUDE]]".to_owned();
        let original = source.clone();
        expand_malformed_include_targets(&mut source, "en");
        assert_eq!(source, original);
    }

    #[test]
    fn empty_include_targets_inside_literal_blocks_remain_literal() {
        let mut source = "[[code]]\n[[include ]]\n[[/code]]".to_owned();
        let original = source.clone();
        expand_malformed_include_targets(&mut source, "en");
        assert_eq!(source, original);
    }

    #[test]
    fn incomplete_cross_site_targets_are_left_for_ftml_resolution() {
        let source = "[[include :scp-wiki:]]\n[[include ::page]]\n[[include :page:]]";
        let mut rewritten = source.to_owned();
        expand_malformed_include_targets(&mut rewritten, "en");
        assert_eq!(rewritten, source);
        let pages = display_pages(source);
        assert_eq!(
            pages
                .get(&PageRef::page_only("scp-wiki"))
                .and_then(|values| values.front())
                .map(String::as_str),
            Some("scp-wiki"),
        );
        assert_eq!(
            pages
                .get(&PageRef::page_only("page"))
                .and_then(|values| values.front())
                .map(String::as_str),
            Some("page"),
        );
    }

    #[test]
    fn malformed_include_targets_stay_literal_outside_line_start() {
        for source in [
            "Inline: see [[include ::existing-page]] here.",
            "> [[include :scp-wiki:]]",
            "[[include :scp-jp.wikidot.com:]]",
            "[[include ::foo.bar]]",
            "x [[include  ]] y",
            "> [[include  ]]",
            "[[include  ]] trailing",
        ] {
            let mut rewritten = source.to_owned();
            expand_malformed_include_targets(&mut rewritten, "en");
            assert_eq!(rewritten, source, "shape must stay literal: {source}");
        }
        let mut indented = "  [[include  ]]\n".to_owned();
        expand_malformed_include_targets(&mut indented, "en");
        assert!(
            indented.starts_with("  [[div class=\"error-block\"]]"),
            "{indented}"
        );
    }

    #[test]
    fn dotted_include_site_segments_key_on_the_host_stripped_site() {
        for (target, site) in [
            (":scp-wiki.wikidot.com:component:license-box", "scp-wiki"),
            (":SCP-WIKI.WIKIDOT.COM:component:license-box", "SCP-WIKI"),
            (
                ":scp-wiki.wikidot.com.:component:license-box",
                "scp-wiki.wikidot.com.",
            ),
        ] {
            let source = format!("[[include {target}]]");
            let pages = display_pages(&source);
            assert_eq!(pages.len(), 1, "one display page collected: {target}");
            let (key, values) = pages.iter().next().expect("display page present");
            assert_eq!(key.site(), Some(site), "dotted target site: {target}");
            assert_eq!(key.page(), "component:license-box");
            assert_eq!(
                values.front().map(String::as_str),
                Some("component:license-box"),
            );
            assert!(
                pages.contains_key(
                    &PageRef::parse_include(target)
                        .expect("dotted include target parses"),
                ),
                "display key must equal FTML's include PageRef: {target}",
            );
        }
        let plain =
            display_pages("[[include :scp-wiki.wikidot.com:component:license-box]]");
        assert!(
            plain.contains_key(&PageRef::page_and_site(
                "scp-wiki",
                "component:license-box",
            ))
        );
        let dotted =
            display_pages("[[include :scp-wiki.wikidot.com.:component:license-box]]");
        assert!(
            dotted.contains_key(
                &PageRef::parse_include(":scp-wiki.wikidot.com.:component:license-box")
                    .expect("dotted include target parses"),
            )
        );
        assert!(
            !dotted.contains_key(&PageRef::page_and_site(
                "scp-wiki",
                "component:license-box",
            ))
        );
        let uppercase =
            display_pages("[[include :SCP-WIKI.WIKIDOT.COM:component:license-box]]");
        assert!(
            !uppercase.contains_key(&PageRef::page_and_site(
                "scp-wiki",
                "component:license-box",
            ))
        );
    }

    #[test]
    fn dashed_host_form_include_sites_stay_distinct_from_the_canonical_site() {
        let pages = display_pages("[[include :scp-jp-wikidot-com:component:jstyles]]");
        assert!(pages.contains_key(&PageRef::page_and_site(
            "scp-jp-wikidot-com",
            "component:jstyles",
        )));
        assert!(
            !pages.contains_key(&PageRef::page_and_site("scp-jp", "component:jstyles",))
        );
    }

    #[test]
    fn site_only_include_targets_are_left_for_ftml_resolution() {
        for target in [":scp-jp.wikidot.com:", ":scp-jp-wikidot-com:"] {
            let source = format!("[[include {target}]]");
            let mut rewritten = source.clone();
            expand_malformed_include_targets(&mut rewritten, "en");
            assert_eq!(rewritten, source, "target must be delegated: {target}");
        }
        assert!(PageRef::parse_include(":scp-jp.wikidot.com:").is_err());
        let dashed = display_pages("[[include :scp-jp-wikidot-com:]]");
        assert_eq!(
            dashed
                .get(&PageRef::page_only("scp-jp-wikidot-com"))
                .and_then(|values| values.front())
                .map(String::as_str),
            Some("scp-jp-wikidot-com"),
        );
    }

    #[test]
    fn include_display_pages_preserve_raw_colons_separately_from_lookup_keys() {
        let pages =
            display_pages("[[include :scp-wiki:deleted:protected:component:magic]]");
        let canonical =
            PageRef::page_and_site("scp-wiki", "deleted:protected:component:magic");
        assert_eq!(
            pages
                .get(&canonical)
                .and_then(|values| values.front())
                .map(String::as_str),
            Some("deleted:protected:component:magic"),
        );
        assert_eq!(canonical.page(), "deleted-protected-component:magic");
    }

    #[test]
    fn include_display_pages_require_an_executable_ftml_directive_boundary() {
        for source in [
            "[[include component:license",
            ">[[include component:license]]",
            "[[\rinclude component:license]]",
            "[[[!-- parser-space --]include component:license]]",
            "[[code]]\n[[include component:license]]\n[[/code]]",
        ] {
            assert!(
                display_pages(source).is_empty(),
                "inert include source must not be collected: {source}",
            );
        }
        assert!(!display_pages("[[include component:license]]").is_empty());
        assert!(display_pages("[[ \t include component:license]]").is_empty());
    }

    #[test]
    fn include_display_pages_are_lowercase_and_follow_reverse_substitution_order() {
        let source = "A\n[[include B]]\nC\n[[include D]]\nE\n[[include F]]\nG";
        let mut display_pages = display_pages(source);
        let includes = ["B", "D", "F"]
            .into_iter()
            .map(|page| IncludeRef::page_only(PageRef::page_only(page)))
            .collect::<Vec<_>>();
        let fetched_pages = vec![None, None, None];

        let mut compat_text = CompatTextFragments::new(source);
        let replacements = collect_missing_include_replacements(
            &includes,
            &fetched_pages,
            &[],
            &mut display_pages,
            &mut compat_text,
            "en",
        );
        assert!(replacements[0].contains("Included page \"f\""));
        assert!(replacements[1].contains("Included page \"d\""));
        assert!(replacements[2].contains("Included page \"b\""));
    }

    #[test]
    fn spaced_empty_separator_uses_protected_literal_opener() {
        let source = "[[include PAGE | ]]";
        let mut display_pages = display_pages(source);
        let includes = vec![
            IncludeRef::page_only(PageRef::page_only("PAGE"))
                .with_spaced_empty_separator(true),
        ];
        let mut compat_text = CompatTextFragments::new(source);

        let replacements = collect_missing_include_replacements(
            &includes,
            &[None],
            &[],
            &mut display_pages,
            &mut compat_text,
            "en",
        );
        let replacement = replacements.front().expect("replacement exists");

        assert!(!replacement.contains("[[div class=\"error-block\"]]"));
        assert!(replacement.contains("Included page \"page\""));
        assert!(!replacement.contains("[[/div]]"));
        assert!(
            compat_text
                .restore(replacement)
                .starts_with("[[div class=&quot;error-block&quot;]]\nIncluded page")
        );
    }

    #[test]
    fn missing_include_message_uses_japanese_for_japanese_language() {
        // The exact shape served by the Japanese check wiki for a
        // missing same-site include (theme:plant).
        assert_eq!(
            missing_include_source("theme:plant", None, "ja"),
            "[[div class=\"error-block\"]]\nインクルードを行おうとしたページ、 theme:plantは存在しません([[a href=\"/theme:plant/edit/true\"]]ページを作成する[[/a]])\n[[/div]]",
        );
        // Foreign-site targets keep the absolute edit URL.
        assert_eq!(
            missing_include_message("component:sigma-plus", Some("scp-jp"), "ja"),
            "インクルードを行おうとしたページ、 component:sigma-plusは存在しません([https://scp-jp.wikidot.com/component:sigma-plus/edit/true ページを作成する])",
        );
        // Wikidot's ja-corrections site language reaches this code as
        // "ja" via locale_for_ftml, but accept the raw shapes too.
        assert!(
            missing_include_message("page", None, "ja-JP")
                .starts_with("インクルードを行おうとしたページ、")
        );
        assert!(
            missing_include_message("page", None, "ja-corrections")
                .starts_with("インクルードを行おうとしたページ、")
        );
    }

    #[test]
    fn missing_include_message_stays_english_for_other_languages() {
        for language in ["en", "en-US", "default", "", "zh"] {
            assert_eq!(
                missing_include_message("theme:plant", None, language),
                "Included page \"theme:plant\" does not exist ([[a href=\"/theme:plant/edit/true\"]]create it now[[/a]])",
                "language {language} must keep the English message",
            );
        }
    }

    #[test]
    fn missing_include_message_leaves_ordinary_names_byte_for_byte() {
        assert_eq!(
            escape_missing_include_component("component:sigma-plus"),
            "component:sigma-plus",
        );
        assert_eq!(
            escape_missing_include_component("theme:plant"),
            "theme:plant",
        );
        assert_eq!(
            missing_include_message("theme:plant", None, "en"),
            "Included page \"theme:plant\" does not exist ([[a href=\"/theme:plant/edit/true\"]]create it now[[/a]])",
        );
        assert_eq!(
            missing_include_source("theme:plant", None, "ja"),
            "[[div class=\"error-block\"]]\nインクルードを行おうとしたページ、 theme:plantは存在しません([[a href=\"/theme:plant/edit/true\"]]ページを作成する[[/a]])\n[[/div]]",
        );
        assert_eq!(
            missing_include_message("component:sigma-plus", Some("scp-jp"), "en"),
            "Included page \"component:sigma-plus\" does not exist ([https://scp-jp.wikidot.com/component:sigma-plus/edit/true create it now])",
        );
    }

    #[test]
    fn missing_include_message_escapes_quote_bearing_target() {
        assert_eq!(
            missing_include_message("x\"y", None, "en"),
            "Included page \"x&#34;y\" does not exist ([[a href=\"/x&#34;y/edit/true\"]]create it now[[/a]])",
        );
        assert_eq!(
            missing_include_message("x\"y", None, "ja"),
            "インクルードを行おうとしたページ、 x&#34;yは存在しません([[a href=\"/x&#34;y/edit/true\"]]ページを作成する[[/a]])",
        );
        assert_eq!(
            missing_include_message("page", Some("x\"y"), "en"),
            "Included page \"page\" does not exist ([https://x&#34;y.wikidot.com/page/edit/true create it now])",
        );
    }

    #[test]
    fn missing_include_message_escapes_angle_bracket_target() {
        let message = missing_include_message("x<svg/onload=alert(1)>", None, "en");
        assert_eq!(
            message,
            "Included page \"x&lt;svg/onload=alert(1)&gt;\" does not exist ([[a href=\"/x&lt;svg/onload=alert(1)&gt;/edit/true\"]]create it now[[/a]])",
        );
        assert!(!message.contains("<svg"));
        assert!(!message.contains('>'));
    }

    #[test]
    fn missing_include_message_escapes_control_character_target() {
        let message = missing_include_message("x\u{0000}y\u{001f}z", None, "en");
        assert_eq!(
            message,
            "Included page \"x&#0;y&#31;z\" does not exist ([[a href=\"/x&#0;y&#31;z/edit/true\"]]create it now[[/a]])",
        );
        assert!(message.chars().all(|character| !character.is_control()));
    }

    #[test]
    fn missing_include_message_cannot_form_a_directive_from_target_bytes() {
        let message = missing_include_message("[[module ListPages]]", None, "en");
        assert_eq!(
            message,
            "Included page \"&#91;&#91;module ListPages&#93;&#93;\" does not exist ([[a href=\"/&#91;&#91;module ListPages&#93;&#93;/edit/true\"]]create it now[[/a]])",
        );
        assert!(!message.contains("[[module"));
        assert!(!message.contains("[[/module"));
    }

    #[test]
    fn empty_site_include_with_quote_stays_literal() {
        let source = "[[include ::x\"y]]";
        let mut rewritten = source.to_owned();
        expand_malformed_include_targets(&mut rewritten, "en");
        assert_eq!(rewritten, source);
        assert!(PageRef::parse_include("::x\"y").is_err());
    }

    #[test]
    fn missing_include_replacements_use_render_language() {
        let source = "[[include theme:plant]]";
        let mut display_pages = display_pages(source);
        let includes = vec![IncludeRef::page_only(PageRef::page_only("theme:plant"))];
        let mut compat_text = CompatTextFragments::new(source);
        let replacements = collect_missing_include_replacements(
            &includes,
            &[None::<String>],
            &[],
            &mut display_pages,
            &mut compat_text,
            "ja",
        );
        let replacement = replacements.front().expect("replacement exists");
        assert!(
            replacement
                .contains("インクルードを行おうとしたページ、 theme:plantは存在しません"),
            "{replacement}",
        );
    }

    fn html5player_include(
        arguments: &[(&'static str, &'static str)],
    ) -> IncludeRef<'static> {
        IncludeRef::with_arguments(
            PageRef::page_and_site("snippets", "html5player"),
            ftml::tree::VariableMap::new(),
            arguments
                .iter()
                .map(|&(key, value)| (Cow::Borrowed(key), Cow::Borrowed(value)))
                .collect(),
        )
    }

    #[test]
    fn html5player_include_renders_the_snippet_audio_element() {
        let mut compat_text = CompatTextFragments::new("");
        let include = html5player_include(&[
            ("type", "audio"),
            (
                "url",
                "https://scp-wiki.wdfiles.com/local--files/scp-1730/SOS.mp3",
            ),
        ]);
        let marker = wikidot_html5player_include_replacement(&include, &mut compat_text)
            .expect("the audio snippet should expand");
        assert_eq!(
            compat_text.restore(&marker),
            r#"<audio preload="metadata" controls><source src="https://scp-wiki.wdfiles.com/local--files/scp-1730/SOS.mp3"></audio>"#,
        );
    }

    #[test]
    fn html5player_include_matches_the_snippet_target_case_insensitively() {
        let mut compat_text = CompatTextFragments::new("");
        let include = html5player_include(&[
            ("type", "AUDIO"),
            ("url", "https://example.com/audio.mp3"),
            ("autoplay", "true"),
        ]);
        let marker = wikidot_html5player_include_replacement(&include, &mut compat_text)
            .expect("case-insensitive snippet target and audio type should expand");
        assert_eq!(
            compat_text.restore(&marker),
            r#"<audio preload="metadata" controls autoplay><source src="https://example.com/audio.mp3"></audio>"#,
        );
    }

    #[test]
    fn html5player_include_rejects_unsafe_media_urls() {
        for url in [
            "javascript:alert(1)",
            "data:audio/mpeg;base64,AAAA",
            "file:///etc/passwd",
            "//evil.example/audio.mp3",
            "/local--code/theme/style.css",
            "/scp-1730/files",
            "https://",
            "http:///path.mp3",
            "https://example.com/a b.mp3",
            "https://example.com/a\u{0000}.mp3",
            "",
        ] {
            let mut compat_text = CompatTextFragments::new("");
            let include = html5player_include(&[("type", "audio"), ("url", url)]);
            assert!(
                wikidot_html5player_include_replacement(&include, &mut compat_text)
                    .is_none(),
                "unsafe url must not expand: {url:?}",
            );
            assert!(
                compat_text.is_empty(),
                "no fragment for unsafe url: {url:?}"
            );
        }
    }

    #[test]
    fn html5player_include_escapes_attribute_metacharacters() {
        let mut compat_text = CompatTextFragments::new("");
        let include = html5player_include(&[
            ("type", "audio"),
            ("url", r#"https://example.com/a?b=1&c="<>"#),
        ]);
        let marker = wikidot_html5player_include_replacement(&include, &mut compat_text)
            .expect("http url should expand");
        let html = compat_text.restore(&marker);
        assert!(
            html.contains(r#"src="https://example.com/a?b=1&amp;c=&quot;&lt;&gt;""#),
            "{html}",
        );
        assert!(!html.contains(r#"c="<>"#), "{html}");
    }

    #[test]
    fn html5player_include_expands_only_the_audio_player() {
        for arguments in [
            vec![("type", "video"), ("url", "https://example.com/a.mp4")],
            vec![("type", "audio")],
            vec![("url", "https://example.com/a.mp3")],
        ] {
            let mut compat_text = CompatTextFragments::new("");
            let include = html5player_include(&arguments);
            assert!(
                wikidot_html5player_include_replacement(&include, &mut compat_text)
                    .is_none(),
                "{arguments:?}",
            );
        }
    }

    #[test]
    fn include_scan_keeps_typed_selectors_and_skips_legacy_revisions() {
        let source = "[[include box@rev=10]]\n[[include box{2}]]\n";
        let modern = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            Layout::Wikijump,
        );
        let modern_includes = scan_include_refs(source, &modern);
        assert_eq!(
            modern_includes
                .iter()
                .map(IncludeRef::revision)
                .collect::<Vec<_>>(),
            [Some(10), None],
        );
        assert_eq!(modern_includes[1].section(), Some("2"));

        let legacy = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            Layout::Wikidot,
        );
        let legacy_scan = include_scan(source, &legacy);
        assert_eq!(legacy_scan.occurrences().len(), 1);
        assert_eq!(scan_include_refs(source, &legacy).len(), 1);
        assert!(!include_target_has_revision("include"));
    }

    #[test]
    fn cross_site_fullname_resolution_preserves_typed_include_selectors() {
        let page = PageRef::page_and_site("other", "part-group:cell");
        let mut include = IncludeRef::page_only(page.clone())
            .with_revision(Some(3))
            .with_section(Some(Cow::Borrowed("license")));
        let mut includes = vec![include.clone()];
        let mut display_pages =
            HashMap::from([(page, VecDeque::from(["part:group:cell".to_owned()]))]);

        resolve_cross_site_fullnames(&mut includes, &mut display_pages);
        include = includes.remove(0);

        assert_eq!(include.page_ref().page(), "part:group:cell");
        assert_eq!(include.revision(), Some(3));
        assert_eq!(include.section(), Some("license"));
    }

    #[test]
    fn cross_site_fullname_display_targets_drop_typed_suffixes() {
        let source = "[[include :other:part:group:cell{2}]]\n[[include :other:part:group:cell@rev=4]]";
        let mut includes = scan_include_refs(
            source,
            &ftml::settings::WikitextSettings::from_mode(
                ftml::settings::WikitextMode::Page,
                Layout::Wikijump,
            ),
        );
        let mut display_pages = display_pages(source);
        assert!(
            display_pages
                .values()
                .flatten()
                .all(|name| name == "part:group:cell"),
            "{display_pages:?}"
        );
        resolve_cross_site_fullnames(&mut includes, &mut display_pages);
        assert!(
            includes
                .iter()
                .all(|include| include.page_ref().page() == "part:group:cell")
        );
        assert_eq!(includes[0].section(), Some("2"));
        assert_eq!(includes[1].revision(), Some(4));
    }

    #[test]
    fn wikidot_discovery_ignores_openers_consumed_by_unclosed_revision_directive() {
        let source = "[[include box@rev=1 |a=\n[[include leaf]]\n[[include leaf]]";
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            Layout::Wikidot,
        );
        let includes = scan_include_refs(source, &settings);
        assert_eq!(includes.len(), 2);
        assert!(
            includes
                .iter()
                .all(|include| include.page_ref().page() == "leaf")
        );
    }

    #[test]
    fn directive_alignment_accepts_typed_include_suffixes() {
        for (source, target, section, revision) in [
            (
                "prose [[include box]]\n[[include box{2}]]",
                "box",
                Some("2"),
                None,
            ),
            (
                "prose [[include box]]\n[[include box@rev=10]]",
                "box",
                None,
                Some(10),
            ),
        ] {
            let includes = [IncludeRef::page_only(
                PageRef::parse_include(target).expect("test target parses"),
            )
            .with_revision(revision)
            .with_section(section.map(|value| Cow::Owned(value.to_owned())))];
            let ranges = align_include_directive_ranges(source, &includes)
                .expect("typed target should align to its parsed page reference");
            assert_eq!(&source[ranges[0].clone()], source.lines().last().unwrap());
        }

        let source = "[[include unrelated]]\nprose [[include box]]\n[[include box{2}]]";
        let includes = [IncludeRef::page_only(PageRef::page_only("box"))
            .with_section(Some(Cow::Borrowed("2")))];
        let ranges = align_include_directive_ranges(source, &includes)
            .expect("uncollected directives should be skipped while matching references");
        assert_eq!(&source[ranges[0].clone()], "[[include box{2}]]");
    }
}
