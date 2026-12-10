/*
 * services/openapi/schema.rs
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

use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct JsonSchema {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub schema_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<BTreeMap<String, JsonSchema>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
    #[serde(
        rename = "additionalProperties",
        skip_serializing_if = "Option::is_none"
    )]
    pub additional_properties: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<JsonSchema>>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_values: Option<Vec<Value>>,
    #[serde(rename = "minLength", skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(rename = "maxLength", skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub ref_path: Option<String>,
    #[serde(rename = "oneOf", skip_serializing_if = "Option::is_none")]
    pub one_of: Option<Vec<JsonSchema>>,
    #[serde(rename = "anyOf", skip_serializing_if = "Option::is_none")]
    pub any_of: Option<Vec<JsonSchema>>,
}

impl JsonSchema {
    pub fn string() -> Self {
        Self {
            schema_type: Some("string".into()),
            ..Default::default()
        }
    }

    pub fn integer() -> Self {
        Self {
            schema_type: Some("integer".into()),
            ..Default::default()
        }
    }

    pub fn boolean() -> Self {
        Self {
            schema_type: Some("boolean".into()),
            ..Default::default()
        }
    }

    pub fn array(item: JsonSchema) -> Self {
        Self {
            schema_type: Some("array".into()),
            items: Some(Box::new(item)),
            ..Default::default()
        }
    }

    pub fn object(
        properties: BTreeMap<String, JsonSchema>,
        required: Vec<String>,
        additional_properties: bool,
    ) -> Self {
        Self {
            schema_type: Some("object".into()),
            properties: Some(properties),
            required: if required.is_empty() {
                None
            } else {
                Some(required)
            },
            additional_properties: Some(additional_properties),
            ..Default::default()
        }
    }

    pub fn reference(name: &str) -> Self {
        Self {
            ref_path: Some(format!("#/components/schemas/{name}")),
            ..Default::default()
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RpcMethodDescriptor {
    pub name: String,
    pub tag: String,
    pub summary: String,
    pub description: String,
    pub params_schema: JsonSchema,
    pub result_schema: JsonSchema,
    pub requires_auth: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiInfo {
    pub title: String,
    pub version: String,
    pub description: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiServer {
    pub url: String,
    pub description: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiMediaType {
    pub schema: JsonSchema,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiRequestBody {
    pub required: bool,
    pub content: BTreeMap<String, OpenApiMediaType>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiResponse {
    pub description: String,
    pub content: BTreeMap<String, OpenApiMediaType>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiOperation {
    #[serde(rename = "operationId")]
    pub operation_id: String,
    pub tags: Vec<String>,
    pub summary: String,
    pub description: String,
    #[serde(rename = "requestBody")]
    pub request_body: OpenApiRequestBody,
    pub responses: BTreeMap<String, OpenApiResponse>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiPathItem {
    pub post: OpenApiOperation,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct OpenApiComponents {
    pub schemas: BTreeMap<String, JsonSchema>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OpenApiDocument {
    pub openapi: String,
    pub info: OpenApiInfo,
    pub servers: Vec<OpenApiServer>,
    pub paths: BTreeMap<String, OpenApiPathItem>,
    pub components: OpenApiComponents,
}

pub fn convert_rpc_methods_to_openapi(
    title: &str,
    version: &str,
    methods: &[RpcMethodDescriptor],
) -> OpenApiDocument {
    let mut schemas = BTreeMap::new();
    schemas.insert(
        "JsonRpcError".into(),
        JsonSchema::object(
            BTreeMap::from([
                ("code".into(), JsonSchema::integer()),
                ("message".into(), JsonSchema::string()),
            ]),
            vec!["code".into(), "message".into()],
            true,
        ),
    );

    let mut paths = BTreeMap::new();
    for method in methods {
        let params_name = format!("{}_Params", method.name);
        let result_name = format!("{}_Result", method.name);
        schemas.insert(params_name.clone(), method.params_schema.clone());
        schemas.insert(result_name.clone(), method.result_schema.clone());

        let request_envelope = JsonSchema::object(
            BTreeMap::from([
                (
                    "jsonrpc".into(),
                    JsonSchema {
                        schema_type: Some("string".into()),
                        enum_values: Some(vec![Value::String("2.0".into())]),
                        ..Default::default()
                    },
                ),
                (
                    "method".into(),
                    JsonSchema {
                        schema_type: Some("string".into()),
                        enum_values: Some(vec![Value::String(method.name.clone())]),
                        ..Default::default()
                    },
                ),
                ("params".into(), JsonSchema::reference(&params_name)),
                ("id".into(), JsonSchema::integer()),
            ]),
            vec!["jsonrpc".into(), "method".into(), "id".into()],
            false,
        );

        let response_envelope = JsonSchema::object(
            BTreeMap::from([
                (
                    "jsonrpc".into(),
                    JsonSchema {
                        schema_type: Some("string".into()),
                        enum_values: Some(vec![Value::String("2.0".into())]),
                        ..Default::default()
                    },
                ),
                ("result".into(), JsonSchema::reference(&result_name)),
                ("id".into(), JsonSchema::integer()),
            ]),
            vec!["jsonrpc".into(), "result".into(), "id".into()],
            false,
        );

        let error_envelope = JsonSchema::object(
            BTreeMap::from([
                ("jsonrpc".into(), JsonSchema::string()),
                ("error".into(), JsonSchema::reference("JsonRpcError")),
                ("id".into(), JsonSchema::integer()),
            ]),
            vec!["jsonrpc".into(), "error".into(), "id".into()],
            false,
        );

        let operation = OpenApiOperation {
            operation_id: method.name.clone(),
            tags: vec![method.tag.clone()],
            summary: method.summary.clone(),
            description: method.description.clone(),
            request_body: OpenApiRequestBody {
                required: true,
                content: BTreeMap::from([(
                    "application/json".into(),
                    OpenApiMediaType {
                        schema: request_envelope,
                    },
                )]),
            },
            responses: BTreeMap::from([
                (
                    "200".into(),
                    OpenApiResponse {
                        description: "Successful JSON-RPC response".into(),
                        content: BTreeMap::from([(
                            "application/json".into(),
                            OpenApiMediaType {
                                schema: response_envelope,
                            },
                        )]),
                    },
                ),
                (
                    "400".into(),
                    OpenApiResponse {
                        description: "JSON-RPC error response".into(),
                        content: BTreeMap::from([(
                            "application/json".into(),
                            OpenApiMediaType {
                                schema: error_envelope,
                            },
                        )]),
                    },
                ),
            ]),
        };

        paths.insert(
            format!("/rpc/{}", method.name),
            OpenApiPathItem { post: operation },
        );
    }

    OpenApiDocument {
        openapi: "3.1.0".into(),
        info: OpenApiInfo {
            title: title.into(),
            version: version.into(),
            description: "DEEPWELL JSON-RPC API converted to OpenAPI 3.1.0 with input/output JSON Schema verification.".into(),
        },
        servers: vec![OpenApiServer {
            url: "/".into(),
            description: "DEEPWELL JSON-RPC server".into(),
        }],
        paths,
        components: OpenApiComponents { schemas },
    }
}

pub fn deepwell_core_rpc_descriptors() -> Vec<RpcMethodDescriptor> {
    vec![
        RpcMethodDescriptor {
            name: "wikigrep_search".into(),
            tag: "search".into(),
            summary: "Search page sources across a site".into(),
            description: "Runs a literal or regex wikigrep search across latest page revisions in a site.".into(),
            params_schema: JsonSchema::object(
                BTreeMap::from([
                    ("site_id".into(), JsonSchema::integer()),
                    (
                        "pattern".into(),
                        JsonSchema {
                            schema_type: Some("string".into()),
                            min_length: Some(1),
                            max_length: Some(512),
                            ..Default::default()
                        },
                    ),
                    (
                        "mode".into(),
                        JsonSchema {
                            schema_type: Some("string".into()),
                            enum_values: Some(vec![
                                Value::String("literal".into()),
                                Value::String("regex".into()),
                            ]),
                            ..Default::default()
                        },
                    ),
                    ("case_sensitive".into(), JsonSchema::boolean()),
                    ("categories".into(), JsonSchema::array(JsonSchema::string())),
                    ("tags".into(), JsonSchema::array(JsonSchema::string())),
                    ("include_hidden_categories".into(), JsonSchema::boolean()),
                    ("context_lines".into(), JsonSchema::integer()),
                    ("max_pages".into(), JsonSchema::integer()),
                    ("max_matches_per_page".into(), JsonSchema::integer()),
                ]),
                vec!["site_id".into(), "pattern".into()],
                false,
            ),
            result_schema: JsonSchema::object(
                BTreeMap::from([
                    ("pattern".into(), JsonSchema::string()),
                    ("pages_scanned".into(), JsonSchema::integer()),
                    ("pages_matched".into(), JsonSchema::integer()),
                    ("total_matches".into(), JsonSchema::integer()),
                    ("truncated".into(), JsonSchema::boolean()),
                    ("results".into(), JsonSchema::array(JsonSchema::default())),
                ]),
                vec![
                    "pattern".into(),
                    "pages_scanned".into(),
                    "pages_matched".into(),
                    "total_matches".into(),
                    "results".into(),
                ],
                true,
            ),
            requires_auth: false,
        },
        RpcMethodDescriptor {
            name: "collab_edit_join".into(),
            tag: "collaborative_edit".into(),
            summary: "Join or open a collaborative editing session".into(),
            description: "Creates or joins a live OT collaborative editing session for a page draft.".into(),
            params_schema: JsonSchema::object(
                BTreeMap::from([
                    ("site_id".into(), JsonSchema::integer()),
                    ("page_id".into(), JsonSchema::integer()),
                    ("slug".into(), JsonSchema::string()),
                    ("initial_document".into(), JsonSchema::string()),
                    ("display_name".into(), JsonSchema::string()),
                ]),
                vec!["site_id".into(), "slug".into(), "initial_document".into()],
                true,
            ),
            result_schema: JsonSchema::object(
                BTreeMap::from([
                    ("session_id".into(), JsonSchema::string()),
                    ("revision".into(), JsonSchema::integer()),
                    ("document".into(), JsonSchema::string()),
                    ("participants".into(), JsonSchema::array(JsonSchema::default())),
                ]),
                vec!["session_id".into(), "revision".into(), "document".into()],
                true,
            ),
            requires_auth: true,
        },
        RpcMethodDescriptor {
            name: "import_wikidot_admin_bridge".into(),
            tag: "import".into(),
            summary: "Import Wikidot administrative settings and bans".into(),
            description: "One-time administrative bridge importing Wikidot admin panel settings and ban records into Wikijump.".into(),
            params_schema: JsonSchema::object(
                BTreeMap::from([
                    ("site_id".into(), JsonSchema::integer()),
                    ("dry_run".into(), JsonSchema::boolean()),
                    ("settings".into(), JsonSchema::default()),
                    ("bans".into(), JsonSchema::array(JsonSchema::default())),
                ]),
                vec!["site_id".into()],
                true,
            ),
            result_schema: JsonSchema::object(
                BTreeMap::from([
                    ("site_id".into(), JsonSchema::integer()),
                    ("dry_run".into(), JsonSchema::boolean()),
                    ("settings_applied".into(), JsonSchema::boolean()),
                    ("bans_imported".into(), JsonSchema::integer()),
                    ("bans_skipped".into(), JsonSchema::integer()),
                ]),
                vec![
                    "site_id".into(),
                    "dry_run".into(),
                    "settings_applied".into(),
                    "bans_imported".into(),
                ],
                true,
            ),
            requires_auth: true,
        },
        RpcMethodDescriptor {
            name: "openapi_spec".into(),
            tag: "meta".into(),
            summary: "Retrieve DEEPWELL OpenAPI 3.1.0 document".into(),
            description: "Returns the generated OpenAPI 3.1.0 specification covering DEEPWELL RPC endpoints.".into(),
            params_schema: JsonSchema::object(BTreeMap::new(), vec![], true),
            result_schema: JsonSchema::object(
                BTreeMap::from([
                    ("openapi".into(), JsonSchema::string()),
                    ("info".into(), JsonSchema::default()),
                    ("paths".into(), JsonSchema::default()),
                    ("components".into(), JsonSchema::default()),
                ]),
                vec!["openapi".into(), "info".into(), "paths".into()],
                true,
            ),
            requires_auth: false,
        },
    ]
}

pub fn build_deepwell_openapi_document() -> OpenApiDocument {
    convert_rpc_methods_to_openapi(
        "DEEPWELL API",
        env!("CARGO_PKG_VERSION"),
        &deepwell_core_rpc_descriptors(),
    )
}
