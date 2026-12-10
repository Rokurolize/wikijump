/*
 * services/wikigrep/structs.rs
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

pub const DEFAULT_MAX_PAGES: usize = 50;
pub const MAX_PAGES_LIMIT: usize = 500;
pub const DEFAULT_MAX_MATCHES_PER_PAGE: usize = 25;
pub const MAX_MATCHES_PER_PAGE: usize = 200;
pub const MAX_CONTEXT_LINES: usize = 5;
pub const MAX_PATTERN_BYTES: usize = 512;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum WikigrepPatternMode {
    #[default]
    Literal,
    Regex,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikigrepQuery {
    pub site_id: i64,
    pub pattern: String,
    #[serde(default)]
    pub mode: WikigrepPatternMode,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub include_hidden_categories: bool,
    #[serde(default)]
    pub context_lines: usize,
    #[serde(default)]
    pub max_pages: Option<usize>,
    #[serde(default)]
    pub max_matches_per_page: Option<usize>,
}

impl WikigrepQuery {
    pub fn effective_max_pages(&self) -> usize {
        self.max_pages
            .unwrap_or(DEFAULT_MAX_PAGES)
            .clamp(1, MAX_PAGES_LIMIT)
    }

    pub fn effective_max_matches_per_page(&self) -> usize {
        self.max_matches_per_page
            .unwrap_or(DEFAULT_MAX_MATCHES_PER_PAGE)
            .clamp(1, MAX_MATCHES_PER_PAGE)
    }

    pub fn effective_context_lines(&self) -> usize {
        self.context_lines.min(MAX_CONTEXT_LINES)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikigrepLineMatch {
    pub line_number: usize,
    pub column: usize,
    pub match_len: usize,
    pub line: String,
    pub matched_text: String,
    pub before_context: Vec<String>,
    pub after_context: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikigrepPageResult {
    pub page_id: i64,
    pub slug: String,
    pub category: String,
    pub title: String,
    pub revision_id: i64,
    pub match_count: usize,
    pub truncated_matches: bool,
    pub matches: Vec<WikigrepLineMatch>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikigrepOutput {
    pub pattern: String,
    pub mode: WikigrepPatternMode,
    pub case_sensitive: bool,
    pub pages_scanned: usize,
    pub pages_matched: usize,
    pub total_matches: usize,
    pub truncated: bool,
    pub results: Vec<WikigrepPageResult>,
}
