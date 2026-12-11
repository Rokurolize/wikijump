/*
 * services/render/ftml_schema.rs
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

//! JSON Schema (Draft 2020-12) export for FTML syntax trees, parser settings,
//! and Deepwell's FTML integration diagnostics.

#![warn(missing_docs)]

use serde_json::{Value as JsonValue, json};

/// JSON Schema Draft 2020-12 meta-schema URI.
pub const FTML_JSON_SCHEMA_DIALECT: &str = "https://json-schema.org/draft/2020-12/schema";

/// Canonical schema `$id` URI for the exported FTML schema bundle.
pub const FTML_JSON_SCHEMA_ID: &str =
    "https://wikijump.org/schemas/ftml/v1/ftml.schema.json";

/// Builds the Draft 2020-12 JSON Schema describing FTML's serialized AST,
/// parser settings, embed source rules, parse warnings, and renderer options.
pub fn ftml_json_schema() -> JsonValue {
    json!({
        "$schema": FTML_JSON_SCHEMA_DIALECT,
        "$id": FTML_JSON_SCHEMA_ID,
        "title": "FTML and Deepwell Wikitext Schema",
        "description": "JSON Schema for FTML syntax trees, parser settings, diagnostics, and renderer options consumed across languages.",
        "type": "object",
        "properties": {
            "tree": { "$ref": "#/$defs/SyntaxTree" },
            "settings": { "$ref": "#/$defs/ParserBridgeSettings" },
            "warnings": {
                "type": "array",
                "items": { "$ref": "#/$defs/ParseWarning" }
            }
        },
        "$defs": {
            "Layout": {
                "type": "string",
                "enum": ["wikidot", "wikijump"]
            },
            "WikitextMode": {
                "type": "string",
                "enum": ["page", "draft", "forum-post", "direct-message", "list"]
            },
            "RenderContextKind": {
                "type": "string",
                "enum": ["page", "include", "component", "offset"]
            },
            "MarkdownFlavor": {
                "type": "string",
                "enum": ["common-mark", "git-hub", "discord"]
            },
            "EmbedSourceRule": {
                "type": "object",
                "required": ["name", "allowed_hosts"],
                "properties": {
                    "name": { "type": "string" },
                    "allowed_hosts": {
                        "type": "array",
                        "items": { "type": "string" }
                    },
                    "required_path_prefix": { "type": ["string", "null"] },
                    "enabled": { "type": "boolean" }
                }
            },
            "EmbedSourceSettings": {
                "type": "object",
                "required": ["sources"],
                "properties": {
                    "sources": {
                        "type": "array",
                        "items": { "$ref": "#/$defs/EmbedSourceRule" }
                    }
                }
            },
            "ParserBridgeSettings": {
                "type": "object",
                "required": ["wikitext"],
                "properties": {
                    "wikitext": { "type": "object" },
                    "enable-legacy-includes": { "type": "boolean" },
                    "embed-sources": { "$ref": "#/$defs/EmbedSourceSettings" }
                }
            },
            "WarningRange": {
                "type": "object",
                "required": [
                    "start",
                    "end",
                    "token-start",
                    "token-end",
                    "line-start",
                    "col-start",
                    "line-end",
                    "col-end"
                ],
                "properties": {
                    "start": { "type": "integer", "minimum": 0 },
                    "end": { "type": "integer", "minimum": 0 },
                    "token-start": { "type": "integer", "minimum": 0 },
                    "token-end": { "type": "integer", "minimum": 0 },
                    "line-start": { "type": "integer", "minimum": 1 },
                    "col-start": { "type": "integer", "minimum": 1 },
                    "line-end": { "type": "integer", "minimum": 1 },
                    "col-end": { "type": "integer", "minimum": 1 }
                }
            },
            "ParseWarning": {
                "type": "object",
                "required": ["severity", "rule", "range", "kind"],
                "properties": {
                    "severity": {
                        "type": "string",
                        "enum": ["warning", "info"]
                    },
                    "token": { "type": ["string", "null"] },
                    "rule": { "type": "string" },
                    "range": { "$ref": "#/$defs/WarningRange" },
                    "kind": {
                        "oneOf": [
                            { "type": "string" },
                            { "type": "object" }
                        ]
                    },
                    "metadata": {
                        "type": "object",
                        "additionalProperties": { "type": "string" }
                    }
                }
            },
            "ContainerType": {
                "oneOf": [
                    {
                        "type": "string",
                        "enum": [
                            "bold",
                            "italics",
                            "underline",
                            "superscript",
                            "subscript",
                            "strikethrough",
                            "monospace",
                            "span",
                            "heading-label",
                            "div",
                            "mark",
                            "blockquote",
                            "note",
                            "insertion",
                            "deletion",
                            "hidden",
                            "invisible",
                            "size",
                            "ruby",
                            "ruby-text",
                            "paragraph"
                        ]
                    },
                    {
                        "type": "object",
                        "properties": {
                            "align": { "type": "string" },
                            "header": { "type": "object" }
                        }
                    }
                ]
            },
            "Container": {
                "type": "object",
                "required": ["type", "attributes", "elements"],
                "properties": {
                    "type": { "$ref": "#/$defs/ContainerType" },
                    "attributes": { "type": "object" },
                    "elements": {
                        "type": "array",
                        "items": { "$ref": "#/$defs/Element" }
                    }
                }
            },
            "Element": {
                "type": "object",
                "required": ["element"],
                "properties": {
                    "element": { "type": "string" },
                    "data": {}
                }
            },
            "SyntaxTree": {
                "type": "object",
                "required": ["elements"],
                "properties": {
                    "elements": {
                        "type": "array",
                        "items": { "$ref": "#/$defs/Element" }
                    },
                    "table-of-contents": { "type": "array" },
                    "footnotes": { "type": "array" },
                    "bibliographies": { "type": "array" },
                    "wikitext-len": { "type": "integer", "minimum": 0 }
                }
            }
        }
    })
}

/// Serializes [`ftml_json_schema`] into a pretty-printed JSON string.
pub fn ftml_json_schema_string() -> String {
    serde_json::to_string_pretty(&ftml_json_schema())
        .expect("FTML JSON schema serializes cleanly")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::parse_warnings::detect_unused_block_arguments;
    use crate::services::render::parser_settings::ParserBridgeSettings;
    use ftml::data::{PageInfo, ScoreValue};
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    #[test]
    fn schema_declares_draft_2020_12_and_core_definitions() {
        let schema = ftml_json_schema();
        assert_eq!(schema["$schema"], FTML_JSON_SCHEMA_DIALECT);
        assert_eq!(schema["$id"], FTML_JSON_SCHEMA_ID);
        let defs = schema["$defs"].as_object().expect("$defs object");
        for key in [
            "SyntaxTree",
            "Element",
            "Container",
            "ContainerType",
            "ParserBridgeSettings",
            "EmbedSourceSettings",
            "ParseWarning",
            "WarningRange",
            "RenderContextKind",
            "MarkdownFlavor",
        ] {
            assert!(defs.contains_key(key), "missing schema definition {key}");
        }
    }

    #[test]
    fn serialized_ftml_tree_and_warnings_match_schema_required_keys() {
        let schema = ftml_json_schema();
        let source = "[[div bogus=\"1\"]]**Hello**[[/div]]";
        let tokens = ftml::tokenize(source);
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("sandbox"),
            title: Cow::Borrowed("Test Page"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();

        let tree_json = serde_json::to_value(&tree).expect("serialize tree");
        for req in schema["$defs"]["SyntaxTree"]["required"]
            .as_array()
            .unwrap()
        {
            let key = req.as_str().unwrap();
            assert!(tree_json.get(key).is_some(), "tree missing key {key}");
        }

        let bridge =
            ParserBridgeSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let bridge_json = serde_json::to_value(&bridge).expect("serialize bridge");
        for req in schema["$defs"]["ParserBridgeSettings"]["required"]
            .as_array()
            .unwrap()
        {
            let key = req.as_str().unwrap();
            assert!(bridge_json.get(key).is_some(), "bridge missing key {key}");
        }

        let warnings = detect_unused_block_arguments(source);
        let warn_json = serde_json::to_value(&warnings[0]).expect("serialize warning");
        for req in schema["$defs"]["ParseWarning"]["required"]
            .as_array()
            .unwrap()
        {
            let key = req.as_str().unwrap();
            assert!(warn_json.get(key).is_some(), "warning missing key {key}");
        }
    }
}
