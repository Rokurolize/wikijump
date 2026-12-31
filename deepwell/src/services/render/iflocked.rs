/*
 * services/render/iflocked.rs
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

use super::compat::text_fragments::CompatTextFragments;
use super::literal_regions::LiteralRegionIndex;
use crate::services::render::ascii_search::contains_ignore_ascii_case;
use crate::types::PageLockType;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

static IFLOCKED_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?P<open>\[\[iflocked(?P<spec>[^\S\r\n][^\]\r\n]*)?\]\])|(?P<close>\[\[/iflocked\]\])"#,
    )
    .expect("iflocked token regex is valid")
});

pub(super) fn wikitext_has_executable_iflocked(wikitext: &str) -> bool {
    if !contains_ignore_ascii_case(wikitext, "[[iflocked") {
        return false;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    IFLOCKED_TOKEN_REGEX
        .captures_iter(wikitext)
        .any(|captures| {
            captures
                .name("open")
                .is_some_and(|token| !literal_regions.contains(token.start()))
        })
}

fn match_lock_predicate(token: &str, active_lock: Option<PageLockType>) -> Option<bool> {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "true" | "yes" | "1" | "locked" => Some(active_lock.is_some()),
        "false" | "no" | "0" | "unlocked" => Some(active_lock.is_none()),
        _ => lower
            .parse::<PageLockType>()
            .ok()
            .map(|expected| active_lock == Some(expected)),
    }
}

pub fn iflocked_conditions_match(spec: &str, active_lock: Option<PageLockType>) -> bool {
    let tokens: Vec<&str> = spec
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return active_lock.is_some();
    }

    let mut has_optional_positive = false;
    let mut matched_optional_positive = false;

    for token in tokens {
        if let Some(rest) = token.strip_prefix('-').or_else(|| token.strip_prefix('!')) {
            let Some(predicate) = match_lock_predicate(rest, active_lock) else {
                return false;
            };
            if predicate {
                return false;
            }
        } else if let Some(rest) = token.strip_prefix('+') {
            let Some(predicate) = match_lock_predicate(rest, active_lock) else {
                return false;
            };
            if !predicate {
                return false;
            }
        } else {
            let lower = token.to_ascii_lowercase();
            if matches!(lower.as_str(), "false" | "no" | "0" | "unlocked") {
                if active_lock.is_some() {
                    return false;
                }
                continue;
            }
            let Some(predicate) = match_lock_predicate(token, active_lock) else {
                return false;
            };
            has_optional_positive = true;
            if predicate {
                matched_optional_positive = true;
            }
        }
    }

    !has_optional_positive || matched_optional_positive
}

#[derive(Debug)]
struct OpenIflockedGate {
    start: usize,
    end: usize,
    spec: String,
}

#[derive(Debug)]
struct Replacement {
    range: Range<usize>,
    text: String,
}

pub(super) fn resolve_iflocked_blocks(
    wikitext: &mut String,
    active_lock: Option<PageLockType>,
    preserved: &mut CompatTextFragments,
) {
    if !contains_ignore_ascii_case(wikitext, "iflocked") {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    let mut stack = Vec::<OpenIflockedGate>::new();
    let mut replacements = Vec::<Replacement>::new();

    for captures in IFLOCKED_TOKEN_REGEX.captures_iter(wikitext) {
        crate::scan_work::record_scan_work();
        let token = captures.get(0).expect("iflocked token");
        if literal_regions.contains(token.start()) {
            continue;
        }

        if captures.name("open").is_some() {
            stack.push(OpenIflockedGate {
                start: token.start(),
                end: token.end(),
                spec: captures
                    .name("spec")
                    .map_or("", |value| value.as_str())
                    .to_owned(),
            });
            continue;
        }

        if stack.len() > 1 {
            stack.pop();
            continue;
        }

        let Some(outer) = stack.pop() else {
            replacements.push(Replacement {
                range: token.start()..token.end(),
                text: preserved.push_gate_token_escaped_html_text(token.as_str()),
            });
            continue;
        };

        let text = if iflocked_conditions_match(&outer.spec, active_lock) {
            let mut body = wikitext[outer.end..token.start()].to_owned();
            resolve_iflocked_blocks(&mut body, active_lock, preserved);
            body
        } else {
            String::new()
        };
        replacements.push(Replacement {
            range: outer.start..token.end(),
            text,
        });
    }

    for unclosed in stack {
        replacements.push(Replacement {
            range: unclosed.start..unclosed.end,
            text: preserved.push_gate_token_escaped_html_text(
                &wikitext[unclosed.start..unclosed.end],
            ),
        });
    }

    if replacements.is_empty() {
        return;
    }
    replacements.sort_unstable_by_key(|replacement| replacement.range.start);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0;
    for replacement in replacements {
        output.push_str(&wikitext[cursor..replacement.range.start]);
        output.push_str(&replacement.text);
        cursor = replacement.range.end;
    }
    output.push_str(&wikitext[cursor..]);
    *wikitext = output;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_lock_status_and_lock_type_conditions() {
        assert!(iflocked_conditions_match("", Some(PageLockType::Wikidot)));
        assert!(!iflocked_conditions_match("", None));

        assert!(iflocked_conditions_match(
            "true",
            Some(PageLockType::PermissionOnly)
        ));
        assert!(!iflocked_conditions_match("true", None));

        assert!(iflocked_conditions_match("false", None));
        assert!(!iflocked_conditions_match(
            "false",
            Some(PageLockType::Wikidot)
        ));
        assert!(iflocked_conditions_match("-locked", None));
        assert!(!iflocked_conditions_match(
            "-locked",
            Some(PageLockType::Wikidot)
        ));
        assert!(iflocked_conditions_match("unlocked", None));

        assert!(iflocked_conditions_match(
            "permission-only",
            Some(PageLockType::PermissionOnly)
        ));
        assert!(!iflocked_conditions_match(
            "permission-only",
            Some(PageLockType::Wikidot)
        ));
        assert!(iflocked_conditions_match(
            "wikidot, author-only",
            Some(PageLockType::AuthorOrPermissionOnly)
        ));
        assert!(iflocked_conditions_match(
            "+locked -wikidot",
            Some(PageLockType::PermissionOnly)
        ));
        assert!(!iflocked_conditions_match(
            "+locked -wikidot",
            Some(PageLockType::Wikidot)
        ));
        assert!(!iflocked_conditions_match(
            "unknown-condition",
            Some(PageLockType::Wikidot)
        ));
    }

    #[test]
    fn resolves_nested_and_preserves_literal_code_blocks() {
        let mut source = String::from(
            "[[iflocked]]Locked[[iflocked permission-only]] (staff)[[/iflocked]][[/iflocked]]\n\
             [[iflocked false]]Unlocked[[/iflocked]]\n\
             [[code]]\n[[iflocked]]literal[[/iflocked]]\n[[/code]]",
        );
        let mut preserved = CompatTextFragments::new(&source);
        resolve_iflocked_blocks(
            &mut source,
            Some(PageLockType::PermissionOnly),
            &mut preserved,
        );

        assert!(source.contains("Locked (staff)"));
        assert!(!source.contains("Unlocked"));
        assert!(source.contains("[[code]]\n[[iflocked]]literal[[/iflocked]]\n[[/code]]"));
    }

    #[test]
    fn ignores_iflocked_inside_literal_regions_for_executable_check() {
        assert!(wikitext_has_executable_iflocked(
            "[[iflocked]]Locked[[/iflocked]]"
        ));
        assert!(!wikitext_has_executable_iflocked(
            "[[code]]\n[[iflocked]]Locked[[/iflocked]]\n[[/code]]"
        ));
    }
}
