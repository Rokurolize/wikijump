/*
 * services/render/component_system.rs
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

use super::literal_regions::LiteralRegionIndex;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub(crate) const MAX_COMPONENT_DEPTH: usize = 16;
const MAX_FOREACH_ITEMS: usize = 256;

static DEFINE_COMPONENT_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[define-component[ \t]+(?P<head>[^\r\n\]]+)\]\](?P<body>.*?)\[\[/define-component\]\]"#,
    )
    .expect("define-component regex is valid")
});

static PARAM_DECL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[param[ \t]+(?P<args>[^\r\n\]]+)\]\]")
        .expect("param declaration regex is valid")
});

static ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?P<key>[a-z_][a-z0-9_-]*)\s*=\s*(?:"(?P<dq>[^"]*)"|'(?P<sq>[^']*)'|(?P<bare>[^\s\]|]+))"#,
    )
    .expect("attribute regex is valid")
});

static COMPONENT_OPEN_PREFIX_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[component[ \t]+")
        .expect("component invocation prefix regex is valid")
});

static COMPONENT_CLOSE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[/component\]\]").expect("component close regex is valid")
});

static SLOT_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[slot[ \t]+(?P<name>[a-z_][a-z0-9_-]*)[ \t]*\]\](?P<body>.*?)\[\[/slot\]\]"#,
    )
    .expect("slot block regex is valid")
});

static SLOT_OUTLET_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[slot(?P<head>(?:[ \t]+[^\r\n\]/]+)?)[ \t]*\]\](?P<fallback>.*?)\[\[/slot\]\]"#,
    )
    .expect("slot outlet block regex is valid")
});

static SLOT_OUTLET_VOID_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\[\[slot(?P<head>(?:[ \t]+[^\r\n\]/]+)?)[ \t]*/?\]\]"#)
        .expect("slot outlet void regex is valid")
});

static FOREACH_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?P<open>\[\[foreach[ \t]+(?P<item>[a-z_][a-z0-9_-]*)[ \t]+in[ \t]+(?P<list>[a-z_][a-z0-9_-]*)[ \t]*\]\])|(?P<close>\[\[/foreach\]\])",
    )
    .expect("foreach token regex is valid")
});

static PARAM_REF_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{\$(?P<name>[a-zA-Z_][a-zA-Z0-9_-]*)\}\}")
        .expect("component parameter reference regex is valid")
});

/// Supported parameter types in the typed wikitext component system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComponentParamType {
    String,
    Int,
    Float,
    Bool,
    Wikitext,
    List,
    Enum(Vec<String>),
}

impl ComponentParamType {
    pub fn parse(spec: &str) -> Option<Self> {
        let trimmed = spec.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "string" | "str" | "text" => Some(Self::String),
            "int" | "integer" => Some(Self::Int),
            "float" | "number" => Some(Self::Float),
            "bool" | "boolean" => Some(Self::Bool),
            "wikitext" | "markup" | "slot" => Some(Self::Wikitext),
            "list" | "array" => Some(Self::List),
            _ => {
                let inner = trimmed
                    .strip_prefix("enum(")
                    .or_else(|| trimmed.strip_prefix("ENUM("))
                    .and_then(|rest| rest.strip_suffix(')'))?;
                let variants: Vec<String> = inner
                    .split([',', '|'])
                    .map(|v| v.trim().to_owned())
                    .filter(|v| !v.is_empty())
                    .collect();
                (!variants.is_empty()).then_some(Self::Enum(variants))
            }
        }
    }
}

/// A typed parameter declaration inside a component definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentParamSpec {
    pub name: String,
    pub param_type: ComponentParamType,
    pub default: Option<String>,
    pub required: bool,
}

/// A parsed component definition (either inline via `[[define-component]]` or
/// loaded from a component page).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentDefinition {
    pub name: String,
    pub params: Vec<ComponentParamSpec>,
    pub body: String,
}

