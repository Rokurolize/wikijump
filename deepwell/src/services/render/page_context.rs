/*
 * services/render/page_context.rs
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

use super::literal_regions::LiteralRegionIndex;
use crate::services::render::ascii_search::{
    contains_any_ignore_ascii_case, contains_ignore_ascii_case,
};
use ftml::data::{PageInfo, ScoreValue};
use regex::Regex;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

pub(crate) const MAX_PAGE_CONTEXT_DEPTH: usize = 16;

static MODULE_TAG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?is)(?P<open>\[\[\s*module\s+(?P<name>[a-z][a-z0-9_-]*)\b[^\]]*\]\])|(?P<close>\[\[\s*/module\s*\]\])",
    )
    .expect("module tag regex is valid")
});

static INCOMPLETE_LIST_PAGES_OPEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[\s*module\s+listpages\b")
        .expect("incomplete listpages regex is valid")
});

static CONTEXT_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?P<open>\[\[(?:pagecontext|context)(?P<args>[ \t]+[^\r\n\]]*)?\]\])|(?P<close>\[\[/(?:pagecontext|context)\]\])"#,
    )
    .expect("context token regex is valid")
});

static CONTEXT_PAGE_ARG_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\bpage\s*=\s*(?:"(?P<dq>[^"]+)"|'(?P<sq>[^']+)'|(?P<bare>[^\s\]]+))"#,
    )
    .expect("context page arg regex is valid")
});

static PAGE_VAR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)%%(?:(?P<chain>(?:parent|root|context\[[0-9]+\])::|\^+))?(?P<var>[a-z0-9_][a-z0-9_]*)(?:\{(?P<arg>[^}\r\n]*)\})?(?:\|(?P<format>[^\r\n]*?))?%%",
    )
    .expect("page variable regex is valid")
});

/// Snapshot of page metadata available for page variable expansion and
/// explicit `[[context page="..."]]` scopes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageContextSnapshot {
    pub fullname: String,
    pub name: String,
    pub category: String,
    pub title: String,
    pub alt_title: Option<String>,
    pub site: String,
    pub tags: Vec<String>,
    pub rating: String,
    pub language: String,
    pub parent_fullname: Option<String>,
    pub parent_title: Option<String>,
    pub created_by: Option<String>,
    pub created_at: Option<time::OffsetDateTime>,
    pub created_by_unix: Option<String>,
    pub created_by_id: Option<i64>,
    pub created_by_wikidot_profile: bool,
    pub updated_by: Option<String>,
    pub updated_at: Option<time::OffsetDateTime>,
    pub updated_by_unix: Option<String>,
    pub updated_by_id: Option<i64>,
    pub updated_by_wikidot_profile: bool,
    pub commented_by: Option<String>,
    pub commented_at: Option<time::OffsetDateTime>,
    pub commented_by_unix: Option<String>,
    pub commented_by_id: Option<i64>,
    pub commented_by_wikidot_profile: bool,
    pub comments: Option<i64>,
    pub children: Option<u64>,
    pub size: Option<usize>,
    pub rating_votes: Option<i64>,
    pub rating_percent: Option<String>,
    pub rating_type: Option<String>,
    pub revisions: Option<i64>,
    pub site_title: Option<String>,
    pub site_domain: Option<String>,
    pub summary: Option<String>,
    pub first_paragraph: Option<String>,
    pub missing_page_name: Option<String>,
}

impl PageContextSnapshot {
    pub fn from_page_info(info: &PageInfo<'_>) -> Self {
        let category = info
            .category
            .as_deref()
            .filter(|c| !c.is_empty())
            .unwrap_or("_default")
            .to_owned();
        let fullname = if category == "_default" || info.page.contains(':') {
            info.page.as_ref().to_owned()
        } else {
            format!("{category}:{}", info.page)
        };
        let name = fullname
            .split_once(':')
            .map_or_else(|| fullname.clone(), |(_, n)| n.to_owned());
        let rating = match info.score {
            ScoreValue::Integer(n) => n.to_string(),
            ScoreValue::Float(f) => format!("{f:.1}"),
        };
        Self {
            fullname,
            name,
            category,
            title: info.title.as_ref().to_owned(),
            alt_title: info.alt_title.as_deref().map(str::to_owned),
            site: info.site.as_ref().to_owned(),
            tags: info.tags.iter().map(|t| t.as_ref().to_owned()).collect(),
            rating,
            language: info.language.as_ref().to_owned(),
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
        }
    }

    /// Resolves a ListPages-compatible variable name against this page snapshot.
    /// Returns `None` for unknown variable names so non-page `%%...%%` tokens
    /// are preserved untouched.
    pub fn resolve_variable(&self, var_name: &str) -> Option<String> {
        self.resolve_variable_with(var_name, None, None)
    }

