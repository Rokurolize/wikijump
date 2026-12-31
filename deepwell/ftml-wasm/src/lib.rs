/*
 * deepwell-ftml-wasm
 *
 * Isolated WebAssembly subcrate for FTML parsing and HTML rendering so the
 * core library crate stays strictly an rlib without cdylib/dylib conflicts.
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::preproc::preprocess;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::{WikitextMode, WikitextSettings};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WasmRenderRequest {
    pub wikitext: String,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WasmRenderResponse {
    pub html: String,
    pub error_count: usize,
    pub errors: Vec<String>,
}

pub fn ftml_wasm_crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn render_wikitext_wasm(request: &WasmRenderRequest) -> WasmRenderResponse {
    let mut text = request.wikitext.clone();
    preprocess(&mut text);

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let page_info = PageInfo {
        page: Cow::Borrowed(request.page.as_deref().unwrap_or("preview")),
        category: None,
        site: Cow::Borrowed(request.site.as_deref().unwrap_or("default")),
        title: Cow::Borrowed(request.title.as_deref().unwrap_or("Preview")),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed(request.language.as_deref().unwrap_or("en")),
    };

    let tokens = ftml::tokenize(&text);
    let (tree, parse_errors) = ftml::parse_owned(tokens, &page_info, &settings).into();
    let errors: Vec<String> = parse_errors.iter().map(|err| format!("{err:?}")).collect();
    let rendered = HtmlRender.render(&tree, &page_info, &settings);

    WasmRenderResponse {
        html: rendered.body,
        error_count: errors.len(),
        errors,
    }
}

pub fn render_wikitext_json(request_json: &str) -> Result<String, serde_json::Error> {
    let request: WasmRenderRequest = serde_json::from_str(request_json)?;
    let response = render_wikitext_wasm(&request);
    serde_json::to_string(&response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_basic_wikitext_through_subcrate() {
        let req = WasmRenderRequest {
            wikitext: "**Hello** //world//".to_owned(),
            page: Some("start".to_owned()),
            site: Some("scp-wiki".to_owned()),
            title: Some("Start".to_owned()),
            language: Some("en".to_owned()),
        };
        let res = render_wikitext_wasm(&req);
        assert!(res.html.contains("<strong>Hello</strong>"));
        assert!(res.html.contains("<em>world</em>"));
        assert_eq!(res.error_count, 0);
    }

    #[test]
    fn json_bridge_roundtrips() {
        let json_in = r#"{"wikitext":"Hello from WASM"}"#;
        let json_out = render_wikitext_json(json_in).expect("valid json");
        let parsed: WasmRenderResponse =
            serde_json::from_str(&json_out).expect("valid response json");
        assert!(parsed.html.contains("Hello from WASM"));
        assert!(!ftml_wasm_crate_version().is_empty());
    }
}