/// Validated typed argument value bound during hygienic expansion.
#[derive(Clone, Debug, PartialEq)]
enum BoundValue {
    EscapedScalar(String),
    Wikitext(String),
    List(Vec<String>),
}

impl BoundValue {
    fn as_rendered_str(&self) -> String {
        match self {
            Self::EscapedScalar(s) | Self::Wikitext(s) => s.clone(),
            Self::List(items) => items.join(", "),
        }
    }
}

/// Parses a component page or body into parameter declarations and template body.
pub fn parse_component_definition(name: &str, raw_body: &str) -> ComponentDefinition {
    let mut params = Vec::new();
    let mut body = String::with_capacity(raw_body.len());
    let mut cursor = 0usize;

    for captures in PARAM_DECL_REGEX.captures_iter(raw_body) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        let args = captures.name("args").map_or("", |m| m.as_str());
        let attrs = parse_attributes(args);
        if let Some(param_name) = attrs.get("name").cloned().filter(|n| !n.is_empty()) {
            let param_type = attrs
                .get("type")
                .and_then(|t| ComponentParamType::parse(t))
                .unwrap_or(ComponentParamType::String);
            let default = attrs.get("default").cloned();
            let required = attrs.get("required").is_some_and(|v| {
                matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "1")
            });
            params.push(ComponentParamSpec {
                name: param_name,
                param_type,
                default,
                required,
            });
            body.push_str(&raw_body[cursor..full.start()]);
            cursor = full.end();
            // Trim a single trailing newline right after a `[[param ...]]` line.
            if raw_body[cursor..].starts_with("\r\n") {
                cursor += 2;
            } else if raw_body[cursor..].starts_with('\n') {
                cursor += 1;
            }
        }
    }
    body.push_str(&raw_body[cursor..]);

    ComponentDefinition {
        name: name.to_owned(),
        params,
        body,
    }
}

/// Collects external component page names referenced by `[[component ...]]`
/// invocations that are not defined inline via `[[define-component]]`.
pub(crate) fn collect_external_component_targets(wikitext: &str) -> BTreeSet<String> {
    let mut targets = BTreeSet::new();
    let lower = wikitext.to_ascii_lowercase();
    if !lower.contains("[[component ") && !lower.contains("[[component\t") {
        return targets;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
    let mut inline_names = BTreeSet::new();
    for captures in DEFINE_COMPONENT_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let attrs = parse_attributes(captures.name("head").map_or("", |m| m.as_str()));
        if let Some(name) = attrs.get("name") {
            inline_names.insert(name.to_ascii_lowercase());
        }
    }

    let mut search_from = 0usize;
    while let Some((open_start, open_end, head)) =
        find_component_open(wikitext, search_from)
    {
        search_from = open_end;
        if literal_regions.contains(open_start) {
            continue;
        }
        let (target, _) = parse_component_invocation_head(head);
        if !target.is_empty() && !inline_names.contains(&target.to_ascii_lowercase()) {
            targets.insert(target);
        }
    }
    targets
}

pub(crate) fn wikitext_has_components(wikitext: &str) -> bool {
    let lower = wikitext.to_ascii_lowercase();
    lower.contains("[[define-component")
        || lower.contains("[[component ")
        || lower.contains("[[component\t")
}

/// Expands inline `[[define-component]]` definitions and `[[component ...]]`
/// invocations with typed parameters, defaults, safe wikitext slots, hygienic
/// scoping, `[[foreach]]` iteration, and recursion/depth safeguards.
pub(crate) fn expand_wikitext_components(
    wikitext: &mut String,
    external_lookup: &dyn Fn(&str) -> Option<String>,
) {
    if !wikitext_has_components(wikitext) {
        return;
    }

    let mut registry: BTreeMap<String, ComponentDefinition> = BTreeMap::new();
    let stripped = extract_inline_definitions(wikitext, &mut registry);
    let mut call_stack: Vec<String> = Vec::new();
    let expanded =
        expand_component_calls(&stripped, &registry, external_lookup, &mut call_stack, 0);
    *wikitext = expanded;
}

