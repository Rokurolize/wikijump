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
use ftml::data::{PageInfo, ScoreValue};
use regex::Regex;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

pub(crate) const MAX_PAGE_CONTEXT_DEPTH: usize = 16;

static LIST_PAGES_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*module\s+listpages\b.*?\[\[/module\]\]")
        .expect("listpages block regex is valid")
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
        r"(?i)%%(?:(?P<chain>(?:parent|root|context\[[0-9]+\])::|\^+))?(?P<var>[a-z_][a-z0-9_]*)%%",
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
    pub comments: Option<i64>,
    pub revisions: Option<i64>,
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
            comments: None,
            revisions: None,
        }
    }

    /// Resolves a ListPages-compatible variable name against this page snapshot.
    /// Returns `None` for unknown variable names so non-page `%%...%%` tokens
    /// are preserved untouched.
    pub fn resolve_variable(&self, var_name: &str) -> Option<String> {
        match var_name.to_ascii_lowercase().as_str() {
            "fullname" => Some(self.fullname.clone()),
            "name" => Some(self.name.clone()),
            "category" => Some(self.category.clone()),
            "title" => Some(self.title.clone()),
            "title_linked" => Some(format!("[/{} {}]", self.fullname, self.title)),
            "alt_title" => Some(self.alt_title.clone().unwrap_or_default()),
            "site" => Some(self.site.clone()),
            "link" => Some(format!("/{}", self.fullname)),
            "tags" => Some(self.tags.join(" ")),
            "rating" => Some(self.rating.clone()),
            "language" => Some(self.language.clone()),
            "parent_fullname" => Some(self.parent_fullname.clone().unwrap_or_default()),
            "parent_title" => Some(self.parent_title.clone().unwrap_or_default()),
            "created_by" => Some(self.created_by.clone().unwrap_or_default()),
            "comments" => Some(self.comments.unwrap_or(0).to_string()),
            "revisions" => Some(self.revisions.unwrap_or(0).to_string()),
            _ => None,
        }
    }
}

