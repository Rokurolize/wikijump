/*
 * services/render/dynamic_font.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicFontDescriptor {
    pub family: String,
    pub src_url: String,
    pub weight: String,
    pub style: String,
    pub display: String,
    pub unicode_range: Option<String>,
    pub format: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicFontPolicy {
    pub allowed_hosts: Vec<String>,
    pub allow_local_files: bool,
    pub max_fonts_per_page: usize,
}

impl Default for DynamicFontPolicy {
    fn default() -> Self {
        Self {
            allowed_hosts: vec![
                "fonts.gstatic.com".to_owned(),
                "use.typekit.net".to_owned(),
                "cdn.jsdelivr.net".to_owned(),
            ],
            allow_local_files: true,
            max_fonts_per_page: 12,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DynamicFontError {
    MissingField(&'static str),
    InvalidFamily(String),
    DisallowedSource(String),
    InvalidUnicodeRange(String),
    InvalidCssToken(&'static str, String),
    TooManyFonts { count: usize, max: usize },
}

impl fmt::Display for DynamicFontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(field) => write!(f, "missing required field '{field}'"),
            Self::InvalidFamily(v) => write!(f, "invalid font family '{v}'"),
            Self::DisallowedSource(v) => write!(f, "disallowed font source '{v}'"),
            Self::InvalidUnicodeRange(v) => write!(f, "invalid unicode-range '{v}'"),
            Self::InvalidCssToken(field, v) => {
                write!(f, "invalid CSS {field} token '{v}'")
            }
            Self::TooManyFonts { count, max } => {
                write!(f, "too many dynamic fonts ({count} > max {max})")
            }
        }
    }
}

impl std::error::Error for DynamicFontError {}

fn is_safe_family(family: &str) -> bool {
    !family.is_empty()
        && family.len() <= 80
        && family
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

fn is_safe_unicode_range(range: &str) -> bool {
    if range.is_empty() || range.len() > 256 {
        return false;
    }
    range.split(',').all(|segment| {
        let trimmed = segment.trim();
        let Some(hex_part) = trimmed
            .strip_prefix("U+")
            .or_else(|| trimmed.strip_prefix("u+"))
        else {
            return false;
        };
        if let Some((start, end)) = hex_part.split_once('-') {
            !start.is_empty()
                && !end.is_empty()
                && start.len() <= 6
                && end.len() <= 6
                && start.chars().all(|c| c.is_ascii_hexdigit())
                && end.chars().all(|c| c.is_ascii_hexdigit())
        } else {
            !hex_part.is_empty()
                && hex_part.len() <= 6
                && hex_part.chars().all(|c| c.is_ascii_hexdigit() || c == '?')
        }
    })
}

fn validate_source_url(
    url: &str,
    policy: &DynamicFontPolicy,
) -> Result<(), DynamicFontError> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\'', '"', '(', ')', ';', '{', '}', '<', '>'])
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(DynamicFontError::DisallowedSource(trimmed.to_owned()));
    }
    if trimmed.starts_with("/local--files/") {
        if policy.allow_local_files {
            return Ok(());
        }
        return Err(DynamicFontError::DisallowedSource(trimmed.to_owned()));
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let host = rest.split('/').next().unwrap_or_default();
        if policy
            .allowed_hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
        {
            return Ok(());
        }
    }
    Err(DynamicFontError::DisallowedSource(trimmed.to_owned()))
}

fn infer_format(url: &str) -> &'static str {
    let lower = url.to_ascii_lowercase();
    if lower.ends_with(".woff2") {
        "woff2"
    } else if lower.ends_with(".woff") {
        "woff"
    } else if lower.ends_with(".otf") {
        "opentype"
    } else {
        "truetype"
    }
}

pub fn validate_dynamic_font(
    descriptor: &DynamicFontDescriptor,
    policy: &DynamicFontPolicy,
) -> Result<(), DynamicFontError> {
    if !is_safe_family(&descriptor.family) {
        return Err(DynamicFontError::InvalidFamily(descriptor.family.clone()));
    }
    validate_source_url(&descriptor.src_url, policy)?;
    if !matches!(
        descriptor.display.as_str(),
        "auto" | "block" | "swap" | "fallback" | "optional"
    ) {
        return Err(DynamicFontError::InvalidCssToken(
            "font-display",
            descriptor.display.clone(),
        ));
    }
    if !matches!(descriptor.style.as_str(), "normal" | "italic" | "oblique") {
        return Err(DynamicFontError::InvalidCssToken(
            "font-style",
            descriptor.style.clone(),
        ));
    }
    if !descriptor
        .weight
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == ' ')
    {
        return Err(DynamicFontError::InvalidCssToken(
            "font-weight",
            descriptor.weight.clone(),
        ));
    }
    if let Some(range) = descriptor.unicode_range.as_deref()
        && !is_safe_unicode_range(range)
    {
        return Err(DynamicFontError::InvalidUnicodeRange(range.to_owned()));
    }
    Ok(())
}

/// Parses key="value" arguments from a `[[module DynamicFont ...]]` invocation.
pub fn parse_dynamic_font_args(
    raw_args: &str,
    policy: &DynamicFontPolicy,
) -> Result<DynamicFontDescriptor, DynamicFontError> {
    let mut family = None;
    let mut src_url = None;
    let mut weight = "400".to_owned();
    let mut style = "normal".to_owned();
    let mut display = "swap".to_owned();
    let mut unicode_range = None;
    let mut format = None;

    let mut rest = raw_args.trim();
    while !rest.is_empty() {
        let Some(eq_idx) = rest.find('=') else {
            break;
        };
        let key = rest[..eq_idx].trim().to_ascii_lowercase();
        rest = rest[eq_idx + 1..].trim_start();
        let (val, next_rest) = if let Some(after_quote) = rest.strip_prefix('"') {
            let end = after_quote.find('"').unwrap_or(after_quote.len());
            let next = if end < after_quote.len() {
                &after_quote[end + 1..]
            } else {
                ""
            };
            (&after_quote[..end], next)
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        };
        rest = next_rest.trim_start();

        match key.as_str() {
            "family" => family = Some(val.to_owned()),
            "src" | "url" => src_url = Some(val.to_owned()),
            "weight" => weight = val.to_owned(),
            "style" => style = val.to_owned(),
            "display" => display = val.to_owned(),
            "unicode-range" | "unicode_range" | "range" => {
                unicode_range = Some(val.to_owned())
            }
            "format" => format = Some(val.to_owned()),
            _ => {}
        }
    }

    let family = family.ok_or(DynamicFontError::MissingField("family"))?;
    let src_url = src_url.ok_or(DynamicFontError::MissingField("src"))?;
    let format = format.unwrap_or_else(|| infer_format(&src_url).to_owned());

    let descriptor = DynamicFontDescriptor {
        family,
        src_url,
        weight,
        style,
        display,
        unicode_range,
        format,
    };
    validate_dynamic_font(&descriptor, policy)?;
    Ok(descriptor)
}

pub fn render_dynamic_font_css(
    descriptors: &[DynamicFontDescriptor],
    policy: &DynamicFontPolicy,
) -> Result<String, DynamicFontError> {
    if descriptors.len() > policy.max_fonts_per_page {
        return Err(DynamicFontError::TooManyFonts {
            count: descriptors.len(),
            max: policy.max_fonts_per_page,
        });
    }
    let mut css = String::new();
    for desc in descriptors {
        validate_dynamic_font(desc, policy)?;
        css.push_str(&format!(
            "@font-face {{ font-family: '{}'; src: url('{}') format('{}'); font-weight: {}; font-style: {}; font-display: {};",
            desc.family, desc.src_url, desc.format, desc.weight, desc.style, desc.display
        ));
        if let Some(range) = desc.unicode_range.as_deref() {
            css.push_str(&format!(" unicode-range: {range};"));
        }
        css.push_str(" }\n");
    }
    Ok(css)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_renders_subsetted_font_face() {
        let policy = DynamicFontPolicy::default();
        let desc = parse_dynamic_font_args(
            r#"family="Source Han Sans TC" src="/local--files/theme/shs-tc-01.woff2" unicode-range="U+4E00-9FFF, U+3000-303F" weight="400 700""#,
            &policy,
        )
        .expect("valid dynamic font");
        let css = render_dynamic_font_css(&[desc], &policy).expect("renders css");
        assert!(css.contains("font-family: 'Source Han Sans TC'"));
        assert!(css.contains("unicode-range: U+4E00-9FFF, U+3000-303F"));
        assert!(css.contains("format('woff2')"));
    }

    #[test]
    fn rejects_untrusted_host_and_script_injection() {
        let policy = DynamicFontPolicy::default();
        let err = parse_dynamic_font_args(
            r#"family="Evil" src="https://evil.example/font.woff2""#,
            &policy,
        )
        .unwrap_err();
        assert!(matches!(err, DynamicFontError::DisallowedSource(_)));

        let err2 = parse_dynamic_font_args(
            r#"family="Bad</style><script>" src="/local--files/a/b.woff2""#,
            &policy,
        )
        .unwrap_err();
        assert!(matches!(err2, DynamicFontError::InvalidFamily(_)));
    }
}