fn extract_inline_definitions(
    source: &str,
    registry: &mut BTreeMap<String, ComponentDefinition>,
) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;

    for captures in DEFINE_COMPONENT_REGEX.captures_iter(source) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if literal_regions.contains(full.start()) {
            continue;
        }
        let head = captures.name("head").map_or("", |m| m.as_str());
        let body = captures.name("body").map_or("", |m| m.as_str());
        let attrs = parse_attributes(head);
        let name = attrs
            .get("name")
            .cloned()
            .unwrap_or_else(|| head.trim().to_owned());
        if !name.is_empty() {
            let def = parse_component_definition(&name, body.trim_matches('\n'));
            registry.insert(name.to_ascii_lowercase(), def);
            out.push_str(&source[cursor..full.start()]);
            cursor = full.end();
            if source[cursor..].starts_with("\r\n") {
                cursor += 2;
            } else if source[cursor..].starts_with('\n') {
                cursor += 1;
            }
        }
    }
    out.push_str(&source[cursor..]);
    out
}

fn expand_component_calls(
    source: &str,
    registry: &BTreeMap<String, ComponentDefinition>,
    external_lookup: &dyn Fn(&str) -> Option<String>,
    call_stack: &mut Vec<String>,
    depth: usize,
) -> String {
    if !source.to_ascii_lowercase().contains("[[component") {
        return source.to_owned();
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut search_from = 0usize;

    while let Some((open_start, open_end, head)) =
        find_component_open(source, search_from)
    {
        search_from = open_end;
        if open_start < cursor || literal_regions.contains(open_start) {
            continue;
        }

        let is_self_closing = head.trim_end().ends_with('/');
        let clean_head = head.trim_end().trim_end_matches('/').trim_end();
        let (target_name, mut provided_args) =
            parse_component_invocation_head(clean_head);
        if target_name.is_empty() {
            continue;
        }

        // Check if this is a block-form `[[component ...]]...[[/component]]` invocation.
        let (invocation_end, slots) = if !is_self_closing
            && let Some((body_slice, close_end)) =
                find_matching_component_close(source, open_end, &literal_regions)
        {
            let mut slots = BTreeMap::new();
            let mut unnamed_body = String::new();
            let mut slot_cursor = 0usize;
            for slot_cap in SLOT_BLOCK_REGEX.captures_iter(body_slice) {
                let Some(slot_full) = slot_cap.get(0) else {
                    continue;
                };
                unnamed_body.push_str(&body_slice[slot_cursor..slot_full.start()]);
                let slot_name = slot_cap
                    .name("name")
                    .map_or("", |m| m.as_str())
                    .to_ascii_lowercase();
                let slot_body = slot_cap
                    .name("body")
                    .map_or("", |m| m.as_str())
                    .trim()
                    .to_owned();
                slots.insert(slot_name, slot_body);
                slot_cursor = slot_full.end();
            }
            unnamed_body.push_str(&body_slice[slot_cursor..]);
            let unnamed_trimmed = unnamed_body.trim();
            if !unnamed_trimmed.is_empty() {
                slots
                    .entry("default".to_owned())
                    .or_insert_with(|| unnamed_trimmed.to_owned());
                slots
                    .entry("body".to_owned())
                    .or_insert_with(|| unnamed_trimmed.to_owned());
                slots
                    .entry("content".to_owned())
                    .or_insert_with(|| unnamed_trimmed.to_owned());
            }
            (close_end, slots)
        } else {
            (open_end, BTreeMap::new())
        };

        for (slot_name, slot_value) in &slots {
            provided_args.insert(slot_name.clone(), slot_value.clone());
        }

        output.push_str(&source[cursor..open_start]);
        let rendered = render_component_invocation(
            &target_name,
            &provided_args,
            &slots,
            registry,
            external_lookup,
            call_stack,
            depth,
        );
        output.push_str(&rendered);
        cursor = invocation_end;
        search_from = invocation_end;
    }

    output.push_str(&source[cursor..]);
    output
}

fn find_matching_component_close<'a>(
    source: &'a str,
    after_open: usize,
    literal_regions: &LiteralRegionIndex,
) -> Option<(&'a str, usize)> {
    // Only treat as block-form if a matching `[[/component]]` exists at depth 0
    // before the end of the source.
    let mut depth = 1usize;
    let mut pos = after_open;
    while pos < source.len() {
        let next_open = find_component_open(source, pos)
            .filter(|(start, _, _)| !literal_regions.contains(*start));
        let next_close = COMPONENT_CLOSE_REGEX
            .find_at(source, pos)
            .filter(|m| !literal_regions.contains(m.start()));

        match (next_open, next_close) {
            (_, None) => return None,
            (Some((o_start, o_end, _)), Some(c)) if o_start < c.start() => {
                // Nested component could be inline or block; only increment if
                // another close exists later.
                depth += 1;
                pos = o_end;
            }
            (_, Some(c)) => {
                depth -= 1;
                if depth == 0 {
                    return Some((&source[after_open..c.start()], c.end()));
                }
                pos = c.end();
            }
        }
    }
    None
}

