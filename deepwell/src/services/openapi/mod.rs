/*
 * services/openapi/mod.rs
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

//! OpenAPI 3.1.0 specification conversion and input/output JSON Schema verification.

mod schema;
mod validator;

pub use self::schema::{
    JsonSchema, OpenApiComponents, OpenApiDocument, OpenApiInfo, OpenApiMediaType,
    OpenApiOperation, OpenApiPathItem, OpenApiRequestBody, OpenApiResponse,
    OpenApiServer, RpcMethodDescriptor, build_deepwell_openapi_document,
    convert_rpc_methods_to_openapi, deepwell_core_rpc_descriptors,
};
pub use self::validator::{
    ValidationIssue, validate_json_against_schema, verify_openapi_document,
    verify_rpc_request, verify_rpc_response,
};
