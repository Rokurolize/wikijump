/*
 * services/render/ifcontext.rs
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

//! `[[ifcontext ...]]...[[/ifcontext]]` conditional block evaluation.
//!
//! Provides MediaWiki `<includeonly>` / `<noinclude>` style conditional
//! rendering using `[[iftags]]`-compatible selector algebra (`+`, `-`, and
//! bare context names) over [`RenderContextKind`].

#![warn(missing_docs)]

use super::literal_regions::LiteralRegionIndex;
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::str::FromStr;
use std::sync::LazyLock;

static IFCONTEXT_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?P<open>\[\[ifcontext(?P<spec>[^\S\r\n][^\]\r\n]*)?\]\])|(?P<close>\[\[/ifcontext\]\])"#,
    )
    .expect("ifcontext token regex is valid")
});

/// Active rendering context evaluated by `[[ifcontext ...]]` blocks.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum RenderContextKind {
    /// Page is being displayed directly with no indirection.
    Page,
    /// Page is being included (messy or elements) onto another page.
    Include,
    /// Page is being used as a component.
    Component,
    /// Page is being included via ListPages or another module offset.
    Offset,
}

impl RenderContextKind {
    /// Returns the canonical lowercase keyword for this context.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Include => "include",
            Self::Component => "component",
            Self::Offset => "offset",
        }
    }
}

impl FromStr for RenderContextKind {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "page" => Ok(Self::Page),
            "include" => Ok(Self::Include),
            "component" => Ok(Self::Component),
            "offset" => Ok(Self::Offset),
            _ => Err(()),
        }
    }
}

/// Reports whether `wikitext` contains any executable `[[ifcontext ...]]`
/// opening outside code/comment literal regions.
pub fn wikitext_has_executable_ifcontext(wikitext: &str) -> bool {
    if !contains_ignore_ascii_case(wikitext, "[[ifcontext") {
        return false;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    IFCONTEXT_TOKEN_REGEX
        .captures_iter(wikitext)
        .any(|captures| {
            captures
                .name("open")
                .is_some_and(|token| !literal_regions.contains(token.start()))
        })
}

/// Evaluates an `[[ifcontext ...]]` selector specification against `active_context`.
///
/// Uses the same selector semantics as `[[iftags]]`:
/// - `+ctx` requires `active_context == ctx`.
/// - `-ctx` or `!ctx` forbids `active_context == ctx`.
/// - Bare `ctx` tokens act as an optional positive set where at least one must match.
pub fn ifcontext_conditions_match(spec: &str, active_context: RenderContextKind) -> bool {
    let tokens: Vec<&str> = spec
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return false;
    }

    let mut has_optional_positive = false;
    let mut matched_optional_positive = false;

    for token in tokens {
        if let Some(rest) = token.strip_prefix('-').or_else(|| token.strip_prefix('!')) {
            let Ok(expected) = rest.parse::<RenderContextKind>() else {
                return false;
            };
            if active_context == expected {
                return false;
            }
        } else if let Some(rest) = token.strip_prefix('+') {
            let Ok(expected) = rest.parse::<RenderContextKind>() else {
                return false;
            };
            if active_context != expected {
                return false;
            }
        } else {
            let Ok(expected) = token.parse::<RenderContextKind>() else {
                return false;
            };
            has_optional_positive = true;
            if active_context == expected {
                matched_optional_positive = true;
            }
        }
    }

    !has_optional_positive || matched_optional_positive
}

#[derive(Debug)]
struct OpenIfcontextGate {
    start: usize,
    end: usize,
    spec: String,
}

#[derive(Debug)]
struct Replacement {
    range: Range<usize>,
    text: String,
}

/// Resolves all matched `[[ifcontext ...]]...[[/ifcontext]]` blocks in-place
/// for the supplied [`RenderContextKind`].
pub fn resolve_ifcontext_blocks(
    wikitext: &mut String,
    active_context: RenderContextKind,
) {
    if !contains_ignore_ascii_case(wikitext, "ifcontext") {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    let mut stack: Vec<OpenIfcontextGate> = Vec::new();
    let mut replacements: Vec<Replacement> = Vec::new();

    for captures in IFCONTEXT_TOKEN_REGEX.captures_iter(wikitext) {
        if let Some(open) = captures.name("open") {
            if literal_regions.contains(open.start()) {
                continue;
            }
            let spec = captures
                .name("spec")
                .map(|m| m.as_str().trim().to_owned())
                .unwrap_or_default();
            stack.push(OpenIfcontextGate {
                start: open.start(),
                end: open.end(),
                spec,
            });
        } else if let Some(close) = captures.name("close") {
            if literal_regions.contains(close.start()) {
                continue;
            }
            let Some(gate) = stack.pop() else {
                continue;
            };
            if !stack.is_empty() {
                continue;
            }
            let replacement = if ifcontext_conditions_match(&gate.spec, active_context) {
                let mut body = wikitext[gate.end..close.start()].to_owned();
                resolve_ifcontext_blocks(&mut body, active_context);
                body
            } else {
                String::new()
            };
            replacements.push(Replacement {
                range: gate.start..close.end(),
                text: replacement,
            });
        }
    }

    if replacements.is_empty() {
        return;
    }

    let mut rebuilt = String::with_capacity(wikitext.len());
    let mut cursor = 0;
    for replacement in replacements {
        rebuilt.push_str(&wikitext[cursor..replacement.range.start]);
        rebuilt.push_str(&replacement.text);
        cursor = replacement.range.end;
    }
    rebuilt.push_str(&wikitext[cursor..]);
    *wikitext = rebuilt;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_positive_negative_and_multi_context_selectors() {
        assert!(ifcontext_conditions_match(
            "include",
            RenderContextKind::Include
        ));
        assert!(!ifcontext_conditions_match(
            "include",
            RenderContextKind::Page
        ));
        assert!(ifcontext_conditions_match(
            "include component",
            RenderContextKind::Component
        ));
        assert!(ifcontext_conditions_match(
            "-page",
            RenderContextKind::Offset
        ));
        assert!(!ifcontext_conditions_match(
            "-page",
            RenderContextKind::Page
        ));
        assert!(ifcontext_conditions_match(
            "+component -page",
            RenderContextKind::Component
        ));
        assert!(!ifcontext_conditions_match(
            "unknown",
            RenderContextKind::Page
        ));
    }

    #[test]
    fn resolves_includeonly_and_noinclude_patterns() {
        let template = "[[ifcontext include]]Included body[[/ifcontext]][[ifcontext page]]Docs only[[/ifcontext]]";

        let mut included = template.to_owned();
        resolve_ifcontext_blocks(&mut included, RenderContextKind::Include);
        assert_eq!(included, "Included body");

        let mut direct = template.to_owned();
        resolve_ifcontext_blocks(&mut direct, RenderContextKind::Page);
        assert_eq!(direct, "Docs only");
    }

    #[test]
    fn ignores_ifcontext_inside_code_blocks() {
        let mut source =
            "[[code]]\n[[ifcontext page]]literal[[/ifcontext]]\n[[/code]]".to_owned();
        let original = source.clone();
        resolve_ifcontext_blocks(&mut source, RenderContextKind::Include);
        assert_eq!(source, original);
    }
}