fn find_component_open(source: &str, start: usize) -> Option<(usize, usize, &str)> {
    let mut search_from = start;
    while let Some(prefix) = COMPONENT_OPEN_PREFIX_REGEX.find_at(source, search_from) {
        let head_start = prefix.end();
        let bytes = source.as_bytes();
        let mut i = head_start;
        let mut quote: Option<u8> = None;
        let mut found_end = None;

        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if b == b'"' || b == b'\'' {
                quote = Some(b);
                i += 1;
                continue;
            }
            if b == b']' && i + 1 < bytes.len() && bytes[i + 1] == b']' {
                found_end = Some(i);
                break;
            }
            i += 1;
        }

        let head_end = found_end?;
        let head = &source[head_start..head_end];
        if !head.is_empty() {
            return Some((prefix.start(), head_end + 2, head));
        }
        search_from = head_end + 2;
    }
    None
}

/// Renders a parsed [`ComponentDefinition`] directly with explicit arguments
/// and named/default slots (used by component-based `_template` composition
/// as well as `[[component]]` invocations).
pub fn render_component_definition(
    def: &ComponentDefinition,
    provided_args: &BTreeMap<String, String>,
    provided_slots: &BTreeMap<String, String>,
) -> String {
    let mut merged_args = provided_args.clone();
    for (slot_name, slot_value) in provided_slots {
        merged_args
            .entry(slot_name.to_ascii_lowercase())
            .or_insert_with(|| slot_value.clone());
    }
    let mut call_stack = Vec::new();
    render_parsed_component(
        def,
        &merged_args,
        provided_slots,
        &BTreeMap::new(),
        &|_| None,
        &mut call_stack,
        0,
    )
}

fn render_component_invocation(
    target_name: &str,
    provided_args: &BTreeMap<String, String>,
    provided_slots: &BTreeMap<String, String>,
    registry: &BTreeMap<String, ComponentDefinition>,
    external_lookup: &dyn Fn(&str) -> Option<String>,
    call_stack: &mut Vec<String>,
    depth: usize,
) -> String {
    if depth >= MAX_COMPONENT_DEPTH {
        return format!(
            "[[span class=\"error-inline\"]]Component depth limit exceeded: {target_name}[[/span]]"
        );
    }
    let key = target_name.to_ascii_lowercase();
    if call_stack.iter().any(|active| active == &key) {
        return format!(
            "[[span class=\"error-inline\"]]Recursive component call detected: {target_name}[[/span]]"
        );
    }

    let def = if let Some(inline_def) = registry.get(&key) {
        inline_def.clone()
    } else if let Some(external_src) = external_lookup(target_name) {
        parse_component_definition(target_name, &external_src)
    } else {
        return format!(
            "[[span class=\"error-inline\"]]Unknown component: {target_name}[[/span]]"
        );
    };

    render_parsed_component(
        &def,
        provided_args,
        provided_slots,
        registry,
        external_lookup,
        call_stack,
        depth,
    )
}