    pub fn resolve_variable_with(
        &self,
        var_name: &str,
        argument: Option<&str>,
        format: Option<&str>,
    ) -> Option<String> {
        match var_name.to_ascii_lowercase().as_str() {
            "fullname" => Some(self.fullname.clone()),
            "name" => Some(self.name.clone()),
            "category" => Some(self.category.clone()),
            "title" => Some(self.title.clone()),
            "title_linked" => Some(format!("[/{} {}]", self.fullname, self.title)),
            "alt_title" => Some(self.alt_title.clone().unwrap_or_default()),
            "site" => Some(self.site.clone()),
            "link" => {
                let domain = self
                    .site_domain
                    .clone()
                    .filter(|domain| !domain.is_empty())
                    .or_else(|| {
                        (!self.site.is_empty())
                            .then(|| format!("{}.wikidot.com", self.site))
                    });
                let url = domain.map_or_else(
                    || format!("/{}", self.fullname),
                    |domain| format!("https://{domain}/{}", self.fullname),
                );
                Some(format!("[{url} {url}]"))
            }
            "tags" => Some(sorted_tags(&self.tags, false).join(" ")),
            "_tags" => Some(sorted_tags(&self.tags, true).join(" ")),
            "tags_linked" | "tagslinked" => {
                Some(render_tag_links(&sorted_tags(&self.tags, false), format))
            }
            "_tags_linked" => {
                Some(render_tag_links(&sorted_tags(&self.tags, true), format))
            }
            "rating" => Some(self.rating.clone()),
            "rating_votes" | "ratingvotes" => {
                Some(self.rating_votes.unwrap_or(0).to_string())
            }
            "rating_percent" => {
                if self.rating_type.as_deref() == Some("stars") {
                    Some(self.rating_percent.clone().unwrap_or_default())
                } else {
                    None
                }
            }
            "language" => Some(self.language.clone()),
            "parent_fullname" => Some(self.parent_fullname.clone().unwrap_or_default()),
            "parent_title" => Some(self.parent_title.clone().unwrap_or_default()),
            "parent_name" => Some(
                self.parent_fullname
                    .as_deref()
                    .map(|fullname| {
                        fullname
                            .split_once(':')
                            .map_or(fullname, |(_, name)| name)
                            .to_owned()
                    })
                    .unwrap_or_default(),
            ),
            "parent_category" => Some(
                self.parent_fullname
                    .as_deref()
                    .and_then(|fullname| fullname.split_once(':'))
                    .map(|(category, _)| category.to_owned())
                    .unwrap_or_default(),
            ),
            "parent_title_linked" => Some(
                match (
                    self.parent_fullname.as_deref(),
                    self.parent_title.as_deref(),
                ) {
                    (Some(fullname), Some(title)) => {
                        format!("[/{fullname} {title}]")
                    }
                    (Some(fullname), None) => format!("[/{fullname} {fullname}]"),
                    (None, _) => String::new(),
                },
            ),
            "created_at" => Some(format_template_date(self.created_at, format)),
            "updated_at" => Some(format_template_date(self.updated_at, format)),
            "commented_at" => Some(format_template_date(self.commented_at, format)),
            "created_by" | "createdby" => {
                Some(self.created_by.clone().unwrap_or_default())
            }
            "created_by_unix" => Some(self.created_by_unix.clone().unwrap_or_default()),
            "created_by_id" => Some(
                self.created_by_id
                    .map(|id| id.to_string())
                    .unwrap_or_default(),
            ),
            "created_by_linked" | "createdbylinked" | "author" => {
                Some(format_linked_user(
                    self.created_by.as_deref(),
                    self.created_by_unix.as_deref(),
                    self.created_by_id,
                    self.created_by_wikidot_profile,
                ))
            }
            "updated_by" | "updatedby" => {
                Some(self.updated_by.clone().unwrap_or_default())
            }
            "updated_by_unix" => Some(self.updated_by_unix.clone().unwrap_or_default()),
            "updated_by_id" => Some(
                self.updated_by_id
                    .map(|id| id.to_string())
                    .unwrap_or_default(),
            ),
            "updated_by_linked" | "updatedbylinked" | "author_edited" | "user_edited" => {
                Some(format_linked_user(
                    self.updated_by.as_deref(),
                    self.updated_by_unix.as_deref(),
                    self.updated_by_id,
                    self.updated_by_wikidot_profile,
                ))
            }
            "commented_by" | "commentedby" => {
                Some(self.commented_by.clone().unwrap_or_default())
            }
            "commented_by_unix" => {
                Some(self.commented_by_unix.clone().unwrap_or_default())
            }
            "commented_by_id" => Some(
                self.commented_by_id
                    .map(|id| id.to_string())
                    .unwrap_or_default(),
            ),
            "commented_by_linked" | "commentedbylinked" => Some(format_linked_user(
                self.commented_by.as_deref(),
                self.commented_by_unix.as_deref(),
                self.commented_by_id,
                self.commented_by_wikidot_profile,
            )),
            "children" => Some(self.children.unwrap_or(0).to_string()),
            "comments" => Some(self.comments.unwrap_or(0).to_string()),
            "size" => Some(self.size.unwrap_or(0).to_string()),
            "revisions" => Some(self.revisions.unwrap_or(0).to_string()),
            "site_title" => {
                Some(self.site_title.clone().unwrap_or_else(|| self.site.clone()))
            }
            "site_name" => Some(self.site.clone()),
            "site_domain" => Some(
                self.site_domain
                    .clone()
                    .filter(|domain| !domain.is_empty())
                    .unwrap_or_else(|| format!("{}.wikidot.com", self.site)),
            ),
            "summary" | "short" => self.summary.clone(),
            "first_paragraph" => self.first_paragraph.clone(),
            "404_page_name" => self.missing_page_name.clone(),
            "form_data" => resolve_form_variable(argument, self.form_field(argument, 0)),
            "form_raw" => resolve_form_variable(argument, self.form_field(argument, 1)),
            "form_label" => resolve_form_variable(argument, self.form_field(argument, 2)),
            "form_hint" => resolve_form_variable(argument, self.form_field(argument, 3)),
            _ => None,
        }
    }

    fn form_field(&self, _argument: Option<&str>, _kind: usize) -> Option<String> {
        None
    }
}

fn resolve_form_variable(
    _argument: Option<&str>,
    value: Option<String>,
) -> Option<String> {
    value
}

fn sorted_tags(tags: &[String], hidden: bool) -> Vec<String> {
    let mut tags = tags
        .iter()
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty() && (tag.starts_with('_') == hidden))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    tags.sort();
    tags
}

