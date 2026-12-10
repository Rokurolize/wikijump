/*
 * services/openapi/validator.rs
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

use super::schema::{JsonSchema, OpenApiDocument};
use crate::error::prelude::{Error, ErrorType, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
}

fn resolve_ref<'a>(
    ref_path: &str,
    root_schemas: &'a BTreeMap<String, JsonSchema>,
) -> Option<&'a JsonSchema> {
    let name = ref_path.strip_prefix("#/components/schemas/")?;
    root_schemas.get(name)
}

fn validate_inner(
    value: &Value,
    schema: &JsonSchema,
    root_schemas: &BTreeMap<String, JsonSchema>,
    path: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    if let Some(ref ref_path) = schema.ref_path {
        match resolve_ref(ref_path, root_schemas) {
            Some(target) => {
                validate_inner(value, target, root_schemas, path, issues);
            }
            None => {
                issues.push(ValidationIssue {
                    path: path.to_owned(),
                    message: format!("unresolved schema reference '{ref_path}'"),
                });
            }
        }
        return;
    }

    if let Some(ref any_of) = schema.any_of {
        let matched = any_of.iter().any(|candidate| {
            let mut sub = Vec::new();
            validate_inner(value, candidate, root_schemas, path, &mut sub);
            sub.is_empty()
        });
        if !matched {
            issues.push(ValidationIssue {
                path: path.to_owned(),
                message: "value did not match any schema in anyOf".into(),
            });
        }
    }

    if let Some(ref one_of) = schema.one_of {
        let match_count = one_of
            .iter()
            .filter(|candidate| {
                let mut sub = Vec::new();
                validate_inner(value, candidate, root_schemas, path, &mut sub);
                sub.is_empty()
            })
            .count();
        if match_count != 1 {
            issues.push(ValidationIssue {
                path: path.to_owned(),
                message: format!(
                    "value matched {match_count} schemas in oneOf (expected exactly 1)"
                ),
            });
        }
    }

    if let Some(ref allowed) = schema.enum_values
        && !allowed.contains(value)
    {
        issues.push(ValidationIssue {
            path: path.to_owned(),
            message: format!("value {value} is not in enum"),
        });
    }

    if let Some(ref expected_type) = schema.schema_type {
        let type_matches = match expected_type.as_str() {
            "string" => value.is_string(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "array" => value.is_array(),
            "object" => value.is_object(),
            "null" => value.is_null(),
            _ => true,
        };
        if !type_matches {
            issues.push(ValidationIssue {
                path: path.to_owned(),
                message: format!("expected type '{expected_type}'"),
            });
            return;
        }
    }

    match value {
        Value::String(s) => {
            let char_len = s.chars().count();
            if let Some(min) = schema.min_length
                && char_len < min
            {
                issues.push(ValidationIssue {
                    path: path.to_owned(),
                    message: format!(
                        "string length {char_len} is less than minLength {min}"
                    ),
                });
            }
            if let Some(max) = schema.max_length
                && char_len > max
            {
                issues.push(ValidationIssue {
                    path: path.to_owned(),
                    message: format!("string length {char_len} exceeds maxLength {max}"),
                });
            }
            if let Some(ref pattern) = schema.pattern {
                match Regex::new(pattern) {
                    Ok(re) if !re.is_match(s) => issues.push(ValidationIssue {
                        path: path.to_owned(),
                        message: format!("string does not match pattern '{pattern}'"),
                    }),
                    Err(err) => issues.push(ValidationIssue {
                        path: path.to_owned(),
                        message: format!("invalid schema regex '{pattern}': {err}"),
                    }),
                    _ => {}
                }
            }
        }
        Value::Number(num) => {
            if let Some(f) = num.as_f64() {
                if let Some(min) = schema.minimum
                    && f < min
                {
                    issues.push(ValidationIssue {
                        path: path.to_owned(),
                        message: format!("number {f} is less than minimum {min}"),
                    });
                }
                if let Some(max) = schema.maximum
                    && f > max
                {
                    issues.push(ValidationIssue {
                        path: path.to_owned(),
                        message: format!("number {f} exceeds maximum {max}"),
                    });
                }
            }
        }
        Value::Array(items) => {
            if let Some(ref item_schema) = schema.items {
                for (idx, item) in items.iter().enumerate() {
                    let child_path = format!("{path}[{idx}]");
                    validate_inner(item, item_schema, root_schemas, &child_path, issues);
                }
            }
        }
        Value::Object(map) => {
            if let Some(ref required) = schema.required {
                for req_key in required {
                    if !map.contains_key(req_key) {
                        issues.push(ValidationIssue {
                            path: format!("{path}.{req_key}"),
                            message: format!("missing required property '{req_key}'"),
                        });
                    }
                }
            }
            if let Some(ref props) = schema.properties {
                for (key, val) in map {
                    let child_path = format!("{path}.{key}");
                    if let Some(prop_schema) = props.get(key) {
                        validate_inner(
                            val,
                            prop_schema,
                            root_schemas,
                            &child_path,
                            issues,
                        );
                    } else if schema.additional_properties == Some(false) {
                        issues.push(ValidationIssue {
                            path: child_path,
                            message: format!("unexpected additional property '{key}'"),
                        });
                    }
                }
            }
        }
        _ => {}
    }
}

pub fn validate_json_against_schema(
    value: &Value,
    schema: &JsonSchema,
    root_schemas: &BTreeMap<String, JsonSchema>,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    validate_inner(value, schema, root_schemas, "$", &mut issues);
    issues
}

pub fn verify_rpc_request(
    doc: &OpenApiDocument,
    method: &str,
    params: &Value,
) -> Result<()> {
    let schema_name = format!("{method}_Params");
    let schema = doc.components.schemas.get(&schema_name).ok_or_else(|| {
        Error::new(
            format!("OpenAPI schema not found for RPC request '{method}'"),
            ErrorType::BadRequest,
        )
    })?;
    let issues = validate_json_against_schema(params, schema, &doc.components.schemas);
    if issues.is_empty() {
        Ok(())
    } else {
        let summary = issues
            .iter()
            .map(|i| format!("{}: {}", i.path, i.message))
            .collect::<Vec<_>>()
            .join("; ");
        Err(Error::new(
            format!("OpenAPI request validation failed for '{method}': {summary}"),
            ErrorType::BadRequest,
        )
        .into())
    }
}

pub fn verify_rpc_response(
    doc: &OpenApiDocument,
    method: &str,
    result: &Value,
) -> Result<()> {
    let schema_name = format!("{method}_Result");
    let schema = doc.components.schemas.get(&schema_name).ok_or_else(|| {
        Error::new(
            format!("OpenAPI schema not found for RPC response '{method}'"),
            ErrorType::BadRequest,
        )
    })?;
    let issues = validate_json_against_schema(result, schema, &doc.components.schemas);
    if issues.is_empty() {
        Ok(())
    } else {
        let summary = issues
            .iter()
            .map(|i| format!("{}: {}", i.path, i.message))
            .collect::<Vec<_>>()
            .join("; ");
        Err(Error::new(
            format!("OpenAPI response validation failed for '{method}': {summary}"),
            ErrorType::BadRequest,
        )
        .into())
    }
}

pub fn verify_openapi_document(doc: &OpenApiDocument) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    if !doc.openapi.starts_with("3.") {
        issues.push(ValidationIssue {
            path: "$.openapi".into(),
            message: format!("unsupported OpenAPI version '{}'", doc.openapi),
        });
    }
    if doc.info.title.trim().is_empty() {
        issues.push(ValidationIssue {
            path: "$.info.title".into(),
            message: "OpenAPI info.title must not be empty".into(),
        });
    }
    if doc.paths.is_empty() {
        issues.push(ValidationIssue {
            path: "$.paths".into(),
            message: "OpenAPI document must define at least one path".into(),
        });
    }
    for (path, item) in &doc.paths {
        if !path.starts_with('/') {
            issues.push(ValidationIssue {
                path: format!("$.paths.{path}"),
                message: "OpenAPI path must start with '/'".into(),
            });
        }
        if !item.post.responses.contains_key("200") {
            issues.push(ValidationIssue {
                path: format!("$.paths.{path}.post.responses"),
                message: "operation must define a 200 response".into(),
            });
        }
        for media in item.post.request_body.content.values() {
            check_refs(&media.schema, &doc.components.schemas, path, &mut issues);
        }
        for resp in item.post.responses.values() {
            for media in resp.content.values() {
                check_refs(&media.schema, &doc.components.schemas, path, &mut issues);
            }
        }
    }
    issues
}

fn check_refs(
    schema: &JsonSchema,
    root_schemas: &BTreeMap<String, JsonSchema>,
    path: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    if let Some(ref ref_path) = schema.ref_path
        && resolve_ref(ref_path, root_schemas).is_none()
    {
        issues.push(ValidationIssue {
            path: path.to_owned(),
            message: format!("dangling $ref '{ref_path}'"),
        });
    }
    if let Some(ref props) = schema.properties {
        for prop in props.values() {
            check_refs(prop, root_schemas, path, issues);
        }
    }
    if let Some(ref item) = schema.items {
        check_refs(item, root_schemas, path, issues);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::openapi::build_deepwell_openapi_document;
    use serde_json::json;

    #[test]
    fn deepwell_openapi_document_self_verifies() {
        let doc = build_deepwell_openapi_document();
        let issues = verify_openapi_document(&doc);
        assert!(issues.is_empty(), "OpenAPI self-check issues: {issues:?}");
        assert_eq!(doc.openapi, "3.1.0");
        assert!(doc.paths.contains_key("/rpc/wikigrep_search"));
        assert!(doc.paths.contains_key("/rpc/openapi_spec"));
    }

    #[test]
    fn verifies_valid_and_rejects_invalid_rpc_payloads() {
        let doc = build_deepwell_openapi_document();

        let valid_req = json!({
            "site_id": 1,
            "pattern": "SCP-173",
            "mode": "literal",
            "case_sensitive": true
        });
        verify_rpc_request(&doc, "wikigrep_search", &valid_req)
            .expect("valid request should pass");

        let bad_req = json!({
            "site_id": 1,
            "pattern": "",
            "mode": "bogus",
            "unexpected_field": 123
        });
        assert!(verify_rpc_request(&doc, "wikigrep_search", &bad_req).is_err());

        let valid_resp = json!({
            "pattern": "SCP-173",
            "pages_scanned": 10,
            "pages_matched": 2,
            "total_matches": 4,
            "truncated": false,
            "results": []
        });
        verify_rpc_response(&doc, "wikigrep_search", &valid_resp)
            .expect("valid response should pass");

        let bad_resp = json!({
            "pattern": "SCP-173"
        });
        assert!(verify_rpc_response(&doc, "wikigrep_search", &bad_resp).is_err());
    }
}