fn render_parsed_component(
    def: &ComponentDefinition,
    provided_args: &BTreeMap<String, String>,
    provided_slots: &BTreeMap<String, String>,
    registry: &BTreeMap<String, ComponentDefinition>,
    external_lookup: &dyn Fn(&str) -> Option<String>,
    call_stack: &mut Vec<String>,
    depth: usize,
) -> String {
    let target_name = &def.name;
    let key = target_name.to_ascii_lowercase();
    // Bind and type-check parameters hygienically into a fresh local scope.
    let mut scope: BTreeMap<String, BoundValue> = BTreeMap::new();
    for spec in &def.params {
        let param_key = spec.name.to_ascii_lowercase();
        let raw_val = provided_args
            .get(&param_key)
            .cloned()
            .or_else(|| spec.default.clone());
        let Some(raw) = raw_val else {
            if spec.required {
                return format!(
                    "[[span class=\"error-inline\"]]Component '{target_name}' missing required parameter '{}'[[/span]]",
                    spec.name
                );
            }
            let empty = match spec.param_type {
                ComponentParamType::List => BoundValue::List(Vec::new()),
                ComponentParamType::Wikitext => BoundValue::Wikitext(String::new()),
                _ => BoundValue::EscapedScalar(String::new()),
            };
            scope.insert(param_key, empty);
            continue;
        };

        match validate_and_bind(&spec.param_type, &raw) {
            Ok(bound) => {
                scope.insert(param_key, bound);
            }
            Err(reason) => {
                return format!(
                    "[[span class=\"error-inline\"]]Component '{target_name}' invalid parameter '{}': {reason}[[/span]]",
                    spec.name
                );
            }
        }
    }

    // Expose provided slots in scope as wikitext if not already explicitly declared.
    for (slot_name, slot_val) in provided_slots {
        scope
            .entry(slot_name.to_ascii_lowercase())
            .or_insert_with(|| BoundValue::Wikitext(slot_val.clone()));
    }

    // Expand `[[foreach]]`, declarative `[[slot]]` outlets, then `{{$param}}`.
    let after_loops = expand_foreach_blocks(&def.body, &scope);
    let after_slots = expand_slot_outlets(&after_loops, provided_slots);
    let after_vars = substitute_hygienic_params(&after_slots, &scope);

    call_stack.push(key);
    let expanded = expand_component_calls(
        &after_vars,
        registry,
        external_lookup,
        call_stack,
        depth + 1,
    );
    call_stack.pop();
    expanded
}

