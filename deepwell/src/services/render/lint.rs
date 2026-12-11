/*
 * services/render/lint.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::literal_regions::LiteralRegionIndex;
use ftml::parsing::ParseError;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintCode {
    ParseError,
    ExternalLinkToSameSite,
    InsecureHttpLink,
    EmptyLinkTarget,
    UnclosedDirectiveBlock,
    DuplicateTitleBlock,
    DeprecatedHtmlTag,
    ImageMissingAltText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentLintDiagnostic {
    pub code: LintCode,
    pub severity: LintSeverity,
    pub message: String,
    pub line: usize,
    pub column: usize,
    pub suggestion: Option<String>,
}

static EXTERNAL_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\[\*?(?P<url>https?://[^\s\]]+)(?:[ \t]+(?P<label>[^\]]+))?\]"#)
        .expect("external link regex is valid")
});

static EMPTY_INTERNAL_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\[\[\s*(?:\|\s*)?\]\]\]").expect("empty internal link regex is valid")
});

static DIRECTIVE_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\[\[(?P<close>/)?(?P<name>div|collapsible|tabview|tab|span)\b[^\]]*\]\]",
    )
    .expect("directive block regex is valid")
});

static TITLEBLOCK_LINT_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^[ \t]*\[\[(?:titleblock|module[ \t]+titleblock)\b[^\]]*\]\][ \t]*\r?$",
    )
    .expect("titleblock lint regex is valid")
});

static DEPRECATED_HTML_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<(?P<tag>font|center|marquee|blink)\b[^>]*>")
        .expect("deprecated html regex is valid")
});

static IMAGE_DIRECTIVE_LINT_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[(?:f[<>]|[=<>])?image[ \t]+(?P<body>[^\]]+)\]\]")
        .expect("image lint regex is valid")
});

fn offset_to_line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let mut clamped = byte_offset.min(source.len());
    while clamped > 0 && !source.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let prefix = &source[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let last_nl = prefix.rfind('\n').map(|idx| idx + 1).unwrap_or(0);
    let column = prefix[last_nl..].chars().count() + 1;
    (line, column)
}

fn normalize_domain(domain: &str) -> String {
    domain
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

pub fn lint_wikitext(
    wikitext: &str,
    site_domains: &[String],
    parse_errors: &[ParseError],
) -> Vec<ContentLintDiagnostic> {
    let mut diagnostics = Vec::new();

    // 1. Surface FTML parser diagnostics
    for err in parse_errors {
        let (line, column) = offset_to_line_col(wikitext, err.span().start);
        diagnostics.push(ContentLintDiagnostic {
            code: LintCode::ParseError,
            severity: LintSeverity::Error,
            message: format!("Parse error in {}: {:?}", err.rule(), err.kind()),
            line,
            column,
            suggestion: None,
        });
    }

    let literals = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    let normalized_domains: Vec<String> = site_domains
        .iter()
        .map(|d| normalize_domain(d))
        .filter(|d| !d.is_empty())
        .collect();

    // 2. External links to same site & insecure http:// links
    for captures in EXTERNAL_LINK_REGEX.captures_iter(wikitext) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if literals.contains(matched.start()) {
            continue;
        }
        let url_str = &captures["url"];
        let label = captures.name("label").map(|m| m.as_str().trim());
        let (line, column) = offset_to_line_col(wikitext, matched.start());

        if let Ok(parsed) = reqwest::Url::parse(url_str) {
            if let Some(host) = parsed.host_str() {
                let host_lower = host.to_ascii_lowercase();
                if normalized_domains.iter().any(|d| d == &host_lower) {
                    let slug = parsed.path().trim_matches('/');
                    let suggestion = if slug.is_empty() {
                        Some("[/ Home]".to_owned())
                    } else if let Some(text) = label {
                        Some(format!("[[[{slug} | {text}]]]"))
                    } else {
                        Some(format!("[[[{slug}]]]"))
                    };
                    diagnostics.push(ContentLintDiagnostic {
                        code: LintCode::ExternalLinkToSameSite,
                        severity: LintSeverity::Warning,
                        message: format!(
                            "Use an internal wiki link instead of an external URL to this site ({url_str})."
                        ),
                        line,
                        column,
                        suggestion,
                    });
                    continue;
                }
            }

            if parsed.scheme().eq_ignore_ascii_case("http") {
                let https_url = format!("https://{}", &url_str[7..]);
                diagnostics.push(ContentLintDiagnostic {
                    code: LintCode::InsecureHttpLink,
                    severity: LintSeverity::Info,
                    message: format!(
                        "External link uses insecure HTTP ({url_str}); prefer HTTPS."
                    ),
                    line,
                    column,
                    suggestion: Some(https_url),
                });
            }
        }
    }

    // 3. Empty internal links
    for matched in EMPTY_INTERNAL_LINK_REGEX.find_iter(wikitext) {
        if literals.contains(matched.start()) {
            continue;
        }
        let (line, column) = offset_to_line_col(wikitext, matched.start());
        diagnostics.push(ContentLintDiagnostic {
            code: LintCode::EmptyLinkTarget,
            severity: LintSeverity::Warning,
            message: "Internal link has an empty page target.".to_owned(),
            line,
            column,
            suggestion: None,
        });
    }

    // 4. Unclosed directive blocks
    let mut open_blocks: Vec<(String, usize)> = Vec::new();
    for captures in DIRECTIVE_BLOCK_REGEX.captures_iter(wikitext) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if literals.contains(matched.start()) {
            continue;
        }
        let name = captures["name"].to_ascii_lowercase();
        let is_close = captures.name("close").is_some();
        if !is_close {
            open_blocks.push((name, matched.start()));
        } else if let Some(pos) = open_blocks.iter().rposition(|(open, _)| open == &name)
        {
            open_blocks.remove(pos);
        } else {
            let (line, column) = offset_to_line_col(wikitext, matched.start());
            diagnostics.push(ContentLintDiagnostic {
                code: LintCode::UnclosedDirectiveBlock,
                severity: LintSeverity::Warning,
                message: format!(
                    "Closing tag [[/{name}]] has no matching opening [[{name}]]."
                ),
                line,
                column,
                suggestion: None,
            });
        }
    }
    for (name, offset) in open_blocks {
        let (line, column) = offset_to_line_col(wikitext, offset);
        diagnostics.push(ContentLintDiagnostic {
            code: LintCode::UnclosedDirectiveBlock,
            severity: LintSeverity::Warning,
            message: format!("Opening tag [[{name}]] is never closed with [[/{name}]]."),
            line,
            column,
            suggestion: Some(format!("[[/{name}]]")),
        });
    }

    // 5. Duplicate [[titleblock]]
    let mut titleblock_count = 0usize;
    for matched in TITLEBLOCK_LINT_REGEX.find_iter(wikitext) {
        if literals.contains(matched.start()) {
            continue;
        }
        titleblock_count += 1;
        if titleblock_count > 1 {
            let (line, column) = offset_to_line_col(wikitext, matched.start());
            diagnostics.push(ContentLintDiagnostic {
                code: LintCode::DuplicateTitleBlock,
                severity: LintSeverity::Warning,
                message: "Multiple [[titleblock]] directives found; only the first is rendered."
                    .to_owned(),
                line,
                column,
                suggestion: None,
            });
        }
    }

    // 6. Deprecated HTML tags
    for captures in DEPRECATED_HTML_REGEX.captures_iter(wikitext) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if literals.contains(matched.start()) {
            continue;
        }
        let tag = captures["tag"].to_ascii_lowercase();
        let (line, column) = offset_to_line_col(wikitext, matched.start());
        diagnostics.push(ContentLintDiagnostic {
            code: LintCode::DeprecatedHtmlTag,
            severity: LintSeverity::Info,
            message: format!("Deprecated HTML tag <{tag}>; prefer CSS styling instead."),
            line,
            column,
            suggestion: None,
        });
    }

    // 7. Images missing alt text
    for captures in IMAGE_DIRECTIVE_LINT_REGEX.captures_iter(wikitext) {
        let Some(matched) = captures.get(0) else {
            continue;
        };
        if literals.contains(matched.start()) {
            continue;
        }
        let body = &captures["body"];
        let lower = body.to_ascii_lowercase();
        if !lower.contains("alt=") && !lower.contains("alt =") {
            let (line, column) = offset_to_line_col(wikitext, matched.start());
            diagnostics.push(ContentLintDiagnostic {
                code: LintCode::ImageMissingAltText,
                severity: LintSeverity::Info,
                message: "Image directive is missing an alt=\"...\" description for accessibility."
                    .to_owned(),
                line,
                column,
                suggestion: Some("Add alt=\"description\" to the [[image ...]] tag.".to_owned()),
            });
        }
    }

    diagnostics.sort_by_key(|d| (d.line, d.column));
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_same_site_external_links_and_suggests_internal_link() {
        let wikitext = "Read [https://scp-wiki.wikidot.com/scp-173 The Sculpture] now.";
        let domains = vec!["scp-wiki.wikidot.com".to_owned()];
        let diags = lint_wikitext(wikitext, &domains, &[]);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, LintCode::ExternalLinkToSameSite);
        assert_eq!(diags[0].line, 1);
        assert_eq!(
            diags[0].suggestion.as_deref(),
            Some("[[[scp-173 | The Sculpture]]]")
        );
    }

    #[test]
    fn detects_unclosed_blocks_empty_links_and_missing_alt_while_skipping_code() {
        let wikitext = r#"Line 1
[[div class="box"]]
[[[]]]
[[image photo.jpg]]
[[code]]
[http://example.com/in-code In Code]
[[div]]
[[/code]]
[http://external.example.org/page External]
"#;
        let diags = lint_wikitext(wikitext, &[], &[]);
        assert!(
            diags
                .iter()
                .any(|d| d.code == LintCode::UnclosedDirectiveBlock && d.line == 2)
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == LintCode::EmptyLinkTarget && d.line == 3)
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == LintCode::ImageMissingAltText && d.line == 4)
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == LintCode::InsecureHttpLink && d.line == 9)
        );
        // Nothing inside [[code]] should be reported
        assert!(!diags.iter().any(|d| d.line == 6 || d.line == 7));
    }

    #[test]
    fn detects_duplicate_titleblock_and_deprecated_html() {
        let wikitext = "[[titleblock]]\n<center>Hi</center>\n[[titleblock]]\n";
        let diags = lint_wikitext(wikitext, &[], &[]);
        assert!(
            diags
                .iter()
                .any(|d| d.code == LintCode::DeprecatedHtmlTag && d.line == 2)
        );
        assert!(
            diags
                .iter()
                .any(|d| d.code == LintCode::DuplicateTitleBlock && d.line == 3)
        );
    }

    #[test]
    fn offset_to_line_col_clamps_mid_multibyte_utf8_boundaries() {
        let source = "alpha\n間入スomega";
        // '間' occupies bytes 6..9, '入' occupies 9..12, 'ス' occupies 12..15.
        assert_eq!(offset_to_line_col(source, 7), (2, 1));
        assert_eq!(offset_to_line_col(source, 8), (2, 1));
        assert_eq!(offset_to_line_col(source, 10), (2, 2));
        assert_eq!(offset_to_line_col(source, 13), (2, 3));
        assert_eq!(offset_to_line_col(source, 999), (2, 9));
    }
}
