use wikidot_normalize::normalize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikitextRewriteResult {
    pub updated_wikitext: String,
    pub include_replacements: usize,
    pub link_replacements: usize,
    pub total_replacements: usize,
}

fn canonical_slug(raw: &str) -> String {
    let mut normalized = raw.trim().to_string();
    normalize(&mut normalized);
    normalized
}

fn is_external_target(target: &str) -> bool {
    let trimmed = target.trim();
    trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("//")
}

fn find_case_insensitive_end_tag(
    haystack: &str,
    start: usize,
    tag: &str,
) -> Option<usize> {
    let lower = haystack[start..].to_ascii_lowercase();
    let needle = format!("[[/{tag}]]");
    lower.find(&needle).map(|rel| start + rel + needle.len())
}

fn matches_literal_open(rest: &str, tag: &str) -> bool {
    let prefix = format!("[[{tag}");
    if !rest
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|slice| slice.eq_ignore_ascii_case(prefix.as_bytes()))
    {
        return false;
    }
    let after = &rest[prefix.len()..];
    matches!(after.chars().next(), Some(']' | ' ' | '\t' | '\n' | '\r'))
}

/// Rewrites local `[[include ...]]`, `[[[...]]]`, and `[/slug ...]` references
/// from `old_slug` to `new_slug` while skipping literal regions (`@@...@@`,
/// `[[code]]...[[/code]]`, `[[html]]...[[/html]]`) and cross-site references.
pub fn rewrite_page_references(
    wikitext: &str,
    old_slug: &str,
    new_slug: &str,
    current_site_slug: Option<&str>,
) -> WikitextRewriteResult {
    let old_canonical = canonical_slug(old_slug);
    let new_canonical = canonical_slug(new_slug);
    if old_canonical.is_empty()
        || new_canonical.is_empty()
        || old_canonical == new_canonical
    {
        return WikitextRewriteResult {
            updated_wikitext: wikitext.to_string(),
            include_replacements: 0,
            link_replacements: 0,
            total_replacements: 0,
        };
    }

    let current_site_normalized = current_site_slug.map(|s| {
        let mut normalized = s.trim().to_string();
        normalize(&mut normalized);
        normalized
    });

    let mut out = String::with_capacity(wikitext.len());
    let mut include_replacements = 0usize;
    let mut link_replacements = 0usize;
    let mut pos = 0usize;
    let bytes = wikitext.as_bytes();

    while pos < wikitext.len() {
        let rest = &wikitext[pos..];

        if rest.starts_with("@@")
            && let Some(end_rel) = rest[2..].find("@@")
        {
            let end = pos + 2 + end_rel + 2;
            out.push_str(&wikitext[pos..end]);
            pos = end;
            continue;
        }

        if rest.starts_with("[[") {
            if matches_literal_open(rest, "code")
                && let Some(end) =
                    find_case_insensitive_end_tag(wikitext, pos + 6, "code")
            {
                out.push_str(&wikitext[pos..end]);
                pos = end;
                continue;
            }
            if matches_literal_open(rest, "html")
                && let Some(end) =
                    find_case_insensitive_end_tag(wikitext, pos + 6, "html")
            {
                out.push_str(&wikitext[pos..end]);
                pos = end;
                continue;
            }
        }

        if rest.starts_with("[[[")
            && let Some(close_rel) = rest[3..].find("]]]")
        {
            let inner = &rest[3..3 + close_rel];
            if let Some(rewritten_inner) =
                rewrite_triple_bracket_inner(inner, &old_canonical, &new_canonical)
            {
                out.push_str("[[[");
                out.push_str(&rewritten_inner);
                out.push_str("]]]");
                link_replacements += 1;
            } else {
                out.push_str(&rest[..3 + close_rel + 3]);
            }
            pos += 3 + close_rel + 3;
            continue;
        }

        if rest.len() >= 10
            && rest
                .as_bytes()
                .get(..9)
                .is_some_and(|slice| slice.eq_ignore_ascii_case(b"[[include"))
            && matches!(rest.as_bytes()[9], b' ' | b'\t' | b'\n' | b'\r')
            && let Some(close_rel) = rest[9..].find("]]")
        {
            let prefix = &rest[..9];
            let body = &rest[9..9 + close_rel];
            if let Some(rewritten_body) = rewrite_include_body(
                body,
                &old_canonical,
                &new_canonical,
                current_site_normalized.as_deref(),
            ) {
                out.push_str(prefix);
                out.push_str(&rewritten_body);
                out.push_str("]]");
                include_replacements += 1;
            } else {
                out.push_str(&rest[..9 + close_rel + 2]);
            }
            pos += 9 + close_rel + 2;
            continue;
        }

        if bytes[pos] == b'['
            && !rest.starts_with("[[")
            && let Some(close_rel) = rest[1..].find(']')
        {
            let inner = &rest[1..1 + close_rel];
            if !inner.contains('\n')
                && let Some(rewritten_inner) =
                    rewrite_single_bracket_inner(inner, &old_canonical, &new_canonical)
            {
                out.push('[');
                out.push_str(&rewritten_inner);
                out.push(']');
                link_replacements += 1;
                pos += 1 + close_rel + 1;
                continue;
            }
        }

        let ch = rest.chars().next().expect("pos < wikitext.len()");
        out.push(ch);
        pos += ch.len_utf8();
    }

    WikitextRewriteResult {
        updated_wikitext: out,
        include_replacements,
        link_replacements,
        total_replacements: include_replacements + link_replacements,
    }
}