/// Expands Cogwork declarative slot outlets inside a component definition body:
/// - `[[slot]]` / `[[slot/]]` -> unnamed default slot
/// - `[[slot]]fallback[[/slot]]` -> unnamed default slot with fallback
/// - `[[slot header]]` / `[[slot name="header"]]` -> named slot
/// - `[[slot header]]fallback[[/slot]]` -> named slot with fallback
fn expand_slot_outlets(
    source: &str,
    provided_slots: &BTreeMap<String, String>,
) -> String {
    if !source.to_ascii_lowercase().contains("[[slot") {
        return source.to_owned();
    }
    let resolve_slot_name = |head: &str| -> String {
        let trimmed = head.trim();
        if trimmed.is_empty() {
            return "default".to_owned();
        }
        let attrs = parse_attributes(trimmed);
        if let Some(name) = attrs.get("name").filter(|n| !n.is_empty()) {
            return name.to_ascii_lowercase();
        }
        trimmed
            .split_whitespace()
            .next()
            .unwrap_or("default")
            .to_ascii_lowercase()
    };
    let lookup_slot = |name: &str| -> Option<&str> {
        if name == "default" {
            provided_slots
                .get("default")
                .or_else(|| provided_slots.get("body"))
                .or_else(|| provided_slots.get("content"))
                .map(String::as_str)
        } else {
            provided_slots.get(name).map(String::as_str)
        }
    };

    let after_blocks =
        SLOT_OUTLET_BLOCK_REGEX.replace_all(source, |caps: &regex::Captures<'_>| {
            let head = caps.name("head").map_or("", |m| m.as_str());
            let fallback = caps.name("fallback").map_or("", |m| m.as_str());
            let name = resolve_slot_name(head);
            lookup_slot(&name).unwrap_or(fallback).to_owned()
        });
    SLOT_OUTLET_VOID_REGEX
        .replace_all(&after_blocks, |caps: &regex::Captures<'_>| {
            let head = caps.name("head").map_or("", |m| m.as_str());
            let name = resolve_slot_name(head);
            lookup_slot(&name).unwrap_or("").to_owned()
        })
        .into_owned()
}

fn validate_and_bind(
    param_type: &ComponentParamType,
    raw: &str,
) -> Result<BoundValue, String> {
    match param_type {
        ComponentParamType::String => Ok(BoundValue::EscapedScalar(escape_scalar(raw))),
        ComponentParamType::Int => raw
            .trim()
            .parse::<i64>()
            .map(|n| BoundValue::EscapedScalar(n.to_string()))
            .map_err(|_| format!("expected integer, got '{raw}'")),
        ComponentParamType::Float => raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| BoundValue::EscapedScalar(n.to_string()))
            .ok_or_else(|| format!("expected number, got '{raw}'")),
        ComponentParamType::Bool => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => Ok(BoundValue::EscapedScalar("true".to_owned())),
            "false" | "no" | "0" => Ok(BoundValue::EscapedScalar("false".to_owned())),
            _ => Err(format!("expected boolean, got '{raw}'")),
        },
        ComponentParamType::Wikitext => Ok(BoundValue::Wikitext(raw.to_owned())),
        ComponentParamType::List => {
            let items: Vec<String> = raw
                .split([',', ';'])
                .map(|s| escape_scalar(s.trim()))
                .filter(|s| !s.is_empty())
                .take(MAX_FOREACH_ITEMS)
                .collect();
            Ok(BoundValue::List(items))
        }
        ComponentParamType::Enum(variants) => {
            let trimmed = raw.trim();
            if variants
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(trimmed))
            {
                Ok(BoundValue::EscapedScalar(escape_scalar(trimmed)))
            } else {
                Err(format!(
                    "expected one of [{}], got '{trimmed}'",
                    variants.join(", ")
                ))
            }
        }
    }
}

/// Hygienically escapes wikitext delimiters in non-wikitext scalar parameters so
/// user-supplied values cannot break out of blocks or inject modules/comments.
fn escape_scalar(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '[' => out.push_str("&#91;"),
            ']' => out.push_str("&#93;"),
            _ => out.push(ch),
        }
    }
    out
}

