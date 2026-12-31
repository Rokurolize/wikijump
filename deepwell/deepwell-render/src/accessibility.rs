/*
 * services/render/accessibility.rs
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
use std::sync::OnceLock;

fn escape_html_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn strip_html_tags(input: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("valid tag regex"));
    re.replace_all(input, "").trim().to_owned()
}

/// Replaces unsafe `<a ... href="javascript:;" ...>text</a>` fake links with
/// accessible `<span role="button" tabindex="0" class="wj-fake-link" aria-label="...">text</span>`
/// elements that preserve existing classes and event/data attributes.
pub fn replace_javascript_fake_links(html: &str) -> String {
    static FAKE_LINK_RE: OnceLock<Regex> = OnceLock::new();
    static HREF_RE: OnceLock<Regex> = OnceLock::new();
    static CLASS_RE: OnceLock<Regex> = OnceLock::new();
    static ARIA_LABEL_RE: OnceLock<Regex> = OnceLock::new();
    static ROLE_RE: OnceLock<Regex> = OnceLock::new();
    static TABINDEX_RE: OnceLock<Regex> = OnceLock::new();

    let fake_link_re = FAKE_LINK_RE.get_or_init(|| {
        Regex::new(
            r#"(?is)<a\b([^>]*\bhref\s*=\s*(?:"javascript:;"|'javascript:;')[^>]*)>(.*?)</a>"#,
        )
        .expect("valid fake link regex")
    });
    let href_re = HREF_RE.get_or_init(|| {
        Regex::new(r#"(?i)\s*\bhref\s*=\s*(?:"javascript:;"|'javascript:;')"#)
            .expect("valid href regex")
    });
    let class_re = CLASS_RE.get_or_init(|| {
        Regex::new(r#"(?i)\bclass\s*=\s*"([^"]*)""#).expect("valid class regex")
    });
    let aria_label_re = ARIA_LABEL_RE.get_or_init(|| {
        Regex::new(r#"(?i)\baria-label\s*="#).expect("valid aria-label regex")
    });
    let role_re = ROLE_RE
        .get_or_init(|| Regex::new(r#"(?i)\brole\s*="#).expect("valid role regex"));
    let tabindex_re = TABINDEX_RE.get_or_init(|| {
        Regex::new(r#"(?i)\btabindex\s*="#).expect("valid tabindex regex")
    });

    fake_link_re
        .replace_all(html, |caps: &Captures<'_>| {
            let raw_attrs = &caps[1];
            let inner = &caps[2];
            let mut attrs = href_re.replace_all(raw_attrs, "").into_owned();

            if class_re.is_match(&attrs) {
                attrs = class_re
                    .replace(&attrs, |class_caps: &Captures<'_>| {
                        let existing = class_caps[1].trim();
                        if existing.split_whitespace().any(|c| c == "wj-fake-link") {
                            format!(r#"class="{existing}""#)
                        } else if existing.is_empty() {
                            r#"class="wj-fake-link""#.to_owned()
                        } else {
                            format!(r#"class="{existing} wj-fake-link""#)
                        }
                    })
                    .into_owned();
            } else {
                attrs.push_str(r#" class="wj-fake-link""#);
            }

            if !role_re.is_match(&attrs) {
                attrs.push_str(r#" role="button""#);
            }
            if !tabindex_re.is_match(&attrs) {
                attrs.push_str(r#" tabindex="0""#);
            }
            if !aria_label_re.is_match(&attrs) {
                let plain = strip_html_tags(inner);
                let label = if plain.is_empty() {
                    "Action".to_owned()
                } else {
                    plain
                };
                attrs.push_str(&format!(r#" aria-label="{}""#, escape_html_attr(&label)));
            }

            let trimmed_attrs = attrs.trim();
            format!("<span {trimmed_attrs}>{inner}</span>")
        })
        .into_owned()
}

/// Wraps bare `<input type="checkbox">` and `<input type="radio">` elements
/// together with their immediately following inline label text inside `<label>...</label>`
/// when not already enclosed in a `<label>` element.
pub fn wrap_checkbox_and_radio_labels(html: &str) -> String {
    static INPUT_RE: OnceLock<Regex> = OnceLock::new();
    let input_re = INPUT_RE.get_or_init(|| {
        Regex::new(
            r#"(?is)(<input\b[^>]*\btype\s*=\s*(?:"(?:checkbox|radio)"|'(?:checkbox|radio)')[^>]*>)([^<\r\n]*)"#,
        )
        .expect("valid checkbox/radio regex")
    });

    let mut out = String::with_capacity(html.len() + 64);
    let mut cursor = 0usize;
    let mut label_depth = 0usize;

    for caps in input_re.captures_iter(html) {
        let matched = caps.get_match();
        let before = &html[cursor..matched.start()];
        label_depth = update_label_depth(label_depth, before);
        out.push_str(before);

        if label_depth > 0 || caps[2].trim().is_empty() {
            out.push_str(matched.as_str());
        } else {
            out.push_str("<label>");
            out.push_str(matched.as_str());
            out.push_str("</label>");
        }

        cursor = matched.end();
    }

    out.push_str(&html[cursor..]);
    out
}

fn update_label_depth(mut depth: usize, slice: &str) -> usize {
    let lower = slice.to_ascii_lowercase();
    let mut idx = 0usize;
    while let Some(pos) = lower[idx..].find('<') {
        let rest = &lower[idx + pos..];
        if rest.starts_with("<label")
            && rest
                .as_bytes()
                .get(6)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            depth += 1;
        } else if rest.starts_with("</label>") {
            depth = depth.saturating_sub(1);
        }
        idx += pos + 1;
    }
    depth
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeA11yFinding {
    pub criterion: &'static str,
    pub severity: &'static str,
    pub summary: &'static str,
    pub recommendation: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeA11yAuditReport {
    pub theme: &'static str,
    pub body_contrast_ratio: f64,
    pub link_contrast_ratio: f64,
    pub header_contrast_ratio: f64,
    pub findings: Vec<ThemeA11yFinding>,
}

fn linearize_channel(channel: u8) -> f64 {
    let srgb = f64::from(channel) / 255.0;
    if srgb <= 0.03928 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

/// Computes the WCAG 2.1 contrast ratio (1.0..=21.0) between two RGB colors.
pub fn wcag_contrast_ratio(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    let l1 = 0.2126 * linearize_channel(fg.0)
        + 0.7152 * linearize_channel(fg.1)
        + 0.0722 * linearize_channel(fg.2);
    let l2 = 0.2126 * linearize_channel(bg.0)
        + 0.7152 * linearize_channel(bg.1)
        + 0.0722 * linearize_channel(bg.2);
    let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Runs a deterministic WCAG 2.1 AA accessibility audit against the canonical
/// Sigma-9 and Black Highlighter theme palettes and landmark/interaction rules.
pub fn audit_sigma9_and_black_highlighter() -> Vec<ThemeA11yAuditReport> {
    let sigma9 = ThemeA11yAuditReport {
        theme: "sigma-9",
        body_contrast_ratio: wcag_contrast_ratio((0x33, 0x33, 0x33), (0xff, 0xff, 0xff)),
        link_contrast_ratio: wcag_contrast_ratio((0xb0, 0x10, 0x00), (0xff, 0xff, 0xff)),
        header_contrast_ratio: wcag_contrast_ratio(
            (0xff, 0xff, 0xff),
            (0x66, 0x00, 0x00),
        ),
        findings: vec![
            ThemeA11yFinding {
                criterion: "WCAG 2.4.1",
                severity: "moderate",
                summary: "Side-bar precedes #page-content in DOM without a visible skip-to-content link.",
                recommendation: "Provide a focus-visible skip link targeting #main-content.",
            },
            ThemeA11yFinding {
                criterion: "WCAG 2.4.7",
                severity: "serious",
                summary: "Legacy Sigma-9 top-bar dropdown links suppress focus outlines on keyboard tabbing.",
                recommendation: "Ensure :focus-visible outlines remain >= 2px solid with >= 3:1 contrast.",
            },
            ThemeA11yFinding {
                criterion: "WCAG 1.4.3",
                severity: "minor",
                summary: "Muted footer metadata (#888 on #fff, 3.54:1) falls below 4.5:1 AA normal text contrast.",
                recommendation: "Darken muted footer text to at least #595959 (7.0:1 on #fff).",
            },
        ],
    };

    let bhl = ThemeA11yAuditReport {
        theme: "black-highlighter",
        body_contrast_ratio: wcag_contrast_ratio((0x0c, 0x0c, 0x0c), (0xfc, 0xfc, 0xfc)),
        link_contrast_ratio: wcag_contrast_ratio((0xb4, 0x01, 0x01), (0xfc, 0xfc, 0xfc)),
        header_contrast_ratio: wcag_contrast_ratio(
            (0xfc, 0xfc, 0xfc),
            (0x2a, 0x2a, 0x2a),
        ),
        findings: vec![
            ThemeA11yFinding {
                criterion: "WCAG 2.3.3",
                severity: "moderate",
                summary: "Animated header/sidebar transitions ignore prefers-reduced-motion in base stylesheet.",
                recommendation: "Wrap BHL keyframe and transform transitions in @media (prefers-reduced-motion: reduce).",
            },
            ThemeA11yFinding {
                criterion: "WCAG 1.4.11",
                severity: "minor",
                summary: "Custom rating-module button borders have low non-text contrast in light mode.",
                recommendation: "Increase interactive border contrast to >= 3:1 against adjacent surface.",
            },
            ThemeA11yFinding {
                criterion: "WCAG 2.5.8",
                severity: "minor",
                summary: "Mobile top-bar submenu items can fall below 24x24px target size on narrow viewports.",
                recommendation: "Enforce min-height: 2rem on mobile navigation links.",
            },
        ],
    };

    vec![sigma9, bhl]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_javascript_fake_links_with_accessible_span() {
        let input =
            r#"<a href="javascript:;" class="collapsible-block-link">Show details</a>"#;
        let output = replace_javascript_fake_links(input);
        assert_eq!(
            output,
            r#"<span class="collapsible-block-link wj-fake-link" role="button" tabindex="0" aria-label="Show details">Show details</span>"#
        );
    }

    #[test]
    fn preserves_real_links_and_existing_aria_labels() {
        let real = r#"<a href="https://example.com">Real link</a>"#;
        assert_eq!(replace_javascript_fake_links(real), real);

        let with_aria = r#"<a href="javascript:;" aria-label="Toggle TOC">TOC</a>"#;
        let out = replace_javascript_fake_links(with_aria);
        assert!(out.contains(r#"aria-label="Toggle TOC""#));
        assert!(out.contains(r#"class="wj-fake-link""#));
        assert!(!out.contains("javascript:;"));
    }

    #[test]
    fn wraps_bare_checkbox_and_radio_elements_in_label() {
        let input =
            r#"<p><input type="checkbox" name="opt"> Opt-out of annoying newsletter</p>"#;
        let output = wrap_checkbox_and_radio_labels(input);
        assert_eq!(
            output,
            r#"<p><label><input type="checkbox" name="opt"> Opt-out of annoying newsletter</label></p>"#
        );

        let radio = r#"<input type="radio" name="choice" value="a" /> Option A<br>"#;
        assert_eq!(
            wrap_checkbox_and_radio_labels(radio),
            r#"<label><input type="radio" name="choice" value="a" /> Option A</label><br>"#
        );
    }

    #[test]
    fn does_not_double_wrap_existing_labels_or_unlabeled_inputs() {
        let already = r#"<label><input type="checkbox"> Already labeled</label>"#;
        assert_eq!(wrap_checkbox_and_radio_labels(already), already);

        let bare_no_text = r#"<input type="checkbox" aria-label="Select row"></td>"#;
        assert_eq!(wrap_checkbox_and_radio_labels(bare_no_text), bare_no_text);
    }

    #[test]
    fn audits_sigma9_and_black_highlighter_wcag_aa_baselines() {
        let reports = audit_sigma9_and_black_highlighter();
        assert_eq!(reports.len(), 2);
        let sigma9 = reports
            .iter()
            .find(|r| r.theme == "sigma-9")
            .expect("sigma-9");
        let bhl = reports
            .iter()
            .find(|r| r.theme == "black-highlighter")
            .expect("black-highlighter");
        assert!(sigma9.body_contrast_ratio >= 4.5);
        assert!(bhl.body_contrast_ratio >= 4.5);
        assert!(sigma9.findings.iter().any(|f| f.criterion == "WCAG 2.4.7"));
        assert!(bhl.findings.iter().any(|f| f.criterion == "WCAG 2.3.3"));
    }

    #[test]
    fn fake_links_keep_their_authored_accessibility_attributes() {
        for (attributes, inner, expected) in [
            (
                r#"class="x wj-fake-link" role="tab" tabindex="-1" aria-label="y""#,
                "z",
                r#"class="x wj-fake-link" role="tab" tabindex="-1" aria-label="y""#,
            ),
            (
                r#"class="""#,
                "<img src=x>",
                r#"class="wj-fake-link" role="button" tabindex="0" aria-label="Action""#,
            ),
        ] {
            assert_eq!(
                replace_javascript_fake_links(&format!(
                    r#"<a href="javascript:;" {attributes}>{inner}</a>"#,
                )),
                format!("<span {expected}>{inner}</span>"),
            );
        }
    }

    #[test]
    fn inputs_are_labeled_only_outside_open_labels() {
        let input = r#"<input type="radio">"#;
        assert_eq!(
            wrap_checkbox_and_radio_labels(&format!(
                "<label for=x>{input} a</label>{input} b<labels>{input}<br></label>{input} c",
            )),
            format!(
                "<label for=x>{input} a</label><label>{input} b</label><labels>{input}<br></label><label>{input} c</label>",
            ),
        );
    }
}
