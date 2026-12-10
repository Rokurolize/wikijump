/*
 * services/settings/editor_layout.rs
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
use sea_orm::JsonValue;
use std::collections::HashSet;

pub const MAX_EDITOR_SNIPPETS: usize = 32;
pub const MAX_SNIPPET_ID_LEN: usize = 64;
pub const MAX_SNIPPET_LABEL_LEN: usize = 64;
pub const MAX_SNIPPET_TEXT_LEN: usize = 2_048;
pub const MAX_SNIPPET_DESCRIPTION_LEN: usize = 256;

pub const KNOWN_TOOLBAR_OPERATIONS: &[&str] = &[
    "heading1",
    "heading2",
    "heading3",
    "heading4",
    "heading5",
    "heading6",
    "bold",
    "italic",
    "strike",
    "teletype",
    "quote",
    "bullet-list",
    "numbered-list",
    "horizontal-rule",
    "raw",
    "link",
    "image",
    "table",
    "code",
    "footnote",
    "math",
    "inline-math",
];

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EditorLayoutPreset {
    #[default]
    Standard,
    Compact,
    Minimal,
    Extended,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EditorSnippet {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessible_label: Option<String>,
    pub before: String,
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EditorLayoutConfig {
    #[serde(default)]
    pub preset: EditorLayoutPreset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar_operations: Option<Vec<String>>,
    #[serde(default)]
    pub custom_snippets: Vec<EditorSnippet>,
    #[serde(default)]
    pub show_preview_by_default: bool,
    #[serde(default = "default_true")]
    pub show_properties_panel: bool,
}

fn default_true() -> bool {
    true
}

impl Default for EditorLayoutConfig {
    fn default() -> Self {
        Self {
            preset: EditorLayoutPreset::Standard,
            toolbar_operations: None,
            custom_snippets: Vec::new(),
            show_preview_by_default: false,
            show_properties_panel: true,
        }
    }
}

impl EditorLayoutConfig {
    pub fn validate(&self) -> Result<()> {
        if let Some(ops) = &self.toolbar_operations {
            let mut seen = HashSet::new();
            for op in ops {
                if !KNOWN_TOOLBAR_OPERATIONS.contains(&op.as_str()) {
                    return Err(Error::new(
                        format!("unknown editor toolbar operation: {op}"),
                        ErrorType::BadRequest,
                    )
                    .into());
                }
                if !seen.insert(op.as_str()) {
                    return Err(Error::new(
                        format!("duplicate editor toolbar operation: {op}"),
                        ErrorType::BadRequest,
                    )
                    .into());
                }
            }
        }

        if self.custom_snippets.len() > MAX_EDITOR_SNIPPETS {
            return Err(Error::new(
                format!(
                    "editor layout cannot define more than {MAX_EDITOR_SNIPPETS} custom snippets"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }

        let mut snippet_ids = HashSet::new();
        for snippet in &self.custom_snippets {
            let id = snippet.id.trim();
            if id.is_empty()
                || id.len() > MAX_SNIPPET_ID_LEN
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return Err(Error::new(
                    format!("invalid editor snippet id: {}", snippet.id),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if !snippet_ids.insert(id) {
                return Err(Error::new(
                    format!("duplicate editor snippet id: {id}"),
                    ErrorType::BadRequest,
                )
                .into());
            }
            let label = snippet.label.trim();
            if label.is_empty() || label.len() > MAX_SNIPPET_LABEL_LEN {
                return Err(Error::new(
                    format!("invalid editor snippet label for {id}"),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if snippet.before.is_empty() && snippet.after.is_empty() {
                return Err(Error::new(
                    format!(
                        "editor snippet {id} must define at least one of before or after"
                    ),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if snippet.before.len() > MAX_SNIPPET_TEXT_LEN
                || snippet.after.len() > MAX_SNIPPET_TEXT_LEN
                || snippet.placeholder.len() > MAX_SNIPPET_TEXT_LEN
            {
                return Err(Error::new(
                    format!("editor snippet {id} exceeds maximum text length"),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if let Some(desc) = &snippet.description
                && desc.len() > MAX_SNIPPET_DESCRIPTION_LEN
            {
                return Err(Error::new(
                    format!("editor snippet {id} description exceeds maximum length"),
                    ErrorType::BadRequest,
                )
                .into());
            }
        }

        Ok(())
    }

    pub fn to_json(&self) -> Result<JsonValue> {
        self.validate()?;
        serde_json::to_value(self).map_err(|err| {
            Error::new(
                format!("failed to serialize editor layout config: {err}"),
                ErrorType::BadRequest,
            )
            .into()
        })
    }

    pub fn from_json(value: &JsonValue) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snippet(id: &str) -> EditorSnippet {
        EditorSnippet {
            id: id.to_owned(),
            label: String::from("Collapsible"),
            accessible_label: Some(String::from("Insert collapsible block")),
            before: String::from("[[collapsible show=\"+ Show\" hide=\"- Hide\"]]\n"),
            after: String::from("\n[[/collapsible]]"),
            placeholder: String::from("Hidden text"),
            description: Some(String::from("Standard collapsible block")),
        }
    }

    #[test]
    fn editor_layout_validates_and_round_trips_json() {
        let config = EditorLayoutConfig {
            preset: EditorLayoutPreset::Extended,
            toolbar_operations: Some(vec![
                String::from("bold"),
                String::from("italic"),
                String::from("link"),
            ]),
            custom_snippets: vec![sample_snippet("collapsible")],
            show_preview_by_default: true,
            show_properties_panel: false,
        };

        let json = config.to_json().expect("valid layout serializes");
        let parsed = EditorLayoutConfig::from_json(&json).expect("round trips");
        assert_eq!(parsed, config);
    }

    #[test]
    fn editor_layout_rejects_unknown_or_duplicate_toolbar_operations() {
        let unknown = EditorLayoutConfig {
            toolbar_operations: Some(vec![String::from("not-a-tool")]),
            ..Default::default()
        };
        assert!(unknown.validate().is_err());

        let duplicate = EditorLayoutConfig {
            toolbar_operations: Some(vec![String::from("bold"), String::from("bold")]),
            ..Default::default()
        };
        assert!(duplicate.validate().is_err());
    }

    #[test]
    fn editor_layout_rejects_invalid_or_duplicate_snippets() {
        let duplicate = EditorLayoutConfig {
            custom_snippets: vec![sample_snippet("dup"), sample_snippet("dup")],
            ..Default::default()
        };
        assert!(duplicate.validate().is_err());

        let mut empty_text = sample_snippet("empty");
        empty_text.before.clear();
        empty_text.after.clear();
        let empty_cfg = EditorLayoutConfig {
            custom_snippets: vec![empty_text],
            ..Default::default()
        };
        assert!(empty_cfg.validate().is_err());

        let mut bad_id = sample_snippet("bad id!");
        bad_id.id = String::from("bad id!");
        let bad_id_cfg = EditorLayoutConfig {
            custom_snippets: vec![bad_id],
            ..Default::default()
        };
        assert!(bad_id_cfg.validate().is_err());
    }
}
