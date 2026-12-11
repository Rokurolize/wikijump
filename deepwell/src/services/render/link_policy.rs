/*
 * services/render/link_policy.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const INTERNAL_LINK_CLASS: &str = "wj-link-internal";
pub const EXTERNAL_LINK_CLASS: &str = "wj-link-external";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkClassification {
    Internal,
    External,
    Anchor,
    NonHttp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPolicyConfig {
    pub site_host: String,
    pub add_noreferrer: bool,
    pub add_noopener: bool,
    pub internal_class: String,
    pub external_class: String,
}

impl LinkPolicyConfig {
    pub fn for_host(site_host: impl Into<String>) -> Self {
        Self {
            site_host: site_host.into(),
            add_noreferrer: true,
            add_noopener: true,
            internal_class: INTERNAL_LINK_CLASS.to_owned(),
            external_class: EXTERNAL_LINK_CLASS.to_owned(),
        }
    }
}

fn extract_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("//"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = host_port.split(':').next()?;
    if host.is_empty() { None } else { Some(host) }
}

pub fn classify_href(href: &str, site_host: &str) -> LinkClassification {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return LinkClassification::Anchor;
    }
    if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        return LinkClassification::Internal;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("//")
    {
        let Some(host) = extract_host(&lower) else {
            return LinkClassification::NonHttp;
        };
        if host.eq_ignore_ascii_case(site_host.trim()) {
            LinkClassification::Internal
        } else {
            LinkClassification::External
        }
    } else if lower.contains(':') {
        LinkClassification::NonHttp
    } else {
        LinkClassification::Internal
    }
}

fn merge_token_attr(attrs: &str, attr_name: &str, required_tokens: &[&str]) -> String {
    let pattern = format!(r#"(?i)\b{attr_name}\s*=\s*"([^"]*)""#);
    let re = Regex::new(&pattern).expect("valid attribute regex");
    if re.is_match(attrs) {
        re.replace(attrs, |caps: &Captures<'_>| {
            let mut tokens: Vec<String> =
                caps[1].split_whitespace().map(ToOwned::to_owned).collect();
            for token in required_tokens {
                if !tokens.iter().any(|t| t.eq_ignore_ascii_case(token)) {
                    tokens.push((*token).to_owned());
                }
            }
            format!(r#"{attr_name}="{}""#, tokens.join(" "))
        })
        .into_owned()
    } else {
        format!(r#"{attrs} {attr_name}="{}""#, required_tokens.join(" "))
    }
}

pub fn apply_link_policy(html: &str, config: &LinkPolicyConfig) -> String {
    static ANCHOR_RE: OnceLock<Regex> = OnceLock::new();
    static HREF_RE: OnceLock<Regex> = OnceLock::new();

    let anchor_re = ANCHOR_RE.get_or_init(|| {
        Regex::new(r#"(?is)<a\b([^>]*)>"#).expect("valid anchor tag regex")
    });
    let href_re = HREF_RE.get_or_init(|| {
        Regex::new(r#"(?i)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
            .expect("valid href attr regex")
    });

    anchor_re
        .replace_all(html, |caps: &Captures<'_>| {
            let raw_attrs = &caps[1];
            let Some(href_caps) = href_re.captures(raw_attrs) else {
                return caps[0].to_owned();
            };
            let href = href_caps
                .get(1)
                .or_else(|| href_caps.get(2))
                .map(|m| m.as_str())
                .unwrap_or_default();

            match classify_href(href, &config.site_host) {
                LinkClassification::External => {
                    let mut updated = merge_token_attr(
                        raw_attrs,
                        "class",
                        &[config.external_class.as_str()],
                    );
                    let mut rel_tokens = Vec::new();
                    if config.add_noopener {
                        rel_tokens.push("noopener");
                    }
                    if config.add_noreferrer {
                        rel_tokens.push("noreferrer");
                    }
                    if !rel_tokens.is_empty() {
                        updated = merge_token_attr(&updated, "rel", &rel_tokens);
                    }
                    format!("<a{updated}>")
                }
                LinkClassification::Internal => {
                    let updated = merge_token_attr(
                        raw_attrs,
                        "class",
                        &[config.internal_class.as_str()],
                    );
                    format!("<a{updated}>")
                }
                LinkClassification::Anchor | LinkClassification::NonHttp => {
                    caps[0].to_owned()
                }
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_internal_external_anchor_and_non_http() {
        assert_eq!(
            classify_href("/scp-173", "scp-wiki.wikijump.com"),
            LinkClassification::Internal
        );
        assert_eq!(
            classify_href(
                "https://scp-wiki.wikijump.com/scp-173",
                "scp-wiki.wikijump.com"
            ),
            LinkClassification::Internal
        );
        assert_eq!(
            classify_href("https://example.org/docs", "scp-wiki.wikijump.com"),
            LinkClassification::External
        );
        assert_eq!(
            classify_href("#toc-1", "scp-wiki.wikijump.com"),
            LinkClassification::Anchor
        );
        assert_eq!(
            classify_href("mailto:staff@example.org", "scp-wiki.wikijump.com"),
            LinkClassification::NonHttp
        );
    }

    #[test]
    fn applies_rel_and_classes_without_duplicating_existing_tokens() {
        let cfg = LinkPolicyConfig::for_host("scp-wiki.wikijump.com");
        let html = concat!(
            r#"<a href="/scp-173">Internal</a>"#,
            r#"<a class="btn" rel="nofollow" href="https://example.org">External</a>"#,
            r##"<a href="#top">Top</a>"##
        );
        let out = apply_link_policy(html, &cfg);
        assert!(
            out.contains(r#"<a href="/scp-173" class="wj-link-internal">Internal</a>"#)
        );
        assert!(out.contains(r#"class="btn wj-link-external""#));
        assert!(out.contains(r#"rel="nofollow noopener noreferrer""#));
        assert!(out.contains(r##"<a href="#top">Top</a>"##));
    }
}
