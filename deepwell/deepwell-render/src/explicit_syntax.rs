/*
 * services/render/explicit_syntax.rs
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalizeOptions {
    pub canonicalize_user_avatar: bool,
    pub canonicalize_block_paragraphs: bool,
    pub canonicalize_image_alignment: bool,
}

impl Default for CanonicalizeOptions {
    fn default() -> Self {
        Self {
            canonicalize_user_avatar: true,
            canonicalize_block_paragraphs: true,
            canonicalize_image_alignment: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalizeResult {
    pub output: String,
    pub replacements: usize,
}

fn transform_segment(
    segment: &str,
    options: &CanonicalizeOptions,
    count: &mut usize,
) -> String {
    static USER_AVATAR_RE: OnceLock<Regex> = OnceLock::new();
    static BLOCK_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    static BLOCK_CLOSE_RE: OnceLock<Regex> = OnceLock::new();
    static IMAGE_ALIGN_RE: OnceLock<Regex> = OnceLock::new();

    let mut out = segment.to_owned();

    if options.canonicalize_user_avatar {
        let re = USER_AVATAR_RE.get_or_init(|| {
            Regex::new(r"\[\[\*user\s+([^\]]+?)\]\]").expect("valid *user regex")
        });
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                *count += 1;
                let inner = caps[1].trim();
                if inner.contains("avatar=") {
                    format!("[[user {inner}]]")
                } else {
                    format!(r#"[[user {inner} avatar="true"]]"#)
                }
            })
            .into_owned();
    }

    if options.canonicalize_block_paragraphs {
        let open_re = BLOCK_OPEN_RE.get_or_init(|| {
            Regex::new(r"\[\[(div|span)_(|\s+[^\]]*)\]\]")
                .expect("valid block_ open regex")
        });
        let close_re = BLOCK_CLOSE_RE.get_or_init(|| {
            Regex::new(r"\[\[/(div|span)_\]\]").expect("valid block_ close regex")
        });

        out = open_re
            .replace_all(&out, |caps: &Captures<'_>| {
                *count += 1;
                let tag = &caps[1];
                let rest = caps[2].trim();
                if rest.is_empty() {
                    format!(r#"[[{tag} paragraphs="false"]]"#)
                } else if rest.contains("paragraphs=") {
                    format!("[[{tag} {rest}]]")
                } else {
                    format!(r#"[[{tag} {rest} paragraphs="false"]]"#)
                }
            })
            .into_owned();

        out = close_re
            .replace_all(&out, |caps: &Captures<'_>| {
                *count += 1;
                format!("[[/{}]]", &caps[1])
            })
            .into_owned();
    }

    if options.canonicalize_image_alignment {
        let img_re = IMAGE_ALIGN_RE.get_or_init(|| {
            Regex::new(r"\[\[([=<>])image\s+([^\]]+?)\]\]")
                .expect("valid aligned image regex")
        });
        out = img_re
            .replace_all(&out, |caps: &Captures<'_>| {
                *count += 1;
                let align = match &caps[1] {
                    "<" => "left",
                    ">" => "right",
                    _ => "center",
                };
                let inner = caps[2].trim();
                if inner.contains("align=") {
                    format!("[[image {inner}]]")
                } else {
                    format!(r#"[[image {inner} align="{align}"]]"#)
                }
            })
            .into_owned();
    }

    out
}

/// Canonicalizes legacy FTML shorthand syntax (`[[*user]]`, `[[div_]]`,
/// `[[=image]]`) into explicit named parameters while leaving `[[code]]`,
/// `[[html]]`, and `@@...@@` literal regions untouched.
pub fn canonicalize_wikitext(
    input: &str,
    options: &CanonicalizeOptions,
) -> CanonicalizeResult {
    static PROTECTED_RE: OnceLock<Regex> = OnceLock::new();
    let protected_re = PROTECTED_RE.get_or_init(|| {
        Regex::new(r"(?is)\[\[code(?:\s+[^\]]*)?\]\].*?\[\[/code\]\]|\[\[html\]\].*?\[\[/html\]\]|@@.*?@@")
            .expect("valid protected span regex")
    });

    let mut out = String::with_capacity(input.len() + 32);
    let mut last = 0usize;
    let mut replacements = 0usize;

    for mat in protected_re.find_iter(input) {
        out.push_str(&transform_segment(
            &input[last..mat.start()],
            options,
            &mut replacements,
        ));
        out.push_str(mat.as_str());
        last = mat.end();
    }
    out.push_str(&transform_segment(
        &input[last..],
        options,
        &mut replacements,
    ));

    CanonicalizeResult {
        output: out,
        replacements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_user_div_span_and_aligned_images() {
        let input = concat!(
            "[[*user DrGears]]\n",
            "[[div_ class=\"box\"]]Hello[[/div_]]\n",
            "[[=image photo.png width=\"300px\"]]"
        );
        let res = canonicalize_wikitext(input, &CanonicalizeOptions::default());
        assert_eq!(
            res.output,
            concat!(
                "[[user DrGears avatar=\"true\"]]\n",
                "[[div class=\"box\" paragraphs=\"false\"]]Hello[[/div]]\n",
                "[[image photo.png width=\"300px\" align=\"center\"]]"
            )
        );
        assert_eq!(res.replacements, 4);

        let second = canonicalize_wikitext(&res.output, &CanonicalizeOptions::default());
        assert_eq!(second.output, res.output);
        assert_eq!(second.replacements, 0);
    }

    #[test]
    fn preserves_code_html_and_literal_spans() {
        let input = "[[code]][[*user demo]][[/code]] @@[[div_]]@@ [[*user live]]";
        let res = canonicalize_wikitext(input, &CanonicalizeOptions::default());
        assert_eq!(
            res.output,
            "[[code]][[*user demo]][[/code]] @@[[div_]]@@ [[user live avatar=\"true\"]]"
        );
        assert_eq!(res.replacements, 1);
    }

    #[test]
    fn explicit_attributes_are_not_overridden() {
        for (source, expected) in [
            (
                "[[*user roku avatar=\"false\"]]",
                "[[user roku avatar=\"false\"]]",
            ),
            (
                "[[div_]]x[[/div_]]",
                "[[div paragraphs=\"false\"]]x[[/div]]",
            ),
            (
                "[[span_ paragraphs=\"true\"]]x[[/span_]]",
                "[[span paragraphs=\"true\"]]x[[/span]]",
            ),
            ("[[<image a.png]]", "[[image a.png align=\"left\"]]"),
            ("[[>image a.png]]", "[[image a.png align=\"right\"]]"),
            ("[[=image a.png]]", "[[image a.png align=\"center\"]]"),
            (
                "[[=image a.png align=\"left\"]]",
                "[[image a.png align=\"left\"]]",
            ),
        ] {
            assert_eq!(
                canonicalize_wikitext(source, &CanonicalizeOptions::default()).output,
                expected,
                "{source}",
            );
        }
    }

    #[test]
    fn disabled_rules_leave_the_source_alone() {
        let input = "[[*user roku]] [[div_]]a[[/div_]] [[=image a.png]]";
        let result = canonicalize_wikitext(
            input,
            &CanonicalizeOptions {
                canonicalize_user_avatar: false,
                canonicalize_block_paragraphs: false,
                canonicalize_image_alignment: false,
            },
        );
        assert_eq!(result.output, input);
        assert_eq!(result.replacements, 0);
    }
}