/// Collects all explicit target page slugs referenced in `[[context page="..."]]`
/// or `[[pagecontext page="..."]]` blocks outside literal regions.
pub(crate) fn collect_explicit_context_pages(wikitext: &str) -> BTreeSet<String> {
    let mut pages = BTreeSet::new();
    let lower = wikitext.to_ascii_lowercase();
    if !lower.contains("[[context") && !lower.contains("[[pagecontext") {
        return pages;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    for captures in CONTEXT_TOKEN_REGEX.captures_iter(wikitext) {
        let Some(open) = captures.name("open") else {
            continue;
        };
        if literal_regions.contains(open.start()) {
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
    let lower = wikitext.to_ascii_lowercase();
    lower.contains("[[context")
        || lower.contains("[[pagecontext")
        || wikitext.contains("%%")
}

/// Expands explicit `[[context page="..."]]...[[/context]]` blocks and page
/// variables (`%%fullname%%`, `%%title%%`, `%%parent::title%%`, `%%root::fullname%%`,
/// `%%context[N]::title%%`, `%%^title%%`) outside literal regions and outside
/// `[[module ListPages]]...[[/module]]` blocks.
pub(crate) fn resolve_page_variables_and_contexts(
    wikitext: &mut String,
    root: &PageContextSnapshot,
    lookup: &dyn Fn(&str) -> Option<PageContextSnapshot>,
) {
    if !wikitext_has_page_contexts_or_variables(wikitext) {
        return;
    }
    let mut stack = vec![root.clone()];
    let resolved = resolve_scope(wikitext, &mut stack, lookup);
    *wikitext = resolved;
}

fn resolve_scope(
    source: &str,
    stack: &mut Vec<PageContextSnapshot>,
    lookup: &dyn Fn(&str) -> Option<PageContextSnapshot>,
) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let list_pages_ranges: Vec<Range<usize>> = LIST_PAGES_BLOCK_REGEX
        .find_iter(source)
        .filter(|m| !literal_regions.contains(m.start()))
        .map(|m| m.start()..m.end())
        .collect();

    let is_protected = |pos: usize| -> bool {
        literal_regions.contains(pos)
            || list_pages_ranges
                .iter()
                .any(|r| pos >= r.start && pos < r.end)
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
        } else if let Some(close) = captures.name("close") {
            if is_protected(close.start()) || depth == 0 {
                continue;
            }
            depth -= 1;
            if depth == 0
                && let Some((open_start, open_end, target)) = current_open.take()
            {
                // Expand plain variables in the text before this context block.
                output.push_str(&expand_vars_in_segment(
                    &source[cursor..open_start],
                    stack,
                ));
                let inner = &source[open_end..close.start()];
                let expanded_inner =
                    expand_context_block(target.as_deref(), inner, stack, lookup);
                output.push_str(&expanded_inner);
                cursor = close.end();
            }
        }
    }

    // Expand variables in the trailing segment.
    output.push_str(&expand_vars_in_segment(&source[cursor..], stack));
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
        return resolve_scope(inner, stack, lookup);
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
    let rendered = resolve_scope(inner, stack, lookup);
    stack.pop();
    rendered
}

fn expand_vars_in_segment(segment: &str, stack: &[PageContextSnapshot]) -> String {
    if !segment.contains("%%") {
        return segment.to_owned();
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(segment);
    let list_pages_ranges: Vec<Range<usize>> = LIST_PAGES_BLOCK_REGEX
        .find_iter(segment)
        .filter(|m| !literal_regions.contains(m.start()))
        .map(|m| m.start()..m.end())
        .collect();

    let mut output = String::with_capacity(segment.len());
    let mut cursor = 0usize;

    for captures in PAGE_VAR_REGEX.captures_iter(segment) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start())
            || list_pages_ranges
                .iter()
                .any(|r| full.start() >= r.start && full.start() < r.end)
        {
            continue;
        }
        let chain = captures.name("chain").map(|m| m.as_str());
        let var = captures.name("var").map_or("", |m| m.as_str());
        let Some(target_frame) = select_context_frame(stack, chain) else {
            continue;
        };
        let Some(value) = target_frame.resolve_variable(var) else {
            continue;
        };
        output.push_str(&segment[cursor..full.start()]);
        output.push_str(&value);
        cursor = full.end();
    }
    output.push_str(&segment[cursor..]);
    output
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
            comments: Some(12),
            revisions: Some(4),
        }
    }

    #[test]
    fn expands_current_page_variables_outside_list_pages() {
        let root = sample_page("scp:scp-173", "The Sculpture", "420");
        let mut text = concat!(
            "Page: %%fullname%% (%%category%% / %%name%%) - %%title%% [%%rating%%]\n",
            "[[module ListPages]]\n",
            "Listed: %%fullname%% - %%title%%\n",
            "[[/module]]\n",
            "Code:\n[[code]]\n%%fullname%%\n[[/code]]\n",
        )
        .to_owned();

        resolve_page_variables_and_contexts(&mut text, &root, &|_| None);

        assert!(text.contains("Page: scp:scp-173 (scp / scp-173) - The Sculpture [420]"));
        assert!(text.contains("Listed: %%fullname%% - %%title%%"));
        assert!(text.contains("Code:\n[[code]]\n%%fullname%%\n[[/code]]"));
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

        resolve_page_variables_and_contexts(&mut text, &root, &|slug| match slug {
            "scp:scp-096" => Some(child.clone()),
            "fragment:096-log" => Some(grandchild.clone()),
            _ => None,
        });

        assert!(text.contains("Root: Main Hub"));
        assert!(text.contains(
            "Child: The Shy Guy | Parent: Main Hub | Root: hub | Up: Main Hub"
        ));
        assert!(text.contains(
            "Grandchild: Incident Log | Parent: The Shy Guy | Root: Main Hub | Ctx1: scp-096 | Up2: Main Hub"
        ));
        assert!(text.contains("Back to root: hub"));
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

        resolve_page_variables_and_contexts(&mut text, &root, &|slug| match slug {
            "page-a" => Some(root.clone()),
            "page-b" => Some(page_b.clone()),
            _ => None,
        });

        assert!(text.contains("Recursive page context detected: page-a"));
    }
}
