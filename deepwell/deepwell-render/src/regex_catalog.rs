/*
 * services/render/regex_catalog.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegexBoundary {
    RegexAppropriate,
    ParserRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardRegexSpec {
    pub id: &'static str,
    pub pattern: &'static str,
    pub boundary: RegexBoundary,
    pub rationale: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegexAuditFinding {
    pub rule: &'static str,
    pub detail: String,
}

pub const STANDARD_REGEX_CATALOG: &[StandardRegexSpec] = &[
    StandardRegexSpec {
        id: "page-slug",
        pattern: r"^[a-z0-9][a-z0-9_:-]{0,127}$",
        boundary: RegexBoundary::RegexAppropriate,
        rationale: "Normalized Wikidot/Wikijump page slug token validation.",
    },
    StandardRegexSpec {
        id: "page-tag",
        pattern: r"^[^\s,]{1,64}$",
        boundary: RegexBoundary::RegexAppropriate,
        rationale: "Single tag token without whitespace or comma delimiters.",
    },
    StandardRegexSpec {
        id: "hex-color",
        pattern: r"^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$",
        boundary: RegexBoundary::RegexAppropriate,
        rationale: "CSS hex color literal validation.",
    },
    StandardRegexSpec {
        id: "url-http-scheme",
        pattern: r"^https?://[^\s<>]+$",
        boundary: RegexBoundary::RegexAppropriate,
        rationale: "HTTP/HTTPS URL scheme prefix check before structured URL parsing.",
    },
    StandardRegexSpec {
        id: "html-anchor-id",
        pattern: r"^[A-Za-z_][A-Za-z0-9_.:-]*$",
        boundary: RegexBoundary::RegexAppropriate,
        rationale: "Safe fragment/anchor identifier validation.",
    },
];

/// Audits a regex pattern for non-regular PCRE extensions, legacy PHP
/// delimiters, or nested quantifiers that should be simplified or moved to a
/// structured parser.
pub fn audit_regex_pattern(pattern: &str) -> Vec<RegexAuditFinding> {
    let mut findings = Vec::new();

    if pattern.starts_with('/') && pattern.len() > 2 && pattern[1..].contains('/') {
        findings.push(RegexAuditFinding {
            rule: "no-pcre-delimiters",
            detail: "Remove legacy PCRE/PHP slash delimiters and trailing flags."
                .to_owned(),
        });
    }

    for (token, label) in [
        ("(?=", "positive lookahead"),
        ("(?!", "negative lookahead"),
        ("(?<=", "positive lookbehind"),
        ("(?<!", "negative lookbehind"),
        ("(?>", "atomic group"),
    ] {
        if pattern.contains(token) {
            findings.push(RegexAuditFinding {
                rule: "no-pcre-extension",
                detail: format!("Pattern uses non-regular PCRE {label} ({token})."),
            });
        }
    }

    let bytes = pattern.as_bytes();
    for i in 0..bytes.len().saturating_sub(1) {
        if bytes[i] == b'\\' && matches!(bytes[i + 1], b'1'..=b'9') {
            findings.push(RegexAuditFinding {
                rule: "no-backreference",
                detail: "Pattern uses a PCRE backreference; use a code parser instead."
                    .to_owned(),
            });
            break;
        }
    }

    if pattern.contains("++") || pattern.contains("*+") {
        findings.push(RegexAuditFinding {
            rule: "no-possessive-quantifier",
            detail: "Pattern uses possessive quantifiers not supported by standard linear engines."
                .to_owned(),
        });
    }

    if Regex::new(pattern).is_err() {
        findings.push(RegexAuditFinding {
            rule: "must-compile-linear-regex",
            detail: "Pattern failed compilation under Rust linear-time regex engine."
                .to_owned(),
        });
    }

    findings
}

pub fn lookup_standard_regex(id: &str) -> Option<&'static StandardRegexSpec> {
    STANDARD_REGEX_CATALOG.iter().find(|spec| spec.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_catalog_patterns_compile_and_pass_audit() {
        for spec in STANDARD_REGEX_CATALOG {
            let findings = audit_regex_pattern(spec.pattern);
            assert!(
                findings.is_empty(),
                "catalog regex '{}' failed audit: {findings:?}",
                spec.id
            );
            assert!(Regex::new(spec.pattern).is_ok());
        }
    }

    #[test]
    fn detects_pcre_lookarounds_backreferences_and_delimiters() {
        let lookahead = audit_regex_pattern(r"foo(?=bar)");
        assert!(lookahead.iter().any(|f| f.rule == "no-pcre-extension"));

        let backref = audit_regex_pattern(r"(\w+)\s+\1");
        assert!(backref.iter().any(|f| f.rule == "no-backreference"));

        let delim = audit_regex_pattern(r"/^[a-z]+$/i");
        assert!(delim.iter().any(|f| f.rule == "no-pcre-delimiters"));
    }

    #[test]
    fn possessive_quantifiers_are_reported() {
        for pattern in ["a++b", "a*+b"] {
            let findings = audit_regex_pattern(pattern);
            assert!(
                findings
                    .iter()
                    .any(|finding| finding.rule == "no-possessive-quantifier"),
                "{pattern}: {findings:?}",
            );
        }
        assert_eq!(audit_regex_pattern("a+b*"), []);
    }

    #[test]
    fn catalog_lookup_matches_the_exact_identifier() {
        let spec = lookup_standard_regex("html-anchor-id").expect("catalog entry");
        assert_eq!(spec.id, "html-anchor-id");
        assert!(Regex::new(spec.pattern).unwrap().is_match("toc_1"));
        assert!(lookup_standard_regex("HTML-anchor-id").is_none());
    }
}
