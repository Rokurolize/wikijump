/*
 * types/bot_access.rs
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

use crate::error::prelude::{Error, ErrorType, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_BOT_ACCESS_PATTERNS: usize = 64;
pub const MAX_BOT_ACCESS_PATTERN_LEN: usize = 128;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BotAccessMode {
    Allow,
    Deny,
}

impl BotAccessMode {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Allow => "bots",
            Self::Deny => "nobots",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BotAccessPolicy {
    pub mode: BotAccessMode,
    pub patterns: Vec<String>,
}

impl BotAccessPolicy {
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(Error::new(
                "bot access label cannot be empty",
                ErrorType::Request,
            )
            .into());
        }

        let (directive, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((directive, rest)) => (directive, rest.trim()),
            None => (trimmed, ""),
        };

        let mode = if directive.eq_ignore_ascii_case("nobots") {
            BotAccessMode::Deny
        } else if directive.eq_ignore_ascii_case("bots") {
            BotAccessMode::Allow
        } else {
            return Err(Error::new(
                format!(
                    "invalid bot access directive '{directive}': expected 'nobots' or 'bots'"
                ),
                ErrorType::Request,
            )
            .into());
        };

        if rest.is_empty() {
            return Ok(Self {
                mode,
                patterns: vec![String::from("*")],
            });
        }

        let mut patterns = Vec::new();
        for segment in rest.split(',') {
            let pattern = segment.trim();
            if pattern.is_empty() {
                return Err(Error::new(
                    "bot access pattern list contains an empty entry",
                    ErrorType::Request,
                )
                .into());
            }
            if pattern.len() > MAX_BOT_ACCESS_PATTERN_LEN {
                return Err(Error::new(
                    format!(
                        "bot access pattern exceeds maximum length of {MAX_BOT_ACCESS_PATTERN_LEN} bytes"
                    ),
                    ErrorType::Request,
                )
                .into());
            }
            if pattern
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
            {
                return Err(Error::new(
                    "bot access pattern cannot contain whitespace or control characters",
                    ErrorType::Request,
                )
                .into());
            }
            if !patterns
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(pattern))
            {
                patterns.push(pattern.to_owned());
            }
        }

        if patterns.len() > MAX_BOT_ACCESS_PATTERNS {
            return Err(Error::new(
                format!(
                    "bot access policy exceeds maximum of {MAX_BOT_ACCESS_PATTERNS} patterns"
                ),
                ErrorType::Request,
            )
            .into());
        }

        Ok(Self { mode, patterns })
    }

    pub fn canonical_string(&self) -> String {
        format!("{} {}", self.mode.keyword(), self.patterns.join(","))
    }

    pub fn allows_bot(&self, bot_name: &str) -> bool {
        let matched = self
            .patterns
            .iter()
            .any(|pattern| wildcard_matches_case_insensitive(pattern, bot_name));
        match self.mode {
            BotAccessMode::Deny => !matched,
            BotAccessMode::Allow => matched,
        }
    }

    pub fn allows_bot_for_policy(policy: Option<&Self>, bot_name: &str) -> bool {
        match policy {
            Some(policy) => policy.allows_bot(bot_name),
            None => true,
        }
    }
}

impl fmt::Display for BotAccessPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.canonical_string())
    }
}

fn wildcard_matches_case_insensitive(pattern: &str, candidate: &str) -> bool {
    let pat: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = candidate.to_lowercase().chars().collect();

    let (mut p_idx, mut t_idx) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while t_idx < text.len() {
        if p_idx < pat.len() && pat[p_idx] == text[t_idx] {
            p_idx += 1;
            t_idx += 1;
        } else if p_idx < pat.len() && pat[p_idx] == '*' {
            star_idx = Some(p_idx);
            match_idx = t_idx;
            p_idx += 1;
        } else if let Some(star) = star_idx {
            p_idx = star + 1;
            match_idx += 1;
            t_idx = match_idx;
        } else {
            return false;
        }
    }

    while p_idx < pat.len() && pat[p_idx] == '*' {
        p_idx += 1;
    }

    p_idx == pat.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_and_scoped_nobots_and_bots_labels() {
        let default_deny = BotAccessPolicy::parse("nobots").unwrap();
        assert_eq!(default_deny.mode, BotAccessMode::Deny);
        assert_eq!(default_deny.patterns, vec!["*"]);
        assert_eq!(default_deny.canonical_string(), "nobots *");

        let scoped_deny =
            BotAccessPolicy::parse("  NoBots  tagfixer/*, archiver , TAGFIXER/*  ")
                .unwrap();
        assert_eq!(scoped_deny.mode, BotAccessMode::Deny);
        assert_eq!(scoped_deny.patterns, vec!["tagfixer/*", "archiver"]);
        assert_eq!(scoped_deny.canonical_string(), "nobots tagfixer/*,archiver");

        let default_allow = BotAccessPolicy::parse("bots").unwrap();
        assert_eq!(default_allow.mode, BotAccessMode::Allow);
        assert_eq!(default_allow.patterns, vec!["*"]);
        assert_eq!(default_allow.canonical_string(), "bots *");

        let scoped_allow = BotAccessPolicy::parse("bots archiver,tagfixer/*").unwrap();
        assert_eq!(scoped_allow.mode, BotAccessMode::Allow);
        assert_eq!(scoped_allow.patterns, vec!["archiver", "tagfixer/*"]);
    }

    #[test]
    fn evaluates_bot_wildcard_matching_for_deny_and_allow() {
        let deny_all = BotAccessPolicy::parse("nobots *").unwrap();
        assert!(!deny_all.allows_bot("archiver"));
        assert!(!deny_all.allows_bot("tagfixer/v2"));

        let deny_scoped = BotAccessPolicy::parse("nobots tagfixer/*,archiver").unwrap();
        assert!(!deny_scoped.allows_bot("tagfixer/v2"));
        assert!(!deny_scoped.allows_bot("TagFixer/cleanup"));
        assert!(!deny_scoped.allows_bot("archiver"));
        assert!(deny_scoped.allows_bot("archiver-v2"));
        assert!(deny_scoped.allows_bot("crom-bot"));

        let allow_scoped = BotAccessPolicy::parse("bots tagfixer/*,archiver").unwrap();
        assert!(allow_scoped.allows_bot("tagfixer/v2"));
        assert!(allow_scoped.allows_bot("Archiver"));
        assert!(!allow_scoped.allows_bot("crom-bot"));

        assert!(BotAccessPolicy::allows_bot_for_policy(None, "any-bot"));
    }

    #[test]
    fn rejects_invalid_bot_access_labels() {
        for invalid in [
            "",
            "   ",
            "allow *",
            "nobots a,,b",
            "nobots a, ",
            "nobots tag fixer",
            "nobots bad\npattern",
        ] {
            assert!(
                BotAccessPolicy::parse(invalid).is_err(),
                "expected '{invalid}' to be rejected"
            );
        }
    }
}
