/*
 * endpoints/ftml.rs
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
use crate::services::render::{
    MarkdownFlavor, MarkdownRenderOptions, ParseWarning, ReverseRenderOptions,
    SourceMapOptions, collect_parse_warnings, ftml_json_schema, ftml_standard_css,
    render_html_with_source_map, render_whitespace, render_wikitext_to_markdown,
    reverse_render_forum_html,
};
use ftml::Utf16IndexMap;
use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};
use serde_json::Value as JsonValue;
use std::borrow::Cow;

fn default_page_info() -> PageInfo<'static> {
    PageInfo {
        page: Cow::Borrowed("preview"),
        category: None,
        site: Cow::Borrowed("default"),
        title: Cow::Borrowed("Preview"),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    }
}

#[derive(Deserialize, Debug, Clone)]
struct FtmlParseWarningsInput {
    wikitext: String,
    #[serde(default)]
    mode: Option<WikitextMode>,
    #[serde(default)]
    layout: Option<Layout>,
    #[serde(default)]
    utf16_indices: Option<bool>,
}

#[derive(Deserialize, Debug, Clone)]
struct FtmlRenderSourceMapInput {
    wikitext: String,
    #[serde(default)]
    mode: Option<WikitextMode>,
    #[serde(default)]
    layout: Option<Layout>,
    #[serde(default)]
    utf16_columns: bool,
}

#[derive(Deserialize, Debug, Clone)]
struct FtmlReverseRenderInput {
    html: String,
    #[serde(default)]
    strict: bool,
}

#[derive(Deserialize, Debug, Clone)]
struct FtmlRenderMarkdownInput {
    wikitext: String,
    #[serde(default)]
    flavor: MarkdownFlavor,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    mode: Option<WikitextMode>,
    #[serde(default)]
    layout: Option<Layout>,
}

pub async fn ftml_standard_css_endpoint(
    _ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<String> {
    Ok(ftml_standard_css().to_owned())
}

pub async fn ftml_parse_warnings(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<ParseWarning>> {
    let input: FtmlParseWarningsInput = parse!(params);
    let mode = input.mode.unwrap_or(WikitextMode::Page);
    let layout = input.layout.unwrap_or(Layout::Wikijump);
    let settings = WikitextSettings::from_mode(mode, layout);
    let page_info = default_page_info();
    let tokens = ftml::tokenize(&input.wikitext);
    let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    let mut warnings = collect_parse_warnings(&input.wikitext, &errors);
    if input.utf16_indices == Some(true) {
        let utf16_map = Utf16IndexMap::new(&input.wikitext);
        for warning in &mut warnings {
            warning.range = warning.range.to_utf16_indices(&utf16_map);
        }
    }
    Ok(warnings)
}

pub async fn ftml_render_whitespace(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let wikitext: String = parse_one!(params, Text);
    Ok(render_whitespace(&wikitext))
}

pub async fn ftml_json_schema_endpoint(
    _ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<JsonValue> {
    Ok(ftml_json_schema())
}

pub async fn ftml_render_markdown(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let input: FtmlRenderMarkdownInput = parse!(params);
    let mode = input.mode.unwrap_or(WikitextMode::Page);
    let layout = input.layout.unwrap_or(Layout::Wikijump);
    let settings = WikitextSettings::from_mode(mode, layout);
    let page_info = default_page_info();
    let mut options = MarkdownRenderOptions::new(input.flavor);
    if let Some(base_url) = input.base_url {
        options = options.with_base_url(base_url);
    }
    Ok(render_wikitext_to_markdown(
        &input.wikitext,
        &page_info,
        &settings,
        &options,
    ))
}

pub async fn ftml_render_html_with_source_map(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let input: FtmlRenderSourceMapInput = parse!(params);
    let mode = input.mode.unwrap_or(WikitextMode::Page);
    let layout = input.layout.unwrap_or(Layout::Wikijump);
    let settings = WikitextSettings::from_mode(mode, layout);
    let page_info = default_page_info();
    Ok(render_html_with_source_map(
        &input.wikitext,
        &page_info,
        &settings,
        SourceMapOptions {
            enable_utf16_columns: input.utf16_columns,
        },
    ))
}

pub async fn ftml_reverse_render_html(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let input: FtmlReverseRenderInput = parse!(params);
    Ok(reverse_render_forum_html(
        &input.html,
        ReverseRenderOptions {
            strict: input.strict,
        },
    )
    .map_err(|err| Error::new(err.to_string(), ErrorType::Render))?)
}
