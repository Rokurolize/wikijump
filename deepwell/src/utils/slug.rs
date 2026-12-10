/*
 * utils/slug.rs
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

use crate::utils::replace_in_place;
use wikidot_normalize::normalize;

pub fn normalize_slug_without_category_separator<S: Into<String>>(name: S) -> String {
    let mut slug = name.into();
    replace_in_place(&mut slug, ":", "-");
    normalize(&mut slug);
    slug
}

pub fn normalize_page_slug<S: Into<String>>(name: S) -> String {
    let mut slug = name.into();
    normalize(&mut slug);
    slug
}

/// Canonicalizes a URL path by collapsing consecutive `/` runs into a single
/// `/` and stripping trailing `/` characters (preserving root `"/"`).
pub fn normalize_url_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut prev_slash = false;
    for ch in path.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push('/');
                prev_slash = true;
            }
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// Canonicalizes a full HTTP(S) URL or path by collapsing repeated `/` runs
/// and stripping trailing `/` from the path component while preserving scheme,
/// authority, query string, and fragment.
pub fn normalize_wiki_url(url: &str) -> String {
    let (before_frag, frag) = match url.find('#') {
        Some(idx) => (&url[..idx], Some(&url[idx..])),
        None => (url, None),
    };
    let (before_query, query) = match before_frag.find('?') {
        Some(idx) => (&before_frag[..idx], Some(&before_frag[idx..])),
        None => (before_frag, None),
    };

    let normalized_base = if let Some(scheme_end) = before_query.find("://") {
        let authority_start = scheme_end + 3;
        if let Some(rel_path) = before_query[authority_start..].find('/') {
            let path_start = authority_start + rel_path;
            let prefix = &before_query[..path_start];
            let path = normalize_url_path(&before_query[path_start..]);
            if path == "/" {
                prefix.to_owned()
            } else {
                format!("{prefix}{path}")
            }
        } else {
            before_query.to_owned()
        }
    } else {
        normalize_url_path(before_query)
    };

    let mut result = normalized_base;
    if let Some(q) = query {
        result.push_str(q);
    }
    if let Some(f) = frag {
        result.push_str(f);
    }
    result
}

/// Whether a user-supplied page slug is a full URL rather than a page name.
///
/// Wikidot normalization flattens a pasted URL into an ordinary-looking slug
/// (`https://example.com/scp-001` becomes `https-example-com-scp-001`), so
/// page creation and rename paths reject these before normalizing them. The
/// scheme is matched case-insensitively after leading whitespace, because
/// that is how a pasted URL reaches a form field.
pub fn is_url_slug(slug: &str) -> bool {
    let slug = slug.trim_start();

    slug.get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
        || slug
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
}

mod confusables;

use self::confusables::CONFUSABLE_SKELETON_MAP;

pub fn confusable_skeleton(value: &str) -> String {
    let mut skeleton = String::with_capacity(value.len());
    for ch in value.chars().flat_map(char::to_lowercase) {
        match CONFUSABLE_SKELETON_MAP
            .binary_search_by_key(&ch, |&(lookalike, _)| lookalike)
        {
            Ok(index) => skeleton.push_str(CONFUSABLE_SKELETON_MAP[index].1),
            Err(_) => skeleton.push(ch),
        }
    }
    skeleton
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SlugScript {
    Latin,
    Cyrillic,
    Greek,
    Armenian,
    Cherokee,
    Cjk,
    OtherNonLatin,
}

fn classify_char_script(ch: char) -> Option<SlugScript> {
    if !ch.is_alphabetic() {
        return None;
    }
    let cp = ch as u32;
    Some(match cp {
        0x0041..=0x007A
        | 0x00C0..=0x024F
        | 0x1E00..=0x1EFF
        | 0x2C60..=0x2C7F
        | 0xA720..=0xA7FF => SlugScript::Latin,
        0x0400..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => SlugScript::Cyrillic,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => SlugScript::Greek,
        0x0530..=0x058F => SlugScript::Armenian,
        0x13A0..=0x13FF | 0xAB70..=0xABBF => SlugScript::Cherokee,
        0x3040..=0x30FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0xFF66..=0xFF9D => SlugScript::Cjk,
        _ => SlugScript::OtherNonLatin,
    })
}

pub fn detect_slug_scripts(value: &str) -> Vec<SlugScript> {
    let mut scripts = Vec::new();
    for ch in value.chars() {
        if let Some(script) = classify_char_script(ch)
            && !scripts.contains(&script)
        {
            scripts.push(script);
        }
    }
    scripts
}

/// Returns true when two distinct non-empty slugs share the same UTS #39 confusable skeleton.
pub fn are_slugs_confusable(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() || a == b {
        return false;
    }
    confusable_skeleton(a) == confusable_skeleton(b)
}

/// Returns true when a slug mixes homoglyph-prone scripts (Latin with Cyrillic, Greek,
/// Armenian, or Cherokee, or two of those non-Latin scripts with each other).
pub fn is_mixed_script_confusable(value: &str) -> bool {
    let scripts = detect_slug_scripts(value);
    let homoglyph_script_count = scripts
        .iter()
        .filter(|script| {
            matches!(
                script,
                SlugScript::Latin
                    | SlugScript::Cyrillic
                    | SlugScript::Greek
                    | SlugScript::Armenian
                    | SlugScript::Cherokee
            )
        })
        .count();
    homoglyph_script_count >= 2
}

/// Returns true when a slug contains non-ASCII letters whose confusable skeleton collapses
/// entirely to ASCII, which can spoof an ASCII Latin slug even within a single script.
pub fn is_whole_script_ascii_confusable(value: &str) -> bool {
    let has_non_ascii_alpha =
        value.chars().any(|ch| !ch.is_ascii() && ch.is_alphabetic());
    if !has_non_ascii_alpha {
        return false;
    }
    let skeleton = confusable_skeleton(value);
    !skeleton.is_empty() && skeleton.is_ascii()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfusableSlugAssessment {
    pub slug: String,
    pub skeleton: String,
    pub scripts: Vec<SlugScript>,
    pub mixed_script_suspicious: bool,
    pub whole_script_ascii_confusable: bool,
    pub confusable_with: Vec<String>,
    pub requires_quarantine: bool,
}

pub fn assess_slug_confusability<'a, I>(
    slug: &str,
    existing_slugs: I,
) -> ConfusableSlugAssessment
where
    I: IntoIterator<Item = &'a str>,
{
    let skeleton = confusable_skeleton(slug);
    let scripts = detect_slug_scripts(slug);
    let mixed_script_suspicious = is_mixed_script_confusable(slug);
    let whole_script_ascii_confusable = is_whole_script_ascii_confusable(slug);
    let mut confusable_with = Vec::new();

    if !slug.is_empty() {
        for existing in existing_slugs {
            if existing != slug && confusable_skeleton(existing) == skeleton {
                confusable_with.push(existing.to_string());
            }
        }
    }

    let requires_quarantine = !confusable_with.is_empty() || mixed_script_suspicious;

    ConfusableSlugAssessment {
        slug: slug.to_string(),
        skeleton,
        scripts,
        mixed_script_suspicious,
        whole_script_ascii_confusable,
        confusable_with,
        requires_quarantine,
    }
}

#[test]
fn confusable_skeleton_maps_cyrillic_and_greek_lookalikes() {
    assert_eq!(confusable_skeleton("sectest-\u{435}ve"), "sectest-eve");
    assert_eq!(confusable_skeleton("sectest-\u{415}ve"), "sectest-eve");
    assert_eq!(confusable_skeleton("\u{3B1}\u{3C1}\u{3C4}"), "apt");
    assert_eq!(confusable_skeleton("\u{440}\u{430}\u{441}"), "pac");
}

#[test]
fn confusable_skeleton_maps_previously_unmapped_lookalikes() {
    assert_eq!(confusable_skeleton("cycle2-\u{432}ob"), "cycle2-bob");
    assert_eq!(confusable_skeleton("cycle2-\u{412}en"), "cycle2-ben");
    assert_eq!(confusable_skeleton("cycle2-\u{454}ve"), "cycle2-eve");
    assert_eq!(confusable_skeleton("cycle2-\u{4af}ara"), "cycle2-yara");
    assert_eq!(confusable_skeleton("cycle2-m0do"), "cycle2-modo");
    assert_eq!(confusable_skeleton("user1"), "userl");
    assert_eq!(confusable_skeleton("\u{3c3}"), "o");
    assert_eq!(confusable_skeleton("\u{585}"), "o");
    assert_eq!(confusable_skeleton("\u{43d}"), "h");
    assert_eq!(confusable_skeleton("\u{3c0}"), "n");
}

#[test]
fn confusable_skeleton_map_matches_the_pinned_dataset() {
    assert_eq!(confusables::CONFUSABLES_DATASET_ENTRIES, 6355);
    assert_eq!(CONFUSABLE_SKELETON_MAP.len(), 6074);
    assert!(
        CONFUSABLE_SKELETON_MAP
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0)
    );
}

#[test]
fn confusable_skeleton_leaves_other_characters_alone() {
    assert_eq!(confusable_skeleton("plain-name_2"), "plain-name_2");
    assert_eq!(confusable_skeleton("PLAIN"), "plain");
    assert_eq!(confusable_skeleton("\u{434}mitry"), "\u{434}mitry");
    assert_eq!(confusable_skeleton(""), "");
}

#[test]
fn are_slugs_confusable_detects_homoglyph_impersonation() {
    assert!(are_slugs_confusable("jane", "j\u{430}ne"));
    assert!(are_slugs_confusable("scp-001", "scp-oo1"));
    assert!(!are_slugs_confusable("jane", "jane"));
    assert!(!are_slugs_confusable("jane", "john"));
    assert!(!are_slugs_confusable("", ""));
}

#[test]
fn mixed_script_confusable_flags_latin_cyrillic_and_allows_benign_cjk() {
    assert!(is_mixed_script_confusable("j\u{430}ne"));
    assert!(is_mixed_script_confusable("scp-\u{3b1}lpha"));
    assert!(!is_mixed_script_confusable("jane"));
    assert!(!is_mixed_script_confusable("scp-\u{8ca1}\u{56e3}"));
    assert!(!is_mixed_script_confusable(
        "\u{441}\u{442}\u{430}\u{442}\u{44c}\u{44f}"
    ));
}

#[test]
fn whole_script_ascii_confusable_detects_all_cyrillic_ascii_spoof() {
    assert!(is_whole_script_ascii_confusable(
        "\u{440}\u{430}\u{441}\u{435}"
    ));
    assert!(!is_whole_script_ascii_confusable("pace"));
    assert!(!is_whole_script_ascii_confusable(
        "\u{441}\u{442}\u{430}\u{442}\u{44c}\u{44f}"
    ));
}

#[test]
fn assess_slug_confusability_aggregates_collisions_and_quarantine_flag() {
    let assessment = assess_slug_confusability("j\u{430}ne", ["jane", "admin", "bob"]);
    assert_eq!(assessment.skeleton, "jane");
    assert!(assessment.mixed_script_suspicious);
    assert!(assessment.whole_script_ascii_confusable);
    assert_eq!(assessment.confusable_with, vec!["jane".to_string()]);
    assert!(assessment.requires_quarantine);

    let clean = assess_slug_confusability("scp-173", ["scp-001", "scp-682"]);
    assert!(!clean.mixed_script_suspicious);
    assert!(clean.confusable_with.is_empty());
    assert!(!clean.requires_quarantine);
}

/// Resolve only the page URL aliases observed in Wikidot's public router.
///
/// This intentionally does not use `normalize_page_slug`: that function also
/// applies Unicode compatibility normalization and rewrites arbitrary
/// punctuation, which is too broad for resolving an incoming URL to stored
/// content. The caller checks for an exact stored slug first, then looks up
/// this alias and applies the resolved page's normal permission checks.
/// Source authority: SCP-Wiki anonymous HTTP observations documented in #2168.
pub fn observed_wikidot_page_url_alias(slug: &str) -> Option<String> {
    if slug.is_empty() || !slug.is_ascii() {
        return None;
    }

    // Wikidot also accepts a *single trailing tab* after a page slug. Do
    // not apply generic control-character trimming to incoming routes; an
    // interior tab, CR/LF or a second trailing tab has no verified alias
    // behavior and must remain unresolved.
    let (without_tab, trailing_tab) = if let Some(without_tab) = slug.strip_suffix('\t') {
        if without_tab.contains('\t') || without_tab.ends_with([' ', '.', '_', '-']) {
            return None;
        }
        (without_tab, true)
    } else {
        if slug.contains('\t') {
            return None;
        }
        (slug, false)
    };
    let input = without_tab
        .trim_end_matches([' ', '.'])
        .to_ascii_lowercase();
    if input.is_empty() {
        return None;
    }
    if matches!(
        input.as_str(),
        "forum" | "local--files" | "local--code" | "_admin"
    ) {
        return None;
    }

    let chars: Vec<_> = input.chars().collect();
    let mut colon_count = 0;
    let mut canonical = String::with_capacity(input.len());
    let mut at_segment_start = true;
    let mut observed_punctuation_aliases = usize::from(trailing_tab);
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        match ch {
            ':' => {
                colon_count += 1;
                at_segment_start = true;
                canonical.push(ch);
            }
            'a'..='z' | '0'..='9' => {
                canonical.push(ch);
                at_segment_start = false;
            }
            '-' => {
                let run_end = chars[index..]
                    .iter()
                    .position(|next| *next != '-')
                    .map_or(chars.len(), |offset| index + offset);
                let run_length = run_end - index;

                // Source HTTP observations confirm internal two- and three-
                // hyphen runs and one trailing hyphen. Longer, leading, and
                // trailing repeated runs remain unresolved.
                if at_segment_start
                    || run_length > 3
                    || (run_length > 1 && run_end == chars.len())
                    || (run_length > 1
                        && !matches!(chars.get(run_end), Some('a'..='z' | '0'..='9')))
                {
                    return None;
                }

                if run_length > 1 {
                    observed_punctuation_aliases += 1;
                }

                canonical.push('-');
                at_segment_start = false;
                index = run_end - 1;
            }
            '+' | '.' => {
                if at_segment_start
                    || canonical.ends_with('-')
                    || !matches!(chars.get(index + 1), Some('a'..='z' | '0'..='9'))
                {
                    return None;
                }
                observed_punctuation_aliases += 1;
                canonical.push('-');
                at_segment_start = false;
            }
            '_' => {
                // A final underscore was independently observed to behave
                // like a final hyphen. Keep leading underscores, used by
                // hidden pages, and internal underscores distinct.
                if index + 1 == chars.len()
                    && !at_segment_start
                    && matches!(
                        chars.get(index.wrapping_sub(1)),
                        Some('a'..='z' | '0'..='9')
                    )
                {
                    observed_punctuation_aliases += 1;
                } else if index + 1 == chars.len() && !at_segment_start {
                    return None;
                } else {
                    canonical.push(if at_segment_start { '_' } else { '-' });
                }
                at_segment_start = false;
            }
            ' ' => {
                // Only one internal ASCII space between ordinary slug
                // segments is observed. Do not normalize general whitespace.
                if at_segment_start
                    || !matches!(chars.get(index + 1), Some('a'..='z' | '0'..='9'))
                {
                    return None;
                }
                observed_punctuation_aliases += 1;
                canonical.push('-');
                at_segment_start = false;
            }
            _ => return None,
        }
        if colon_count > 1 {
            return None;
        }
        index += 1;
    }

    // A single trailing hyphen was observed to resolve to the unhyphenated
    // page slug. Do not trim a longer run (rejected above).
    if canonical.ends_with('-') && input.ends_with('-') {
        observed_punctuation_aliases += 1;
        canonical.pop();
    }

    if observed_punctuation_aliases > 1 {
        return None;
    }

    if matches!(
        canonical.as_str(),
        "forum" | "local--files" | "local--code" | "_admin"
    ) {
        return None;
    }

    if canonical != slug {
        Some(canonical)
    } else {
        None
    }
}

#[test]
fn regular_slug_replaces_category_separator() {
    assert_eq!(
        normalize_slug_without_category_separator("forum:staff"),
        "forum-staff"
    );
}

#[test]
fn page_slug_preserves_category_separator() {
    assert_eq!(normalize_page_slug("forum:staff"), "forum:staff");
}

#[test]
fn normalize_url_path_strips_trailing_and_collapses_repeated_slashes() {
    assert_eq!(normalize_url_path("/"), "/");
    assert_eq!(normalize_url_path("///"), "/");
    assert_eq!(normalize_url_path("/scp-1000/"), "/scp-1000");
    assert_eq!(normalize_url_path("//scp-1000//"), "/scp-1000");
    assert_eq!(
        normalize_url_path("/scp-1000///offset//2/"),
        "/scp-1000/offset/2"
    );
    assert_eq!(
        normalize_wiki_url("http://www.scpwiki.com//scp-1000//?x=1#top"),
        "http://www.scpwiki.com/scp-1000?x=1#top"
    );
    assert_eq!(
        normalize_wiki_url("http://scp-wiki.net/scp-1000/"),
        "http://scp-wiki.net/scp-1000"
    );
    assert_eq!(
        normalize_wiki_url("https://example.com///"),
        "https://example.com"
    );
}

#[test]
fn slug_normalization_handles_case_and_spacing() {
    assert_eq!(
        normalize_slug_without_category_separator("  Mixed Case  "),
        "mixed-case"
    );
    assert_eq!(normalize_page_slug("  Mixed Case  "), "mixed-case");
}

#[test]
fn url_slugs_are_recognized_before_normalization() {
    for slug in [
        "https://scp-wiki.wikidot.com/scp-001",
        "http://scp-wiki.wikidot.com/scp-001",
        "HTTPS://SCP-WIKI.WIKIDOT.COM/SCP-001",
        "  https://scp-wiki.wikidot.com/scp-001",
        "https://",
    ] {
        assert!(is_url_slug(slug), "{slug:?} should be recognized as a URL");
    }
}

#[test]
fn ordinary_slugs_are_not_mistaken_for_urls() {
    for slug in [
        "",
        "https-scp-wiki-wikidot-com-scp-001",
        "http-foo",
        "https:scp-001",
        "scp-001",
        "component:https-example",
        "my-https://example.com",
    ] {
        assert!(
            !is_url_slug(slug),
            "{slug:?} should not be recognized as a URL",
        );
    }
}

#[test]
fn observed_page_url_aliases_are_narrow_and_category_aware() {
    assert_eq!(
        observed_wikidot_page_url_alias("SCP-9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp_9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp-9506."),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp+9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp.9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp--9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp-9506-"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp-9506 "),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp---9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp-9506_"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp 9506"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("scp-9506\t"),
        Some("scp-9506".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("SYSTEM:JOIN"),
        Some("system:join".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("_TEMPLATE"),
        Some("_template".to_owned())
    );
    assert_eq!(observed_wikidot_page_url_alias("scp----9506"), None);
    assert_eq!(observed_wikidot_page_url_alias("-scp-9506"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-9506--"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-.9506"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp+9506-"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-9506__"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-9506_\t"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-9506\t\t"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp+9506\t"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-\t9506"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp  9506"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-9506\r"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp-9506\n"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp---9506_"), None);
    assert_eq!(observed_wikidot_page_url_alias("local--files"), None);
    assert_eq!(observed_wikidot_page_url_alias("local--code"), None);
    assert_eq!(observed_wikidot_page_url_alias("local++files"), None);
    assert_eq!(observed_wikidot_page_url_alias("_ADMIN"), None);
    assert_eq!(observed_wikidot_page_url_alias("_admin."), None);
    assert_eq!(observed_wikidot_page_url_alias("_admin_"), None);
    assert_eq!(observed_wikidot_page_url_alias("_admin\t"), None);
    assert_eq!(observed_wikidot_page_url_alias("scp/%2fadmin"), None);
    assert_eq!(observed_wikidot_page_url_alias("ѕср-9506"), None);
}

#[test]
fn observed_page_url_aliases_preserve_category_and_reject_route_boundaries() {
    assert_eq!(
        observed_wikidot_page_url_alias("component:some---page"),
        Some("component:some-page".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("component:some page"),
        Some("component:some-page".to_owned())
    );
    assert_eq!(
        observed_wikidot_page_url_alias("component:some_page"),
        Some("component:some-page".to_owned())
    );
    for unsupported in [
        "component::page",
        "/scp-9506",
        "scp-9506/test",
        "scp-9506%2Fadmin",
        "scp-9506%09",
        "scp-9506?view=source",
        "scp-9506#anchor",
        "scp-9506\\admin",
        "scp---9506-",
        "scp----9506",
        "scp  9506",
        "scp\t9506",
        "scp-9506\0",
        "_admin-",
    ] {
        assert_eq!(
            observed_wikidot_page_url_alias(unsupported),
            None,
            "unexpected page alias for {unsupported:?}"
        );
    }
}
