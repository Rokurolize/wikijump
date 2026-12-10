/*
 * endpoints/openapi.rs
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

use super::prelude::*;
use crate::services::openapi::{
    OpenApiDocument, build_deepwell_openapi_document, verify_rpc_request,
};
use serde_json::Value;

#[derive(Deserialize, Debug, Clone)]
struct OpenApiVerifyRequestInput {
    method: String,
    params: Value,
}

#[derive(Serialize, Debug, Clone)]
pub struct OpenApiVerifyOutput {
    pub valid: bool,
}

pub async fn openapi_spec(
    _ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<OpenApiDocument> {
    Ok(build_deepwell_openapi_document())
}

pub async fn openapi_verify_request(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<OpenApiVerifyOutput> {
    let input: OpenApiVerifyRequestInput = parse!(params);
    let doc = build_deepwell_openapi_document();
    verify_rpc_request(&doc, &input.method, &input.params)?;
    Ok(OpenApiVerifyOutput { valid: true })
}