fn expand_foreach_blocks(source: &str, scope: &BTreeMap<String, BoundValue>) -> String {
    if !source.to_ascii_lowercase().contains("[[foreach") {
        return source.to_owned();
    }
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut depth = 0usize;
    let mut current: Option<(usize, usize, String, String)> = None;

    for captures in FOREACH_TOKEN_REGEX.captures_iter(source) {
        if let Some(open) = captures.name("open") {
            if depth == 0 {
                let item_var = captures
                    .name("item")
                    .map_or("", |m| m.as_str())
                    .to_ascii_lowercase();
                let list_var = captures
                    .name("list")
                    .map_or("", |m| m.as_str())
                    .to_ascii_lowercase();
                current = Some((open.start(), open.end(), item_var, list_var));
            }
            depth += 1;
        } else if let Some(close) = captures.name("close") {
            if depth == 0 {
                continue;
            }
            depth -= 1;
            if depth == 0
                && let Some((open_start, open_end, item_var, list_var)) = current.take()
            {
                output.push_str(&source[cursor..open_start]);
                let body = &source[open_end..close.start()];
                if let Some(BoundValue::List(items)) = scope.get(&list_var) {
                    let len = items.len();
                    for (idx, item) in items.iter().enumerate() {
                        let mut iter_scope = scope.clone();
                        iter_scope.insert(
                            item_var.clone(),
                            BoundValue::EscapedScalar(item.clone()),
                        );
                        iter_scope.insert(
                            format!("{item_var}_index"),
                            BoundValue::EscapedScalar((idx + 1).to_string()),
                        );
                        iter_scope.insert(
                            format!("{item_var}_first"),
                            BoundValue::EscapedScalar((idx == 0).to_string()),
                        );
                        iter_scope.insert(
                            format!("{item_var}_last"),
                            BoundValue::EscapedScalar((idx + 1 == len).to_string()),
                        );
                        let expanded_nested = expand_foreach_blocks(body, &iter_scope);
                        output.push_str(&substitute_hygienic_params(
                            &expanded_nested,
                            &iter_scope,
                        ));
                    }
                }
                cursor = close.end();
            }
        }
    }

    output.push_str(&source[cursor..]);
    output
}

fn substitute_hygienic_params(
    source: &str,
    scope: &BTreeMap<String, BoundValue>,
) -> String {
    if !source.contains("{{$") {
        return source.to_owned();
    }
    PARAM_REF_REGEX
        .replace_all(source, |caps: &regex::Captures<'_>| {
            let name = caps
                .name("name")
                .map_or("", |m| m.as_str())
                .to_ascii_lowercase();
            scope
                .get(&name)
                .map(BoundValue::as_rendered_str)
                .unwrap_or_default()
        })
        .into_owned()
}

fn parse_attributes(input: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for cap in ATTR_REGEX.captures_iter(input) {
        let key = cap
            .name("key")
            .map_or("", |m| m.as_str())
            .to_ascii_lowercase();
        let value = cap
            .name("dq")
            .or_else(|| cap.name("sq"))
            .or_else(|| cap.name("bare"))
            .map_or("", |m| m.as_str())
            .to_owned();
        map.insert(key, value);
    }
    map
}

fn parse_component_invocation_head(head: &str) -> (String, BTreeMap<String, String>) {
    let mut segments = head.split('|');
    let first = segments.next().unwrap_or("").trim();
    let mut args = BTreeMap::new();

    // First segment may be `name` or `name key=val ...`.
    let mut first_parts = first.splitn(2, char::is_whitespace);
    let name = first_parts.next().unwrap_or("").trim().to_owned();
    if let Some(rest) = first_parts.next() {
        args.extend(parse_attributes(rest));
    }
    for seg in segments {
        let seg = seg.trim();
        if let Some((k, v)) = seg.split_once('=') {
            let k = k.trim().to_ascii_lowercase();
            let v = unquote(v.trim()).to_owned();
            if !k.is_empty() {
                args.insert(k, v);
            }
        }
    }
    (name, args)
}

