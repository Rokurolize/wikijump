/*
 * services/sandbox_export/validation.rs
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

use super::structs::{
    SandboxExportBlocker, SandboxExportSafeguards, SandboxFragmentMapping,
};
use crate::services::view::{
    ReadingTimeOptions, estimate_reading_time_from_wikitext_segments,
};
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:TODO|TBD|WIP|PLACEHOLDER|INSERT\s+TEXT|XXX)\b|\[(?:TODO|TBD|WIP|PLACEHOLDER)\]")
        .expect("valid regex")
});

/// Computes the destination `fragment:` slug for an exported fragment child page.
pub fn remap_fragment_slug(
    source_parent_slug: &str,
    source_fragment_slug: &str,
    target_parent_slug: &str,
) -> String {
    let suffix = source_fragment_slug
        .trim()
        .strip_prefix("fragment:")
        .or_else(|| source_fragment_slug.trim().strip_prefix("FRAGMENT:"))
        .unwrap_or_else(|| source_fragment_slug.trim());

    let parent_prefix = format!("{source_parent_slug}-");
    let remapped_suffix = if let Some(rest) = suffix.strip_prefix(&parent_prefix) {
        format!("{target_parent_slug}-{rest}")
    } else if suffix.eq_ignore_ascii_case(source_parent_slug) {
        target_parent_slug.to_owned()
    } else {
        format!("{target_parent_slug}-{suffix}")
    };

    let mut normalized = format!("fragment:{remapped_suffix}");
    wikidot_normalize::normalize(&mut normalized);
    normalized
}

/// Rewrites occurrences of old fragment slugs to their remapped target slugs.
pub fn rewrite_fragment_references_in_wikitext(
    wikitext: &str,
    mappings: &[SandboxFragmentMapping],
) -> String {
    let mut updated = wikitext.to_owned();
    for mapping in mappings {
        if mapping.source_slug != mapping.target_slug {
            updated = updated.replace(&mapping.source_slug, &mapping.target_slug);
        }
    }
    updated
}

/// Detects placeholder or incomplete-draft markers in title or visible wikitext.
pub fn detect_placeholder_markers(title: &str, wikitext: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    for text in [title, wikitext] {
        for matched in PLACEHOLDER_RE.find_iter(text) {
            found.insert(matched.as_str().to_ascii_uppercase());
        }
    }
    found.into_iter().collect()
}

#[derive(Debug)]
pub struct SandboxExportReadinessInput<'a> {
    pub source_site_id: i64,
    pub target_site_id: i64,
    pub target_slug: &'a str,
    pub target_title: &'a str,
    pub target_tags: &'a [String],
    pub main_wikitext: &'a str,
    pub fragment_wikitexts: &'a [&'a str],
    pub fragment_count: usize,
    pub attachment_count: usize,
    pub target_slug_exists: bool,
    pub existing_fragment_slugs: &'a [String],
    pub confirm_ready: bool,
    pub is_preview: bool,
}

/// Evaluates anti-spam and incomplete-draft safeguards for a sandbox export.
pub fn evaluate_sandbox_export_readiness(
    input: &SandboxExportReadinessInput<'_>,
    safeguards: &SandboxExportSafeguards,
) -> (Vec<SandboxExportBlocker>, Vec<String>) {
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    if input.source_site_id == input.target_site_id {
        blockers.push(SandboxExportBlocker::SameSiteNotAllowed);
    }

    if !input.is_preview
        && safeguards.require_explicit_confirmation
        && !input.confirm_ready
    {
        blockers.push(SandboxExportBlocker::ConfirmationRequired);
    }

    if input.target_slug_exists {
        blockers.push(SandboxExportBlocker::TargetSlugAlreadyExists {
            target_slug: input.target_slug.to_owned(),
        });
    }

    for slug in input.existing_fragment_slugs {
        blockers.push(SandboxExportBlocker::FragmentTargetSlugAlreadyExists {
            target_slug: slug.clone(),
        });
    }

    if input.fragment_count > safeguards.max_fragments {
        blockers.push(SandboxExportBlocker::TooManyFragments {
            count: input.fragment_count,
            max: safeguards.max_fragments,
        });
    }

    if input.attachment_count > safeguards.max_attachments {
        blockers.push(SandboxExportBlocker::TooManyAttachments {
            count: input.attachment_count,
            max: safeguards.max_attachments,
        });
    }

    let mut all_segments = Vec::with_capacity(1 + input.fragment_wikitexts.len());
    all_segments.push(input.main_wikitext);
    all_segments.extend_from_slice(input.fragment_wikitexts);

    let total_chars = all_segments
        .iter()
        .map(|segment| segment.trim().chars().count())
        .sum::<usize>();
    if total_chars < safeguards.min_content_chars {
        blockers.push(SandboxExportBlocker::ContentTooShort {
            actual_chars: total_chars,
            min_chars: safeguards.min_content_chars,
        });
    }

    let reading_time = estimate_reading_time_from_wikitext_segments(
        &all_segments,
        ReadingTimeOptions::default(),
    );
    let effective_units = reading_time.word_count + reading_time.cjk_char_count;
    if effective_units < safeguards.min_word_count {
        blockers.push(SandboxExportBlocker::WordCountTooLow {
            actual_words: effective_units,
            min_words: safeguards.min_word_count,
        });
    }

    if safeguards.reject_placeholder_markers {
        let mut combined_markers = BTreeSet::new();
        for marker in detect_placeholder_markers(input.target_title, input.main_wikitext)
        {
            combined_markers.insert(marker);
        }
        for fragment_text in input.fragment_wikitexts {
            for marker in detect_placeholder_markers("", fragment_text) {
                combined_markers.insert(marker);
            }
        }
        for marker in combined_markers {
            blockers.push(SandboxExportBlocker::PlaceholderMarkerFound { marker });
        }
    }

    for tag in input.target_tags {
        if safeguards
            .blocked_draft_tags
            .iter()
            .any(|blocked| blocked.eq_ignore_ascii_case(tag))
        {
            blockers.push(SandboxExportBlocker::DraftTagPresent { tag: tag.clone() });
        }
    }

    if input.target_title.trim().is_empty() {
        warnings.push("Target page title is empty.".to_owned());
    }

    (blockers, warnings)
}

#[cfg(test)]
mod tests {
    use super::{
        SandboxExportReadinessInput, detect_placeholder_markers,
        evaluate_sandbox_export_readiness, remap_fragment_slug,
        rewrite_fragment_references_in_wikitext,
    };
    use crate::services::sandbox_export::{
        SandboxExportBlocker, SandboxExportSafeguards, SandboxFragmentMapping,
    };

    #[test]
    fn remaps_fragment_slugs_and_rewrites_wikitext_references() {
        let mapped = remap_fragment_slug(
            "draft-author-1",
            "fragment:draft-author-1-0",
            "scp-9001",
        );
        assert_eq!(mapped, "fragment:scp-9001-0");

        let mapped_unprefixed =
            remap_fragment_slug("draft-author-1", "fragment:offset-two", "scp-9001");
        assert_eq!(mapped_unprefixed, "fragment:scp-9001-offset-two");

        let rewritten = rewrite_fragment_references_in_wikitext(
            "[[include fragment:draft-author-1-0]]",
            &[SandboxFragmentMapping {
                source_page_id: 10,
                source_slug: "fragment:draft-author-1-0".to_owned(),
                target_slug: "fragment:scp-9001-0".to_owned(),
            }],
        );
        assert_eq!(rewritten, "[[include fragment:scp-9001-0]]");
    }

    #[test]
    fn detects_incomplete_placeholders_draft_tags_and_spam_limits() {
        assert_eq!(
            detect_placeholder_markers("SCP-XXXX (WIP)", "Body has TODO here"),
            vec!["TODO".to_owned(), "WIP".to_owned()]
        );

        let safeguards = SandboxExportSafeguards::default();
        let tags = vec!["draft".to_owned(), "scp".to_owned()];
        let (blockers, _) = evaluate_sandbox_export_readiness(
            &SandboxExportReadinessInput {
                source_site_id: 1,
                target_site_id: 1,
                target_slug: "scp-9001",
                target_title: "SCP-9001 WIP",
                target_tags: &tags,
                main_wikitext: "Short TODO draft.",
                fragment_wikitexts: &[],
                fragment_count: 25,
                attachment_count: 60,
                target_slug_exists: true,
                existing_fragment_slugs: &[],
                confirm_ready: false,
                is_preview: false,
            },
            &safeguards,
        );

        assert!(blockers.contains(&SandboxExportBlocker::SameSiteNotAllowed));
        assert!(blockers.contains(&SandboxExportBlocker::ConfirmationRequired));
        assert!(
            blockers.iter().any(|b| matches!(
                b,
                SandboxExportBlocker::TargetSlugAlreadyExists { .. }
            ))
        );
        assert!(
            blockers
                .iter()
                .any(|b| matches!(b, SandboxExportBlocker::TooManyFragments { .. }))
        );
        assert!(
            blockers
                .iter()
                .any(|b| matches!(b, SandboxExportBlocker::TooManyAttachments { .. }))
        );
        assert!(
            blockers
                .iter()
                .any(|b| matches!(b, SandboxExportBlocker::DraftTagPresent { .. }))
        );
        assert!(
            blockers.iter().any(|b| matches!(
                b,
                SandboxExportBlocker::PlaceholderMarkerFound { .. }
            ))
        );
    }

    #[test]
    fn allows_complete_sandbox_draft_to_export() {
        let body = "Item number SCP-9001 is an anomalous brass chronometer recovered from an abandoned observatory in Kyoto. Standard containment procedures require storage inside a climate-controlled locker with weekly inspection logs verified by Level 2 staff.";
        let tags = vec!["safe".to_owned(), "clockwork".to_owned()];
        let (blockers, warnings) = evaluate_sandbox_export_readiness(
            &SandboxExportReadinessInput {
                source_site_id: 2,
                target_site_id: 1,
                target_slug: "scp-9001",
                target_title: "SCP-9001",
                target_tags: &tags,
                main_wikitext: body,
                fragment_wikitexts: &[],
                fragment_count: 0,
                attachment_count: 2,
                target_slug_exists: false,
                existing_fragment_slugs: &[],
                confirm_ready: true,
                is_preview: false,
            },
            &SandboxExportSafeguards::default(),
        );
        assert!(blockers.is_empty(), "unexpected blockers: {blockers:?}");
        assert!(warnings.is_empty());
    }
}