fn render_tag_links(tags: &[String], prefix: Option<&str>) -> String {
    let prefix = prefix
        .map(str::trim)
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or("/system:page-tags/tag/");
    let prefix = if prefix.starts_with("http://")
        || prefix.starts_with("https://")
        || prefix.starts_with('/')
    {
        prefix.to_owned()
    } else {
        format!("/{prefix}")
    };
    tags.iter()
        .map(|tag| format!("[{prefix}{tag} {tag}]"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_template_date(
    date: Option<time::OffsetDateTime>,
    format: Option<&str>,
) -> String {
    let Some(date) = date else {
        return String::new();
    };
    let format = format.unwrap_or("%e %b %Y, %H:%M|agohover");
    let escaped = format.replace('"', "&quot;");
    format!("[[date {} format=\"{}\"]]", date.unix_timestamp(), escaped,)
}

fn format_linked_user(
    name: Option<&str>,
    slug: Option<&str>,
    _user_id: Option<i64>,
    wikidot_profile: bool,
) -> String {
    let Some(name) = name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .or_else(|| slug.map(str::trim).filter(|slug| !slug.is_empty()))
    else {
        return String::new();
    };
    let slug = slug
        .map(str::trim)
        .filter(|slug| !slug.is_empty())
        .unwrap_or(name);
    let profile_url = if wikidot_profile {
        format!("https://www.wikidot.com/user:info/{slug}")
    } else {
        format!("/user:info/{slug}")
    };
    format!("[[span class=\"printuser avatarhover\"]][{profile_url} {name}][[/span]]")
}

pub(crate) fn substitute_missing_page_name(wikitext: &str, page_slug: &str) -> String {
    if !contains_ignore_ascii_case(wikitext, "%%404_page_name%%") {
        return wikitext.to_owned();
    }
    let page_name = page_slug
        .split(|character: char| {
            matches!(character, '-' | '_') || character.is_whitespace()
        })
        .filter_map(|word| {
            let mut characters = word.chars();
            let first = characters.next()?;
            Some(format!("{}{}", first.to_uppercase(), characters.as_str()))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let module_ranges = protected_module_ranges(wikitext, &literal_regions);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    for captures in PAGE_VAR_REGEX.captures_iter(wikitext) {
        let full = captures.get_match();
        if literal_regions.contains(full.start())
            || module_ranges
                .iter()
                .any(|range| full.start() >= range.start && full.start() < range.end)
        {
            continue;
        }
        let chain = captures.name("chain").map(|matched| matched.as_str());
        let var_name = captures.name("var").map_or("", |matched| matched.as_str());
        if chain.is_some() || !var_name.eq_ignore_ascii_case("404_page_name") {
            continue;
        }
        output.push_str(&wikitext[cursor..full.start()]);
        output.push_str(&page_name);
        cursor = full.end();
    }
    output.push_str(&wikitext[cursor..]);
    output
}

/// Collects all explicit target page slugs referenced in `[[context page="..."]]`
/// or `[[pagecontext page="..."]]` blocks outside literal regions.
pub(crate) fn collect_explicit_context_pages(wikitext: &str) -> BTreeSet<String> {
    let mut pages = BTreeSet::new();
    if !contains_any_ignore_ascii_case(wikitext, &["[[context", "[[pagecontext"]) {
        return pages;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let module_ranges = protected_module_ranges(wikitext, &literal_regions);
    for captures in CONTEXT_TOKEN_REGEX.captures_iter(wikitext) {
        let Some(open) = captures.name("open") else {
            continue;
        };
        if literal_regions.contains(open.start())
            || module_ranges
                .iter()
                .any(|r| open.start() >= r.start && open.start() < r.end)
        {
            continue;
        }
        if let Some(target) =
            parse_context_page_arg(captures.name("args").map_or("", |m| m.as_str()))
        {
            pages.insert(target);
        }
    }
    pages
}

pub(crate) fn wikitext_has_page_contexts_or_variables(wikitext: &str) -> bool {
    wikitext.contains("%%")
        || contains_any_ignore_ascii_case(wikitext, &["[[context", "[[pagecontext"])
}

/// Expands explicit `[[context page="..."]]...[[/context]]` blocks. Page
/// variables (`%%fullname%%`, `%%title%%`, `%%parent::title%%`, `%%root::fullname%%`,
/// `%%context[N]::title%%`, `%%^title%%`) are expanded only inside those
/// context blocks. In ordinary body text the reference leaves variables
/// literal: they are documentation examples there, or format text a module
/// such as ListPages consumes per listed page, so this pass must not
/// substitute the current page's values into them.
pub(crate) fn resolve_page_variables_and_contexts(
    wikitext: &mut String,
    root: &PageContextSnapshot,
    lookup: &dyn Fn(&str) -> Option<PageContextSnapshot>,
) {
    if !wikitext_has_page_contexts_or_variables(wikitext) {
        return;
    }
    let mut stack = vec![root.clone()];
    let resolved = resolve_scope(wikitext, &mut stack, lookup, false);
    *wikitext = resolved;
}

fn resolve_scope(
    source: &str,
    stack: &mut Vec<PageContextSnapshot>,
    lookup: &dyn Fn(&str) -> Option<PageContextSnapshot>,
    in_context: bool,
) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let module_ranges = protected_module_ranges(source, &literal_regions);

    let is_protected = |pos: usize| -> bool {
        literal_regions.contains(pos)
            || module_ranges.iter().any(|r| pos >= r.start && pos < r.end)
    };

    // First, find top-level `[[context ...]]...[[/context]]` blocks in this scope.
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut depth = 0usize;
    let mut current_open: Option<(usize, usize, Option<String>)> = None;

    for captures in CONTEXT_TOKEN_REGEX.captures_iter(source) {
        if let Some(open) = captures.name("open") {
            if is_protected(open.start()) {
                continue;
            }
            if depth == 0 {
                let target = parse_context_page_arg(
                    captures.name("args").map_or("", |m| m.as_str()),
                );
                current_open = Some((open.start(), open.end(), target));
            }
            depth += 1;
        } else {
            let close = captures.get_match();
            if is_protected(close.start()) || depth == 0 {
                continue;
            }
            depth -= 1;
            if depth == 0
                && let Some((open_start, open_end, target)) = current_open.take()
            {
                // Expand plain variables in the text before this context
                // block, but only when this scope is itself a context block.
                if in_context {
                    output.push_str(&expand_vars_in_segment(
                        &source[cursor..open_start],
                        stack,
                    ));
                } else {
                    output.push_str(&source[cursor..open_start]);
                }
                let inner = &source[open_end..close.start()];
                let expanded_inner =
                    expand_context_block(target.as_deref(), inner, stack, lookup);
                output.push_str(&expanded_inner);
                cursor = close.end();
            }
        }
    }

    // Expand variables in the trailing segment of a context block.
    if in_context {
        output.push_str(&expand_vars_in_segment(&source[cursor..], stack));
    } else {
        output.push_str(&source[cursor..]);
    }
    output
}

fn expand_context_block(
    target: Option<&str>,
    inner: &str,
    stack: &mut Vec<PageContextSnapshot>,
    lookup: &dyn Fn(&str) -> Option<PageContextSnapshot>,
) -> String {
    if stack.len() >= MAX_PAGE_CONTEXT_DEPTH {
        return "[[span class=\"error-inline\"]]Page context depth limit exceeded[[/span]]"
            .to_owned();
    }
    let Some(target_slug) = target.map(str::trim).filter(|s| !s.is_empty()) else {
        return resolve_scope(inner, stack, lookup, true);
    };

    // Recursion safeguard: disallow entering a page already active on the context stack.
    if stack
        .iter()
        .any(|frame| frame.fullname.eq_ignore_ascii_case(target_slug))
    {
        return format!(
            "[[span class=\"error-inline\"]]Recursive page context detected: {target_slug}[[/span]]"
        );
    }

    let Some(snapshot) = lookup(target_slug) else {
        return format!(
            "[[span class=\"error-inline\"]]Unknown page context: {target_slug}[[/span]]"
        );
    };

    stack.push(snapshot);
    let rendered = resolve_scope(inner, stack, lookup, true);
    stack.pop();
    rendered
}

fn expand_vars_in_segment(segment: &str, stack: &[PageContextSnapshot]) -> String {
    if !segment.contains("%%") {
        return segment.to_owned();
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(segment);
    let module_ranges = protected_module_ranges(segment, &literal_regions);

    let mut output = String::with_capacity(segment.len());
    let mut cursor = 0usize;

    for captures in PAGE_VAR_REGEX.captures_iter(segment) {
        let full = captures.get_match();
        if literal_regions.contains(full.start())
            || module_ranges
                .iter()
                .any(|r| full.start() >= r.start && full.start() < r.end)
        {
            continue;
        }
        let chain = captures.name("chain").map(|m| m.as_str());
        let var = captures.name("var").map_or("", |m| m.as_str());
        let argument = captures.name("arg").map(|m| m.as_str());
        let format = captures.name("format").map(|m| m.as_str());
        let Some(target_frame) = select_context_frame(stack, chain) else {
            continue;
        };
        let Some(value) = target_frame.resolve_variable_with(var, argument, format)
        else {
            continue;
        };
        output.push_str(&segment[cursor..full.start()]);
        output.push_str(&value);
        cursor = full.end();
    }
    output.push_str(&segment[cursor..]);
    output
}

fn is_at_line_start(source: &str, pos: usize) -> bool {
    let line_start = source[..pos].rfind('\n').map_or(0, |idx| idx + 1);
    source[line_start..pos]
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
}

pub(crate) fn protected_module_ranges(
    source: &str,
    literal_regions: &LiteralRegionIndex,
) -> Vec<Range<usize>> {
    collect_protected_module_ranges(source, literal_regions, false)
}

pub(crate) fn protected_module_body_ranges(
    source: &str,
    literal_regions: &LiteralRegionIndex,
) -> Vec<Range<usize>> {
    collect_protected_module_ranges(source, literal_regions, true)
}

fn collect_protected_module_ranges(
    source: &str,
    literal_regions: &LiteralRegionIndex,
    body_only: bool,
) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut stack: Vec<(usize, usize, bool)> = Vec::new();
    let mut matched_open_starts = Vec::new();

    for captures in MODULE_TAG_REGEX.captures_iter(source) {
        if let Some(open) = captures.name("open") {
            if literal_regions.contains(open.start()) {
                continue;
            }
            let is_list_pages = captures
                .name("name")
                .is_some_and(|name| name.as_str().eq_ignore_ascii_case("listpages"));
            matched_open_starts.push(open.start());
            stack.push((open.start(), open.end(), is_list_pages));
        } else {
            let close = captures.get_match();
            if literal_regions.contains(close.start()) {
                continue;
            }
            let closes_top = stack.last().is_some_and(|&(_, open_end, is_list_pages)| {
                if is_at_line_start(source, close.start()) {
                    true
                } else if !source[open_end..close.start()].contains('\n') {
                    !(is_list_pages
                        && has_later_line_start_module_close(
                            source,
                            close.end(),
                            literal_regions,
                        ))
                } else {
                    false
                }
            });
            if closes_top && let Some((start, open_end, _)) = stack.pop() {
                if body_only {
                    ranges.push(open_end..close.start());
                } else {
                    ranges.push(start..close.end());
                }
            }
        }
    }

    if let Some(unclosed_list_pages_start) = stack
        .into_iter()
        .filter_map(|(start, open_end, is_list_pages)| {
            is_list_pages.then_some(if body_only { open_end } else { start })
        })
        .min()
    {
        ranges.push(unclosed_list_pages_start..source.len());
    }

    if let Some(incomplete_start) = INCOMPLETE_LIST_PAGES_OPEN_REGEX
        .find_iter(source)
        .filter(|m| {
            !literal_regions.contains(m.start())
                && !matched_open_starts.contains(&m.start())
        })
        .map(|m| m.start())
        .min()
    {
        ranges.push(incomplete_start..source.len());
    }

    ranges
}

fn has_later_line_start_module_close(
    source: &str,
    after: usize,
    literal_regions: &LiteralRegionIndex,
) -> bool {
    MODULE_TAG_REGEX
        .captures_iter(&source[after..])
        .filter_map(|captures| captures.name("close"))
        .any(|close| {
            let pos = after + close.start();
            !literal_regions.contains(pos) && is_at_line_start(source, pos)
        })
}

fn select_context_frame<'a>(
    stack: &'a [PageContextSnapshot],
    chain: Option<&str>,
) -> Option<&'a PageContextSnapshot> {
    if stack.is_empty() {
        return None;
    }
    let Some(chain) = chain else {
        return stack.last();
    };
    if chain.starts_with('^') {
        let up = chain.len();
        let idx = stack.len().checked_sub(1 + up)?;
        return stack.get(idx);
    }
    let lower = chain.to_ascii_lowercase();
    if lower == "root::" {
        return stack.first();
    }
    if lower == "parent::" {
        let idx = stack.len().checked_sub(2)?;
        return stack.get(idx);
    }
    if let Some(rest) = lower.strip_prefix("context[")
        && let Some(num_str) = rest.strip_suffix("]::")
        && let Ok(index) = num_str.parse::<usize>()
    {
        return stack.get(index);
    }
    None
}

fn parse_context_page_arg(args: &str) -> Option<String> {
    if let Some(cap) = CONTEXT_PAGE_ARG_REGEX.captures(args) {
        return cap
            .name("dq")
            .or_else(|| cap.name("sq"))
            .or_else(|| cap.name("bare"))
            .map(|m| m.as_str().trim().to_owned())
            .filter(|s| !s.is_empty());
    }
    let trimmed = args.trim();
    if !trimmed.is_empty()
        && !trimmed.contains('=')
        && !trimmed.contains(char::is_whitespace)
    {
        return Some(trimmed.to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_page(fullname: &str, title: &str, rating: &str) -> PageContextSnapshot {
        let (category, name) = fullname
            .split_once(':')
            .map_or(("_default", fullname), |(c, n)| (c, n));
        PageContextSnapshot {
            fullname: fullname.to_owned(),
            name: name.to_owned(),
            category: category.to_owned(),
            title: title.to_owned(),
            alt_title: None,
            site: "scp-wiki".to_owned(),
            tags: vec!["safe".to_owned(), "scp".to_owned()],
            rating: rating.to_owned(),
            language: "en".to_owned(),
            parent_fullname: Some("hub".to_owned()),
            parent_title: Some("Main Hub".to_owned()),
            created_by: Some("dr-bright".to_owned()),
            created_at: None,
            created_by_unix: Some("dr-bright".to_owned()),
            created_by_id: Some(7),
            created_by_wikidot_profile: false,
            updated_by: Some("dr-bright".to_owned()),
            updated_at: None,
            updated_by_unix: Some("dr-bright".to_owned()),
            updated_by_id: Some(7),
            updated_by_wikidot_profile: false,
            commented_by: None,
            commented_at: None,
            commented_by_unix: None,
            commented_by_id: None,
            commented_by_wikidot_profile: false,
            comments: Some(12),
            children: Some(0),
            size: Some(100),
            rating_votes: Some(0),
            rating_percent: None,
            rating_type: None,
            revisions: Some(4),
            site_title: Some("SCP Wiki".to_owned()),
            site_domain: Some("scp-wiki.wikidot.com".to_owned()),
            summary: Some("Summary".to_owned()),
            first_paragraph: Some("First paragraph".to_owned()),
            missing_page_name: None,
        }
    }

    #[test]
    fn leaves_page_variables_literal_outside_context_blocks() {
        let root = sample_page("scp:scp-173", "The Sculpture", "420");
        let mut text = concat!(
            "Page: %%fullname%% (%%category%% / %%name%%) - %%title%% [%%rating%%]\n",
            "[[module ListPages]]\n",
            "Listed: %%fullname%% - %%title%%\n",
            "[[/module]]\n",
            "Code:\n[[code]]\n%%fullname%%\n[[/code]]\n",
        )
        .to_owned();
        let original = text.clone();

        resolve_page_variables_and_contexts(&mut text, &root, &|_| None);

        assert_eq!(text, original);
    }

    #[test]
    fn leaves_list_pages_format_examples_literal_like_the_reference() {
        // From jp/listpages-magic-and-you: the guide documents ListPages
        // format markers in prose, list items, and styled monospace, and the
        // reference renders every one of them literal; only the module
        // itself substitutes them, per listed page.
        let root = sample_page("listpages-magic-and-you", "ListPages Magic", "42");
        let mut text = concat!(
            "The handiest marker is **%%title%%** -- the title.\n",
            "* **%%created_by%%** -- the author\n",
            "* **%%rating%%** -- the rating\n",
            "Write {{%%title_linked%%}}, or ##red|{{%%created_at%%}}## for the date.\n",
            "[[module ListPages category=\"fragment\"]]\n",
            "# %%created_at%% %%title_linked%% by %%created_by%% (%%rating%%)\n",
            "[[/module]]\n",
        )
        .to_owned();
        let original = text.clone();

        resolve_page_variables_and_contexts(&mut text, &root, &|_| None);

        assert_eq!(text, original);
    }

    #[test]
    fn supports_nested_page_contexts_and_context_chain_references() {
        let root = sample_page("hub", "Main Hub", "100");
        let child = sample_page("scp:scp-096", "The Shy Guy", "250");
        let grandchild = sample_page("fragment:096-log", "Incident Log", "15");

        let mut text = concat!(
            "Root: %%title%%\n",
            "[[context page=\"scp:scp-096\"]]",
            "Child: %%title%% | Parent: %%parent::title%% | Root: %%root::fullname%% | Up: %%^title%%\n",
            "[[context page=\"fragment:096-log\"]]",
            "Grandchild: %%title%% | Parent: %%parent::title%% | Root: %%root::title%% | Ctx1: %%context[1]::name%% | Up2: %%^^title%%",
            "[[/context]]",
            "[[/context]]\n",
            "Back to root: %%fullname%%",
        )
        .to_owned();

        resolve_page_variables_and_contexts(&mut text, &root, &|slug| {
            [&child, &grandchild]
                .into_iter()
                .find(|page| page.fullname == slug)
                .cloned()
        });

        assert!(text.contains("Root: %%title%%"));
        assert!(text.contains(
            "Child: The Shy Guy | Parent: Main Hub | Root: hub | Up: Main Hub"
        ));
        assert!(text.contains(
            "Grandchild: Incident Log | Parent: The Shy Guy | Root: Main Hub | Ctx1: scp-096 | Up2: Main Hub"
        ));
        assert!(text.contains("Back to root: %%fullname%%"));
    }

    #[test]
    fn expands_variables_inside_a_bare_context_block() {
        let root = sample_page("hub", "Main Hub", "100");
        let mut text = concat!(
            "Outside: %%title%%\n",
            "[[context]]Inside: %%title%%[[/context]]",
        )
        .to_owned();

        resolve_page_variables_and_contexts(&mut text, &root, &|_| None);

        assert!(text.contains("Outside: %%title%%"));
        assert!(text.contains("Inside: Main Hub"));
    }

    #[test]
    fn prevents_recursive_page_context_cycles() {
        let root = sample_page("page-a", "Page A", "1");
        let page_b = sample_page("page-b", "Page B", "2");
        let mut text = concat!(
            "[[context page=\"page-b\"]]",
            "[[context page=\"page-a\"]]loop[[/context]]",
            "[[/context]]"
        )
        .to_owned();

        resolve_page_variables_and_contexts(&mut text, &root, &|slug| {
            (slug == "page-b").then(|| page_b.clone())
        });

        assert!(text.contains("Recursive page context detected: page-a"));
    }

    #[test]
    fn protects_all_module_bodies_and_unclosed_listpages() {
        let root = sample_page("scp:scp-173", "The Sculpture", "420");
        let mut text = concat!(
            "[[module TOC]]\n",
            "Outside: %%title%%\n",
            "[[module NextPage]]%%fullname%%|%%title%%[[/module]]\n",
            "[[module PreviousPage]]%%fullname%%[[/module]]\n",
            "[[module ListRevisions]]%%name%%[[/module]]\n",
            "[[module ListUsers users=\".\"]]%%title%% %%name%%[[/module]]\n",
            "[[module FrontForum category=\"1\"]]%%title%% %%link%%[[/module]]\n",
            "[[module Rate]]Average %%rating%%[[/module]]\n",
            "[[module Backlinks]]%%fullname%%[[/module]]\n",
            "[[module ListPages category=\"fragment\"]]\n",
            "Unclosed: %%title%%\n",
        )
        .to_owned();

        resolve_page_variables_and_contexts(&mut text, &root, &|_| None);

        assert!(text.contains("Outside: %%title%%"));
        assert!(text.contains("[[module NextPage]]%%fullname%%|%%title%%[[/module]]"));
        assert!(text.contains("[[module PreviousPage]]%%fullname%%[[/module]]"));
        assert!(text.contains("[[module ListRevisions]]%%name%%[[/module]]"));
        assert!(
            text.contains(
                "[[module ListUsers users=\".\"]]%%title%% %%name%%[[/module]]"
            )
        );
        assert!(text.contains(
            "[[module FrontForum category=\"1\"]]%%title%% %%link%%[[/module]]"
        ));
        assert!(text.contains("[[module Rate]]Average %%rating%%[[/module]]"));
        assert!(text.contains("[[module Backlinks]]%%fullname%%[[/module]]"));
        assert!(text.contains("Unclosed: %%title%%"));
    }

    #[test]
    fn resolves_documented_lifecycle_parent_reporting_and_tag_variables() {
        let mut page = sample_page("scp:scp-173", "The Sculpture", "420");
        page.created_at =
            Some(time::OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap());
        page.updated_at =
            Some(time::OffsetDateTime::from_unix_timestamp(1_700_000_100).unwrap());
        page.commented_at =
            Some(time::OffsetDateTime::from_unix_timestamp(1_700_000_200).unwrap());
        page.created_by_unix = Some("dr-bright".to_owned());
        page.created_by_id = Some(42);
        page.updated_by = Some("dr-bright".to_owned());
        page.updated_by_unix = Some("dr-bright".to_owned());
        page.updated_by_id = Some(42);
        page.commented_by = Some("dr-bright".to_owned());
        page.commented_by_unix = Some("dr-bright".to_owned());
        page.commented_by_id = Some(42);
        page.children = Some(3);
        page.size = Some(77);
        page.rating_votes = Some(5);
        page.rating_percent = Some("80".to_owned());
        page.rating_type = Some("stars".to_owned());
        page.site_title = Some("SCP Wiki".to_owned());
        page.site_domain = Some("scp-wiki.wikidot.com".to_owned());
        page.tags = vec!["_hidden".to_owned(), "zeta".to_owned(), "alpha".to_owned()];

        assert_eq!(
            page.resolve_variable_with("created_at", None, None)
                .as_deref(),
            Some("[[date 1700000000 format=\"%e %b %Y, %H:%M|agohover\"]]"),
        );
        assert_eq!(
            page.resolve_variable_with("created_at", None, Some("%Y-%m-%d"))
                .as_deref(),
            Some("[[date 1700000000 format=\"%Y-%m-%d\"]]"),
        );
        assert_eq!(
            page.resolve_variable_with("created_by", None, None)
                .as_deref(),
            Some("dr-bright"),
        );
        assert_eq!(
            page.resolve_variable_with("created_by_unix", None, None)
                .as_deref(),
            Some("dr-bright"),
        );
        assert!(
            page.resolve_variable_with("created_by_linked", None, None)
                .unwrap()
                .contains("printuser avatarhover")
        );
        assert_eq!(
            page.resolve_variable_with("updated_at", None, None)
                .as_deref(),
            Some("[[date 1700000100 format=\"%e %b %Y, %H:%M|agohover\"]]"),
        );
        assert_eq!(
            page.resolve_variable_with("commented_by", None, None)
                .as_deref(),
            Some("dr-bright"),
        );
        assert_eq!(
            page.resolve_variable_with("commented_at", None, None)
                .as_deref(),
            Some("[[date 1700000200 format=\"%e %b %Y, %H:%M|agohover\"]]"),
        );
        assert_eq!(
            page.resolve_variable_with("parent_name", None, None)
                .as_deref(),
            Some("hub"),
        );
        assert_eq!(
            page.resolve_variable_with("parent_category", None, None)
                .as_deref(),
            Some(""),
        );
        assert_eq!(
            page.resolve_variable_with("parent_fullname", None, None)
                .as_deref(),
            Some("hub"),
        );
        assert_eq!(
            page.resolve_variable_with("parent_title", None, None)
                .as_deref(),
            Some("Main Hub"),
        );
        assert_eq!(
            page.resolve_variable_with("parent_title_linked", None, None)
                .as_deref(),
            Some("[/hub Main Hub]"),
        );
        assert_eq!(
            page.resolve_variable_with("tags", None, None).as_deref(),
            Some("alpha zeta"),
        );
        assert_eq!(
            page.resolve_variable_with("_tags", None, None).as_deref(),
            Some("_hidden"),
        );
        let linked = page
            .resolve_variable_with("tags_linked", None, None)
            .unwrap();
        assert!(linked.contains("[/system:page-tags/tag/alpha alpha]"));
        assert!(linked.contains("[/system:page-tags/tag/zeta zeta]"));
        let custom_linked = page
            .resolve_variable_with("tags_linked", None, Some("/custom/"))
            .unwrap();
        assert!(custom_linked.contains("[/custom/alpha alpha]"));
        assert_eq!(
            page.resolve_variable_with("children", None, None)
                .as_deref(),
            Some("3"),
        );
        assert_eq!(
            page.resolve_variable_with("size", None, None).as_deref(),
            Some("77"),
        );
        assert_eq!(
            page.resolve_variable_with("rating_votes", None, None)
                .as_deref(),
            Some("5"),
        );
        assert_eq!(
            page.resolve_variable_with("rating_percent", None, None)
                .as_deref(),
            Some("80"),
        );
        assert_eq!(
            page.resolve_variable_with("revisions", None, None)
                .as_deref(),
            Some("4"),
        );
        assert_eq!(
            page.resolve_variable_with("comments", None, None)
                .as_deref(),
            Some("12"),
        );
        assert_eq!(
            page.resolve_variable_with("site_title", None, None)
                .as_deref(),
            Some("SCP Wiki"),
        );
        assert_eq!(
            page.resolve_variable_with("site_name", None, None)
                .as_deref(),
            Some("scp-wiki"),
        );
        assert_eq!(
            page.resolve_variable_with("site_domain", None, None)
                .as_deref(),
            Some("scp-wiki.wikidot.com"),
        );
        assert_eq!(
            page.resolve_variable_with("link", None, None).as_deref(),
            Some(
                "[https://scp-wiki.wikidot.com/scp:scp-173 https://scp-wiki.wikidot.com/scp:scp-173]"
            ),
        );
    }

    #[test]
    fn substitutes_404_page_name_with_live_title_case_rules() {
        let source = "OOPS [%%404_page_name%%]\n[[code]]\n%%404_page_name%%\n[[/code]]";
        assert_eq!(
            substitute_missing_page_name(source, "a-great-new-page"),
            "OOPS [A Great New Page]\n[[code]]\n%%404_page_name%%\n[[/code]]",
        );
        assert_eq!(
            substitute_missing_page_name("X=%%404_page_name%%", "under_score-name"),
            "X=Under Score Name",
        );
    }

    #[test]
    fn page_info_names_the_page_with_and_without_a_category() {
        let snapshot = |page: &'static str, category: Option<&'static str>, score| {
            PageContextSnapshot::from_page_info(&PageInfo {
                page: page.into(),
                category: category.map(Into::into),
                site: "sample-site".into(),
                title: "Sample Title".into(),
                alt_title: Some("Other Title".into()),
                score,
                tags: vec!["one".into(), "_two".into()],
                language: "ja".into(),
            })
        };
        for (page, category, expected) in [
            ("start", None, ("start", "start", "_default")),
            ("start", Some(""), ("start", "start", "_default")),
            ("start", Some("_default"), ("start", "start", "_default")),
            ("item", Some("log"), ("log:item", "item", "log")),
            ("log:item", Some("log"), ("log:item", "item", "log")),
        ] {
            let found = snapshot(page, category, ScoreValue::Integer(-3));
            assert_eq!(
                (
                    found.fullname.as_str(),
                    found.name.as_str(),
                    found.category.as_str()
                ),
                expected
            );
            assert_eq!(found.rating, "-3");
        }

        let starred = snapshot("start", None, ScoreValue::Float(4.25));
        for (variable, expected) in [
            ("rating", "4.2"),
            ("title", "Sample Title"),
            ("alt_title", "Other Title"),
            ("site", "sample-site"),
            ("language", "ja"),
            ("tags", "one"),
            ("_tags", "_two"),
        ] {
            assert_eq!(
                starred.resolve_variable(variable).as_deref(),
                Some(expected),
                "{variable}"
            );
        }
    }

    #[test]
    fn unknown_details_resolve_to_what_a_page_without_them_shows() {
        let mut page = sample_page("start", "Start", "0");
        page.parent_fullname = None;
        page.parent_title = None;
        page.created_by = None;
        page.created_by_unix = None;
        page.created_by_id = None;
        page.site_title = None;
        page.site_domain = None;
        page.children = None;
        page.summary = None;
        page.first_paragraph = None;
        for (variable, expected) in [
            ("alt_title", Some("")),
            ("parent_fullname", Some("")),
            ("parent_title", Some("")),
            ("parent_name", Some("")),
            ("parent_category", Some("")),
            ("parent_title_linked", Some("")),
            ("created_at", Some("")),
            ("created_by", Some("")),
            ("created_by_unix", Some("")),
            ("created_by_id", Some("")),
            ("created_by_linked", Some("")),
            ("commented_by", Some("")),
            ("commented_by_unix", Some("")),
            ("commented_by_id", Some("")),
            ("commented_by_linked", Some("")),
            ("children", Some("0")),
            ("site_title", Some("scp-wiki")),
            ("site_domain", Some("scp-wiki.wikidot.com")),
            (
                "link",
                Some(
                    "[https://scp-wiki.wikidot.com/start https://scp-wiki.wikidot.com/start]",
                ),
            ),
            ("summary", None),
            ("first_paragraph", None),
            ("404_page_name", None),
            ("rating_percent", None),
            ("form_data", None),
            ("form_raw", None),
            ("form_label", None),
            ("form_hint", None),
            ("content", None),
        ] {
            assert_eq!(
                page.resolve_variable(variable).as_deref(),
                expected,
                "{variable}"
            );
        }

        page.site.clear();
        page.site_domain = Some(String::new());
        assert_eq!(
            page.resolve_variable("link").as_deref(),
            Some("[/start /start]")
        );
    }

    #[test]
    fn known_details_resolve_under_every_documented_name() {
        let mut page = sample_page("log:item", "Item", "7");
        page.parent_fullname = Some("log:hub".to_owned());
        page.parent_title = None;
        page.created_by = Some("Example User".to_owned());
        page.created_by_unix = Some("example-user".to_owned());
        page.created_by_wikidot_profile = true;
        page.updated_by = Some(" ".to_owned());
        page.updated_by_unix = Some("second-user".to_owned());
        page.commented_by = Some("Third User".to_owned());
        page.commented_by_unix = Some("third-user".to_owned());
        page.commented_by_id = Some(9);
        page.missing_page_name = Some("Lost Page".to_owned());
        page.tags = vec!["_b".to_owned(), " ".to_owned(), "_a".to_owned()];
        let user = |url: &str, name: &str| {
            format!("[[span class=\"printuser avatarhover\"]][{url} {name}][[/span]]")
        };
        let created = user(
            "https://www.wikidot.com/user:info/example-user",
            "Example User",
        );
        let updated = user("/user:info/second-user", "second-user");
        let commented = user("/user:info/third-user", "Third User");
        for (variable, expected) in [
            ("FullName", "log:item"),
            ("category", "log"),
            ("title_linked", "[/log:item Item]"),
            ("parent_name", "hub"),
            ("parent_category", "log"),
            ("parent_title_linked", "[/log:hub log:hub]"),
            ("createdby", "Example User"),
            ("created_by_id", "7"),
            ("author", created.as_str()),
            ("updated_by", " "),
            ("updated_by_unix", "second-user"),
            ("updated_by_id", "7"),
            ("user_edited", updated.as_str()),
            ("commented_by_unix", "third-user"),
            ("commented_by_id", "9"),
            ("commented_by_linked", commented.as_str()),
            ("summary", "Summary"),
            ("short", "Summary"),
            ("first_paragraph", "First paragraph"),
            ("404_page_name", "Lost Page"),
            ("tags", ""),
            (
                "_tags_linked",
                "[/system:page-tags/tag/_a _a] [/system:page-tags/tag/_b _b]",
            ),
        ] {
            assert_eq!(
                page.resolve_variable(variable).as_deref(),
                Some(expected),
                "{variable}"
            );
        }
    }

    #[test]
    fn tag_links_are_rooted_unless_the_prefix_names_a_site() {
        let tags = ["scp".to_owned()];
        for (prefix, expected) in [
            (None, "[/system:page-tags/tag/scp scp]"),
            (Some(" "), "[/system:page-tags/tag/scp scp]"),
            (Some("tag-list/tag/"), "[/tag-list/tag/scp scp]"),
            (Some("/tags/"), "[/tags/scp scp]"),
            (
                Some("https://sample-site.example/t/"),
                "[https://sample-site.example/t/scp scp]",
            ),
            (
                Some("http://sample-site.example/t/"),
                "[http://sample-site.example/t/scp scp]",
            ),
        ] {
            assert_eq!(render_tag_links(&tags, prefix), expected, "{prefix:?}");
        }
    }

    #[test]
    fn the_missing_page_name_leaves_other_variables_and_module_bodies_alone() {
        for (source, expected) in [
            ("no variables", "no variables"),
            (
                "%%title%% %%parent::404_page_name%% %%404_PAGE_NAME%%",
                "%%title%% %%parent::404_page_name%% New Page",
            ),
            (
                "[[module ListPages]]\n%%404_page_name%%\n[[/module]]\n%%404_page_name%%",
                "[[module ListPages]]\n%%404_page_name%%\n[[/module]]\nNew Page",
            ),
        ] {
            assert_eq!(
                substitute_missing_page_name(source, "-new page"),
                expected,
                "{source}"
            );
        }
    }

    #[test]
    fn context_targets_are_read_from_every_way_to_name_a_page() {
        let source = concat!(
            "[[context page=\"log:quoted\"]][[/context]]\n",
            "[[context page='log:single']][[/context]]\n",
            "[[CONTEXT Page = log:bare]][[/CONTEXT]]\n",
            "[[pagecontext log:short]][[/pagecontext]]\n",
            "[[context]][[/context]]\n",
            "[[context page=\" \"]][[/context]]\n",
            "[[context two words]][[/context]]\n",
            "[[context name=other]][[/context]]\n",
            "[[code]]\n[[context log:code]][[/context]]\n[[/code]]\n",
            "[[module ListPages]]\n[[context log:module]][[/context]]\n[[/module]]\n",
        );
        assert_eq!(
            collect_explicit_context_pages(source)
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["log:bare", "log:quoted", "log:short", "log:single"],
        );
        assert_eq!(
            collect_explicit_context_pages("context page=\"log:quoted\""),
            BTreeSet::new()
        );
    }

    #[test]
    fn context_blocks_expand_only_what_they_can_name() {
        let root = sample_page("hub", "Main Hub", "100");
        let unknown = concat!(
            "[[span class=\"error-inline\"]]Unknown page context: ",
            "log:gone[[/span]]"
        );
        for (source, expected) in [
            ("no context", "no context"),
            ("[[/context]] %%title%%", "[[/context]] %%title%%"),
            ("[[context]]open %%title%%", "[[context]]open %%title%%"),
            ("[[context]]plain[[/context]]", "plain"),
            ("a [[context log:gone]]x[[/context]] b", unknown),
            (
                "[[context]]%%title%% [[context]]%%name%%[[/context]] %%rating%%[[/context]]",
                "Main Hub hub 100",
            ),
            (
                "[[context]]%%content%% %%parent::title%% %%^title%% %%context[9]::title%%[[/context]]",
                "%%content%% %%parent::title%% %%^title%% %%context[9]::title%%",
            ),
            (
                "[[context]]%%context[99999999999999999999]::title%%[[/context]]",
                "%%context[99999999999999999999]::title%%",
            ),
            (
                "[[code]]\n[[context]]%%title%%[[/context]]\n[[/code]]",
                "[[code]]\n[[context]]%%title%%[[/context]]\n[[/code]]",
            ),
            (
                "[[context]]\n[[module ListPages]]\n%%title%%\n[[/module]]\n%%title%%[[/context]]",
                "\n[[module ListPages]]\n%%title%%\n[[/module]]\nMain Hub",
            ),
        ] {
            let mut text = source.to_owned();
            resolve_page_variables_and_contexts(&mut text, &root, &|_| None);
            let expected = if expected == unknown {
                format!("a {unknown} b")
            } else {
                expected.to_owned()
            };
            assert_eq!(text, expected, "{source}");
        }
        assert_eq!(select_context_frame(&[], Some("root::")), None);
    }

    #[test]
    fn page_contexts_stop_nesting_at_the_depth_limit() {
        let nested = |blocks: usize| {
            let mut text: String = (1..=blocks)
                .map(|page| format!("[[context page-{page}]]"))
                .collect();
            text.push_str("%%fullname%%");
            text.push_str(&"[[/context]]".repeat(blocks));
            resolve_page_variables_and_contexts(
                &mut text,
                &sample_page("page-0", "Root", "0"),
                &|slug| Some(sample_page(slug, "Nested", "0")),
            );
            text
        };
        assert_eq!(
            nested(MAX_PAGE_CONTEXT_DEPTH - 1),
            format!("page-{}", MAX_PAGE_CONTEXT_DEPTH - 1)
        );
        assert_eq!(
            nested(MAX_PAGE_CONTEXT_DEPTH),
            "[[span class=\"error-inline\"]]Page context depth limit exceeded[[/span]]"
        );
    }

    #[test]
    fn module_ranges_pair_the_closing_tags_wikidot_would() {
        for (source, whole, bodies) in [
            (
                "[[module Rate]]x[[/module]] y",
                vec![(0, 27)],
                vec![(15, 16)],
            ),
            (
                "[[module Rate]]\nx[[/module]]\n[[/module]]",
                vec![(0, 40)],
                vec![(15, 29)],
            ),
            (
                "[[module ListPages]]a[[/module]]b\n[[/module]]",
                vec![(0, 45)],
                vec![(20, 34)],
            ),
            (
                "[[module ListPages]]a[[/module]]b\n[[code]]\n[[/module]]\n[[/code]]",
                vec![(0, 32)],
                vec![(20, 21)],
            ),
            (
                "[[code]]\n[[module Rate]]x[[/module]]\n[[/code]]",
                vec![],
                vec![],
            ),
            ("a [[module ListPages", vec![(2, 20)], vec![(2, 20)]),
            ("[[/module]]", vec![], vec![]),
            ("[[module ListPages]]", vec![(0, 20)], vec![(20, 20)]),
        ] {
            let literals = LiteralRegionIndex::new_wikidot_syntax(source);
            let bounds = |ranges: Vec<Range<usize>>| {
                ranges
                    .into_iter()
                    .map(|range| (range.start, range.end))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                bounds(protected_module_ranges(source, &literals)),
                whole,
                "{source}"
            );
            assert_eq!(
                bounds(protected_module_body_ranges(source, &literals)),
                bodies,
                "{source}"
            );
        }
    }
}