fn rewrite_include_body(
    body: &str,
    old_canonical: &str,
    new_canonical: &str,
    current_site_normalized: Option<&str>,
) -> Option<String> {
    let leading_ws_len = body.len() - body.trim_start().len();
    let after_ws = &body[leading_ws_len..];
    let target_len = after_ws
        .find(|ch: char| ch.is_whitespace() || ch == '|')
        .unwrap_or(after_ws.len());
    let raw_target = &after_ws[..target_len];
    let tail = &after_ws[target_len..];

    if raw_target.is_empty() {
        return None;
    }

    let (site_prefix, page_part) = if let Some(after_colon) = raw_target.strip_prefix(':')
    {
        let sep = after_colon.find(':')?;
        let site_raw = &after_colon[..sep];
        let mut site_norm = site_raw.to_string();
        normalize(&mut site_norm);
        if current_site_normalized != Some(site_norm.as_str()) {
            return None;
        }
        (Some(&raw_target[..1 + sep + 1]), &after_colon[sep + 1..])
    } else {
        (None, raw_target)
    };

    if canonical_slug(page_part) != old_canonical {
        return None;
    }

    let mut rewritten = String::with_capacity(body.len() + new_canonical.len());
    rewritten.push_str(&body[..leading_ws_len]);
    if let Some(prefix) = site_prefix {
        rewritten.push_str(prefix);
    }
    rewritten.push_str(new_canonical);
    rewritten.push_str(tail);
    Some(rewritten)
}

fn rewrite_triple_bracket_inner(
    inner: &str,
    old_canonical: &str,
    new_canonical: &str,
) -> Option<String> {
    let (target_part, label_part) = match inner.find('|') {
        Some(idx) => (&inner[..idx], Some(&inner[idx..])),
        None => (inner, None),
    };

    let leading_ws_len = target_part.len() - target_part.trim_start().len();
    let trimmed_start = &target_part[leading_ws_len..];
    let trailing_ws_len = trimmed_start.len() - trimmed_start.trim_end().len();
    let core = &trimmed_start[..trimmed_start.len() - trailing_ws_len];
    let trailing_ws = &trimmed_start[trimmed_start.len() - trailing_ws_len..];

    let (star_prefix, without_star) = match core.strip_prefix('*') {
        Some(rest) => ("*", rest),
        None => ("", core),
    };

    if is_external_target(without_star) || without_star.starts_with(':') {
        return None;
    }

    let (slug_part, anchor_part) = match without_star.find('#') {
        Some(idx) => (&without_star[..idx], &without_star[idx..]),
        None => (without_star, ""),
    };

    if canonical_slug(slug_part) != old_canonical {
        return None;
    }

    let mut rewritten = String::with_capacity(inner.len() + new_canonical.len());
    rewritten.push_str(&target_part[..leading_ws_len]);
    rewritten.push_str(star_prefix);
    rewritten.push_str(new_canonical);
    rewritten.push_str(anchor_part);
    rewritten.push_str(trailing_ws);
    if let Some(label) = label_part {
        rewritten.push_str(label);
    }
    Some(rewritten)
}