fn unquote(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_typed_component_with_defaults_slots_and_iteration() {
        let mut text = concat!(
            "[[define-component name=\"callout\"]]\n",
            "[[param name=\"title\" type=\"string\" default=\"Notice\"]]\n",
            "[[param name=\"level\" type=\"enum(info,warn,danger)\" default=\"info\"]]\n",
            "[[param name=\"count\" type=\"int\" default=\"1\"]]\n",
            "[[param name=\"items\" type=\"list\"]]\n",
            "[[param name=\"body\" type=\"wikitext\"]]\n",
            "== {{$title}} ({{$level}} #{{$count}}) ==\n",
            "{{$body}}\n",
            "[[foreach tag in items]]* {{$tag_index}}: {{$tag}}\n[[/foreach]]",
            "[[/define-component]]\n",
            "[[component callout | level=warn | count=3 | items=\"alpha, beta, gamma\"]]\n",
            "[[slot body]]**Rich** //wikitext// body[[/slot]]\n",
            "[[/component]]",
        )
        .to_owned();

        expand_wikitext_components(&mut text, &|_| None);
        assert!(text.contains("== Notice (warn #3) =="), "{text}");
        assert!(text.contains("**Rich** //wikitext// body"), "{text}");
        assert!(text.contains("* 1: alpha\n* 2: beta\n* 3: gamma"), "{text}");
    }

    #[test]
    fn rejects_invalid_typed_arguments_and_missing_required_params() {
        let mut text = concat!(
            "[[define-component name=\"badge\"]]\n",
            "[[param name=\"label\" type=\"string\" required=\"true\"]]\n",
            "[[param name=\"n\" type=\"int\" default=\"0\"]]\n",
            "{{$label}}: {{$n}}",
            "[[/define-component]]\n",
            "A: [[component badge | n=5]]\n",
            "B: [[component badge | label=OK | n=notanint]]",
        )
        .to_owned();

        expand_wikitext_components(&mut text, &|_| None);
        assert!(
            text.contains("missing required parameter 'label'"),
            "{text}"
        );
        assert!(
            text.contains("invalid parameter 'n': expected integer"),
            "{text}"
        );
    }

    #[test]
    fn enforces_hygienic_escaping_and_prevents_recursive_cycles() {
        let mut text = concat!(
            "[[define-component name=\"safe\"]]\n",
            "[[param name=\"msg\" type=\"string\"]]\n",
            "Msg: {{$msg}}",
            "[[/define-component]]\n",
            "[[define-component name=\"loop_a\"]]\n",
            "[[component loop_a]]",
            "[[/define-component]]\n",
            "[[component safe | msg=\"[[module ListPages]]\"]]\n",
            "[[component loop_a]]",
        )
        .to_owned();

        expand_wikitext_components(&mut text, &|_| None);
        assert!(
            text.contains("Msg: &#91;&#91;module ListPages&#93;&#93;"),
            "{text}"
        );
        assert!(
            text.contains("Recursive component call detected: loop_a"),
            "{text}"
        );
    }

    #[test]
    fn supports_external_component_lookup() {
        let mut text = "[[component component:card | title=\"SCP-173\"]]".to_owned();
        assert!(collect_external_component_targets(&text).contains("component:card"));
        expand_wikitext_components(&mut text, &|slug| {
            (slug == "component:card").then(|| {
                "[[param name=\"title\" type=\"string\" required=\"true\"]]\n[Card: {{$title}}]"
                    .to_owned()
            })
        });
        assert_eq!(text, "[Card: SCP-173]");
    }

    #[test]
    fn issue_3229_cogwork_component_slot_outlets_and_fallbacks() {
        let mut text = concat!(
            "[[define-component name=\"panel\"]]\n",
            "Header: [[slot header]]Default Header[[/slot]]\n",
            "Body: [[slot]]\n",
            "Footer: [[slot name=\"footer\"]]Default Footer[[/slot]]",
            "[[/define-component]]\n",
            "[[component panel]]\n",
            "[[slot header]]Custom Title[[/slot]]\n",
            "Main panel content\n",
            "[[/component]]\n",
            "[[component panel /]]",
        )
        .to_owned();

        expand_wikitext_components(&mut text, &|_| None);
        assert!(text.contains("Header: Custom Title"), "{text}");
        assert!(text.contains("Body: Main panel content"), "{text}");
        assert!(text.contains("Footer: Default Footer"), "{text}");
        assert!(text.contains("Header: Default Header"), "{text}");
    }
}