fn rewrite_single_bracket_inner(
    inner: &str,
    old_canonical: &str,
    new_canonical: &str,
) -> Option<String> {
    let (star_prefix, rest) = match inner.strip_prefix('*') {
        Some(after) => ("*", after),
        None => ("", inner),
    };
    let after_slash = rest.strip_prefix('/')?;
    if after_slash.starts_with('/') {
        return None;
    }

    let sep_idx = after_slash.find(|ch: char| ch.is_whitespace())?;
    let url_part = &after_slash[..sep_idx];
    let label_tail = &after_slash[sep_idx..];

    let (slug_part, anchor_part) = match url_part.find('#') {
        Some(idx) => (&url_part[..idx], &url_part[idx..]),
        None => (url_part, ""),
    };

    if canonical_slug(slug_part) != old_canonical {
        return None;
    }

    let mut rewritten = String::with_capacity(inner.len() + new_canonical.len());
    rewritten.push_str(star_prefix);
    rewritten.push('/');
    rewritten.push_str(new_canonical);
    rewritten.push_str(anchor_part);
    rewritten.push_str(label_tail);
    Some(rewritten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_category_is_dropped_in_every_spelling() {
        for (raw, canonical) in [
            ("_default:old-slug", "old-slug"),
            (" _DEFAULT:Old Slug ", "old-slug"),
            ("/_default:old-slug", "old-slug"),
            ("_default::old-slug", "old-slug"),
            ("_default: old-slug", "old-slug"),
            ("\u{ff3f}default\u{ff1a}old-slug", "old-slug"),
            ("_default:_template", "_template"),
            ("scp:old-slug", "scp:old-slug"),
        ] {
            assert_eq!(canonical_slug(raw), canonical, "{raw}");
        }
    }

    #[test]
    fn rewrites_includes_preserving_arguments_and_ignoring_cross_site() {
        let src = "\
[[include old-slug]]
[[include old-slug
|var=1
|other=2
]]
[[include :scp-wiki:old-slug]]
[[include :other-site:old-slug]]
[[include _default:old-slug]]
[[include old-slug-2]]
";
        let res = rewrite_page_references(src, "old-slug", "new-slug", Some("scp-wiki"));
        assert_eq!(res.include_replacements, 4);
        assert_eq!(res.link_replacements, 0);
        assert!(res.updated_wikitext.contains("[[include new-slug]]"));
        assert!(
            res.updated_wikitext
                .contains("[[include new-slug\n|var=1\n|other=2\n]]")
        );
        assert!(
            res.updated_wikitext
                .contains("[[include :scp-wiki:new-slug]]")
        );
        assert!(
            res.updated_wikitext
                .contains("[[include :other-site:old-slug]]")
        );
        assert!(res.updated_wikitext.contains("[[include old-slug-2]]"));
    }

    #[test]
    fn rewrites_triple_and_single_bracket_links_with_anchors_and_labels() {
        let src = "\
See [[[Old Slug]]], [[[old-slug | Click here]]], [[[*old-slug#section | Jump]]], \
[/old-slug relative], [*/old-slug#top top], [/old-slug-extra keep], \
and [[[https://example.com/old-slug | ext]]].";
        let res = rewrite_page_references(src, "old-slug", "new-slug", None);
        assert_eq!(res.include_replacements, 0);
        assert_eq!(res.link_replacements, 5);
        assert!(res.updated_wikitext.contains("[[[new-slug]]]"));
        assert!(res.updated_wikitext.contains("[[[new-slug | Click here]]]"));
        assert!(
            res.updated_wikitext
                .contains("[[[*new-slug#section | Jump]]]")
        );
        assert!(res.updated_wikitext.contains("[/new-slug relative]"));
        assert!(res.updated_wikitext.contains("[*/new-slug#top top]"));
        assert!(res.updated_wikitext.contains("[/old-slug-extra keep]"));
        assert!(
            res.updated_wikitext
                .contains("[[[https://example.com/old-slug | ext]]]")
        );
    }

    #[test]
    fn skips_verbatim_code_and_html_blocks() {
        let src = "\
@@[[[old-slug]]]@@
[[code]]
[[include old-slug]]
[[/code]]
[[html]]
[/old-slug text]
[[/html]]
[[[old-slug]]]";
        let res = rewrite_page_references(src, "old-slug", "new-slug", None);
        assert_eq!(res.total_replacements, 1);
        assert!(res.updated_wikitext.contains("@@[[[old-slug]]]@@"));
        assert!(
            res.updated_wikitext
                .contains("[[code]]\n[[include old-slug]]\n[[/code]]")
        );
        assert!(
            res.updated_wikitext
                .contains("[[html]]\n[/old-slug text]\n[[/html]]")
        );
        assert!(res.updated_wikitext.ends_with("[[[new-slug]]]"));
    }

    #[test]
    fn rewrites_links_around_multibyte_utf8_without_panicking() {
        let src = "a日本語テスト [[日本語]] [[[old-slug]]]";
        let res = rewrite_page_references(src, "old-slug", "new-slug", None);
        assert_eq!(res.link_replacements, 1);
        assert_eq!(
            res.updated_wikitext,
            "a日本語テスト [[日本語]] [[[new-slug]]]"
        );
    }

    #[test]
    fn references_that_do_not_name_the_page_are_left_alone() {
        let src = "[[include |old-slug=1]] [[[other | old-slug]]] [//old-slug text] [/other old-slug]";
        let res = rewrite_page_references(src, "old-slug", "new-slug", None);
        assert_eq!(res.total_replacements, 0);
        assert_eq!(res.updated_wikitext, src);
    }

    #[test]
    fn a_rename_that_keeps_or_lacks_a_slug_rewrites_nothing() {
        let src = "[[[old-slug]]]";
        for (old, new) in [
            ("old-slug", "_default:Old Slug"),
            ("", "new"),
            ("old-slug", "!"),
        ] {
            assert_eq!(
                rewrite_page_references(src, old, new, None),
                WikitextRewriteResult {
                    updated_wikitext: src.to_owned(),
                    include_replacements: 0,
                    link_replacements: 0,
                    total_replacements: 0,
                }
            );
        }
    }
}
