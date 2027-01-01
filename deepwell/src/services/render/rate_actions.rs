/*
 * services/render/rate_actions.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::legacy_actions::LegacyActionDescriptor;
use super::literal_regions::LiteralRegionIndex;
use super::native_list_context::{
    collect_unproven_scope_ranges_with_closure, matching_source_scope_close,
};
use super::service::RATE_MODULE_REGEX;
use crate::hash::k12_hash;
use crate::services::settings::PageRatingType;
use std::ops::Range;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", tag = "type")]
pub enum RateBrowserAction {
    Rate {
        index: usize,
        fingerprint: String,
        value: i16,
    },
    RateCancel {
        index: usize,
        fingerprint: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RateBrowserActionRegistry {
    site_id: i64,
    page_id: i64,
    revision_id: i64,
    current_value: Option<i16>,
    actions: Vec<RateBrowserAction>,
}

impl RateBrowserActionRegistry {
    pub fn site_id(&self) -> i64 {
        self.site_id
    }

    pub fn page_id(&self) -> i64 {
        self.page_id
    }

    pub fn revision_id(&self) -> i64 {
        self.revision_id
    }

    pub fn current_value(&self) -> Option<i16> {
        self.current_value
    }

    pub fn actions(&self) -> &[RateBrowserAction] {
        &self.actions
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateActionPolicy {
    pub enabled: bool,
    pub rating_disabled: bool,
    pub locked: bool,
    pub rating_type: PageRatingType,
}

impl RateActionPolicy {
    pub fn authored_registry(self, source: &str) -> Option<RateActionRegistry> {
        if !self.enabled || self.rating_disabled || self.locked {
            return None;
        }
        let registry =
            RateActionRegistry::from_authored_wikidot_source(source, self.rating_type);
        (!registry.is_empty()).then_some(registry)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateActionRegistry {
    rating_type: PageRatingType,
    module_count: usize,
    actions: Vec<LegacyActionDescriptor>,
}

impl RateActionRegistry {
    pub(in crate::services::render) fn for_rendered_modules(
        module_count: usize,
        rating_type: PageRatingType,
    ) -> Self {
        let mut actions = Vec::with_capacity(
            module_count
                * match rating_type {
                    PageRatingType::Plus => 2,
                    PageRatingType::PlusMinus => 3,
                    PageRatingType::Stars => 5,
                },
        );
        for _ in 0..module_count {
            match rating_type {
                PageRatingType::Plus => {
                    actions.push(LegacyActionDescriptor::Rate(1));
                    actions.push(LegacyActionDescriptor::CancelRate);
                }
                PageRatingType::PlusMinus => {
                    actions.push(LegacyActionDescriptor::Rate(1));
                    actions.push(LegacyActionDescriptor::Rate(-1));
                    actions.push(LegacyActionDescriptor::CancelRate);
                }
                PageRatingType::Stars => {
                    actions.extend((1..=5).map(LegacyActionDescriptor::Rate));
                }
            }
        }
        Self {
            rating_type,
            module_count,
            actions,
        }
    }

    pub fn from_authored_wikidot_source(
        source: &str,
        rating_type: PageRatingType,
    ) -> Self {
        if !RATE_MODULE_REGEX.is_match(source) {
            return Self::for_rendered_modules(0, rating_type);
        }

        let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(source);
        let multiline_includes = rate_multiline_include_ranges(source, &literal_regions);
        let footnote_ranges = rate_module_footnote_scope_ends(source, &literal_regions);
        let mut cursor = 0;
        let mut module_count = 0;
        for matched in RATE_MODULE_REGEX.find_iter(source) {
            let masked = matched.start() < cursor
                || literal_regions.contains(matched.start())
                || rate_source_is_masked(&multiline_includes, matched.start());
            if masked {
                continue;
            }
            let line_start = source[..matched.start()]
                .rfind('\n')
                .map_or(0, |index| index + 1);
            if source[line_start..matched.start()]
                .trim_start()
                .starts_with('>')
            {
                continue;
            }
            let (occurrence_end, _) = rate_module_occurrence_body(
                source,
                matched.start(),
                matched.end(),
                &literal_regions,
            );
            cursor = occurrence_end;
            if rate_module_is_inline_source_text(source, matched.start(), occurrence_end)
            {
                continue;
            }
            if rate_module_is_inside_footnote_scope(
                &footnote_ranges,
                matched.start(),
                occurrence_end,
            ) {
                continue;
            }
            module_count += 1;
        }

        Self::for_rendered_modules(module_count, rating_type)
    }

    pub fn resolve(
        &self,
        index: usize,
        fingerprint: &str,
    ) -> Option<&LegacyActionDescriptor> {
        (self.fingerprint(index).as_deref() == Some(fingerprint))
            .then(|| self.actions.get(index))
            .flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    fn fingerprint(&self, index: usize) -> Option<String> {
        let descriptor = self.actions.get(index)?;
        let mut input = b"wikijump-rate-action\0".to_vec();
        input.extend_from_slice(&index.to_le_bytes());
        match descriptor {
            LegacyActionDescriptor::Rate(value) => {
                input.push(b'r');
                input.extend_from_slice(&value.to_le_bytes());
            }
            LegacyActionDescriptor::CancelRate => input.push(b'c'),
            _ => return None,
        }
        Some(hex::encode(k12_hash(&input)))
    }

    fn browser_actions(&self) -> Vec<RateBrowserAction> {
        self.actions
            .iter()
            .enumerate()
            .map(|(index, descriptor)| {
                let fingerprint = self
                    .fingerprint(index)
                    .expect("Rate descriptors always have fingerprints");
                match descriptor {
                    LegacyActionDescriptor::Rate(value) => RateBrowserAction::Rate {
                        index,
                        fingerprint,
                        value: *value,
                    },
                    LegacyActionDescriptor::CancelRate => {
                        RateBrowserAction::RateCancel { index, fingerprint }
                    }
                    _ => unreachable!("Rate registries contain only Rate descriptors"),
                }
            })
            .collect()
    }

    pub fn browser_registry_for_wikidot_html(
        &self,
        body: &str,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        current_value: Option<i16>,
    ) -> Option<RateBrowserActionRegistry> {
        if self.module_count == 0 || !self.matches_rendered_html(body) {
            return None;
        }
        Some(RateBrowserActionRegistry {
            site_id,
            page_id,
            revision_id,
            current_value,
            actions: self.browser_actions(),
        })
    }

    fn matches_rendered_html(&self, body: &str) -> bool {
        let point_widgets = body.matches(r#"class="page-rate-widget-box""#).count();
        let star_widgets = body.matches(r#"class="page-rate-widget""#).count();
        let star_starts = body.matches(r#"class="page-rate-widget-start""#).count();
        let up_controls = body.matches(r#"class="rateup btn btn-default""#).count();
        let down_controls = body.matches(r#"class="ratedown btn btn-default""#).count();
        let cancel_controls = body.matches(r#"class="cancel btn btn-default""#).count();
        let up_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)""#,
            )
            .count();
        let down_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, -1)""#,
            )
            .count();
        let cancel_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)""#,
            )
            .count();

        match self.rating_type {
            PageRatingType::Plus => {
                point_widgets == self.module_count
                    && star_widgets == 0
                    && star_starts == 0
                    && up_controls == self.module_count
                    && up_handlers == self.module_count
                    && down_controls == 0
                    && down_handlers == 0
                    && cancel_controls == self.module_count
                    && cancel_handlers == self.module_count
            }
            PageRatingType::PlusMinus => {
                point_widgets == self.module_count
                    && star_widgets == 0
                    && star_starts == 0
                    && up_controls == self.module_count
                    && up_handlers == self.module_count
                    && down_controls == self.module_count
                    && down_handlers == self.module_count
                    && cancel_controls == self.module_count
                    && cancel_handlers == self.module_count
            }
            PageRatingType::Stars => {
                point_widgets == 0
                    && star_widgets == self.module_count
                    && star_starts == self.module_count
                    && up_controls == 0
                    && down_controls == 0
                    && cancel_controls == 0
                    && up_handlers == 0
                    && down_handlers == 0
                    && cancel_handlers == 0
            }
        }
    }
}

pub(in crate::services::render) fn rate_module_occurrence_body<'a>(
    source: &'a str,
    module_start: usize,
    open_end: usize,
    literal_regions: &LiteralRegionIndex,
) -> (usize, Option<&'a str>) {
    let suffix = &source[open_end..];
    if suffix.starts_with("[[/module]]") {
        return (open_end + "[[/module]]".len(), Some(""));
    }

    if !suffix
        .chars()
        .next()
        .is_some_and(|character| matches!(character, '\n' | '\r'))
    {
        return (open_end, None);
    }

    let Some(close) = matching_source_scope_close(source, literal_regions, module_start)
    else {
        return (open_end, None);
    };
    (close.end, Some(&source[open_end..close.start]))
}

pub(in crate::services::render) fn rate_module_footnote_scope_ends(
    source: &str,
    literal_regions: &LiteralRegionIndex,
) -> Vec<(usize, usize)> {
    let collected = collect_unproven_scope_ranges_with_closure(source, literal_regions);
    // The end of the last footnote close on the page. An unclosed
    // footnote opener still ends there: live pairs the first close with
    // the open footnote. When no close follows at all, the opener is
    // inert literal text on live (its close was lost, e.g. eaten by an
    // include-argument truncation like the one on
    // theme:redsquare-jp), so it must not turn every later rate module
    // into footnote text (muse-probe-rate-unclosedfn,
    // muse-probe-rate-infootnote).
    let last_close_end = collected
        .iter()
        .filter(|(range, closed)| {
            *closed && wikidot_scope_head_is(source, range.start, "footnote")
        })
        .map(|(range, _)| range.end)
        .max()
        .unwrap_or(0);
    let mut ranges = collected
        .into_iter()
        .filter(|(range, _)| wikidot_scope_head_is(source, range.start, "footnote"))
        .filter_map(|(range, closed)| {
            if closed {
                Some((range.start, range.end))
            } else if last_close_end > range.start {
                Some((range.start, last_close_end))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable_by_key(|(start, _)| *start);
    let mut max_end = 0;
    for (_, end) in &mut ranges {
        max_end = max_end.max(*end);
        *end = max_end;
    }
    ranges
}

pub(in crate::services::render) fn rate_module_is_inside_footnote_scope(
    ranges: &[(usize, usize)],
    module_start: usize,
    occurrence_end: usize,
) -> bool {
    let count = ranges.partition_point(|(start, _)| *start < module_start);
    count > 0 && ranges[count - 1].1 >= occurrence_end
}

pub(in crate::services::render) fn rate_module_is_inline_source_text(
    source: &str,
    module_start: usize,
    occurrence_end: usize,
) -> bool {
    let occurrence = &source[module_start..occurrence_end];
    let Some(head_end) = occurrence.find("]]").map(|index| index + 2) else {
        return true;
    };
    if occurrence[head_end..].starts_with("[[/module]]") {
        return true;
    }
    let line_start = source[..module_start]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    if !source[line_start..module_start].trim().is_empty() {
        return true;
    }
    if module_start + head_end != occurrence_end {
        // The occurrence carries a body bound by a real [[/module]]:
        // text after that close is following content, not part of the
        // module's own line (live renders it after the widget:
        // muse-probe-rate-closetail).
        return false;
    }
    let line_end = source[occurrence_end..]
        .find('\n')
        .map_or(source.len(), |index| occurrence_end + index);
    !source[occurrence_end..line_end].trim().is_empty()
}

fn wikidot_scope_head_is(source: &str, start: usize, expected: &str) -> bool {
    let Some(tail) = source.get(start + 2..) else {
        return false;
    };
    let Some(end) = tail.find("]]") else {
        return false;
    };
    tail[..end].trim().eq_ignore_ascii_case(expected)
}

fn rate_source_is_masked(ranges: &[Range<usize>], offset: usize) -> bool {
    let count = ranges.partition_point(|range| range.start <= offset);
    count > 0 && offset < ranges[count - 1].end
}

fn rate_multiline_include_ranges(
    source: &str,
    literal_regions: &LiteralRegionIndex,
) -> Vec<Range<usize>> {
    rate_multiline_include_ranges_with_scan_count(source, literal_regions).0
}

fn rate_multiline_include_ranges_with_scan_count(
    source: &str,
    literal_regions: &LiteralRegionIndex,
) -> (Vec<Range<usize>>, usize) {
    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut cursor = 0;
    let mut line_prefix = true;
    let mut scanned_bytes = 0;
    while cursor < bytes.len() {
        scanned_bytes += 1;
        let byte = bytes[cursor];
        if matches!(byte, b' ' | b'\t' | b'\n') {
            (cursor, line_prefix) = (cursor + 1, byte == b'\n' || line_prefix);
            continue;
        }
        let head = source.get(cursor + 2..cursor + 9);
        let after = source.get(cursor + 9..).and_then(|s| s.chars().next());
        let is_include = line_prefix
            && byte == b'['
            && bytes.get(cursor + 1) == Some(&b'[')
            && !literal_regions.contains(cursor)
            && head.is_some_and(|head| head.eq_ignore_ascii_case("include"))
            && after.is_some_and(char::is_whitespace);
        if !is_include {
            line_prefix = false;
            cursor += 1;
            continue;
        }

        let mut index = cursor + 2;
        let mut end = None;
        while index + 2 <= bytes.len() {
            scanned_bytes += 1;
            let candidate_end = index + 2;
            if bytes[index] == b']'
                && bytes[index + 1] == b']'
                && (candidate_end == bytes.len()
                    || bytes[candidate_end..].starts_with(b"\n")
                    || bytes[candidate_end..].starts_with(b"\r\n"))
            {
                end = Some(candidate_end);
                break;
            }
            index += 1;
        }
        let Some(end) = end else { break };
        if source[cursor..end].contains('\n') {
            ranges.push(cursor..end);
        }
        cursor = end;
        line_prefix = false;
    }
    (ranges, scanned_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::rate_module::{
        render_read_only_rate_module, render_read_only_star_rate_module,
    };
    use ftml::data::ScoreValue;

    fn point_body() -> String {
        render_read_only_rate_module(
            ScoreValue::Integer(0),
            "en",
            PageRatingType::PlusMinus,
        )
    }

    fn star_body() -> String {
        render_read_only_star_rate_module(ScoreValue::Integer(0), Some(0), "")
    }

    fn authored(source: &str) -> RateActionRegistry {
        RateActionRegistry::from_authored_wikidot_source(
            source,
            PageRatingType::PlusMinus,
        )
    }

    fn sidecar(
        registry: &RateActionRegistry,
        body: &str,
        revision_id: i64,
    ) -> Option<RateBrowserActionRegistry> {
        registry.browser_registry_for_wikidot_html(body, 7, 42, revision_id, None)
    }

    fn fingerprint_of(action: &RateBrowserAction) -> &str {
        match action {
            RateBrowserAction::Rate { fingerprint, .. }
            | RateBrowserAction::RateCancel { fingerprint, .. } => fingerprint,
        }
    }

    fn star_browser() -> (RateActionRegistry, RateBrowserActionRegistry) {
        let registry = RateActionRegistry::for_rendered_modules(1, PageRatingType::Stars);
        let browser = sidecar(&registry, &star_body(), 91)
            .expect("the exact star renderer output should receive a sidecar");
        (registry, browser)
    }

    #[test]
    fn rate_is_runtime_content_only_when_it_occupies_its_source_line() {
        for source in [
            "before [[module Rate]] after",
            "[[span]]before [[module Rate]] after[[/span]]",
            "[[module Rate]] trailing text",
            "leading text [[module Rate]]",
            "[[module Rate]][[/module]]",
            "[[span]][[module Rate]][[/module]][[/span]]",
            "[[module Rate",
        ] {
            let start = source.find("[[module Rate]]").unwrap_or(0);
            let end = start + "[[module Rate]]".len().min(source.len() - start);
            assert!(
                rate_module_is_inline_source_text(source, start, end),
                "{source}"
            );
        }

        for source in [
            "[[module Rate]]\n",
            "before\n  [[module Rate]]  \nafter",
            "[[span]]\n[[module Rate]]\n[[/span]]",
            "[[module Rate]]\nbody\n[[/module]]",
        ] {
            let start = source.find("[[module Rate]]").unwrap();
            let open_end = start + "[[module Rate]]".len();
            let end = source[open_end..]
                .find("[[/module]]")
                .map_or(open_end, |offset| open_end + offset + "[[/module]]".len());
            assert!(
                !rate_module_is_inline_source_text(source, start, end),
                "{source}"
            );
        }
    }

    #[test]
    fn attributed_footnote_head_does_not_suppress_rate_module() {
        assert!(!wikidot_scope_head_is(
            "[[FOOTNOTE a=\"b\"]]",
            0,
            "footnote"
        ));
        assert!(!wikidot_scope_head_is("[[footnote", 0, "footnote"));
        assert!(!wikidot_scope_head_is("[", 0, "footnote"));
        assert!(wikidot_scope_head_is("[[FOOTNOTE]]", 0, "footnote"));

        let registry = authored("[[FOOTNOTE a=\"b\"]]\n[[module Rate]]\n[[/footnote]]\n");
        assert_eq!(registry.module_count, 1);
        assert_eq!(registry.actions.len(), 3);
    }

    #[test]
    fn multiline_include_arguments_never_authorize_rate_modules() {
        const INCLUDE: &str = "[[include some-page\n|rate=\n[[module Rate]]\n]]\n";
        assert_eq!(
            authored(&format!("{INCLUDE}[[module Rate]]\n")).module_count,
            1
        );

        let nested = concat!(
            "[[include some-page\n",
            "|arg=[[span title=\"[[nested]]\"]]value[[/span]] trailing\n",
            "|rate=\n",
            "[[module Rate]]\n",
            "]]\n",
            "[[module Rate]]\n",
        );
        assert_eq!(authored(nested).module_count, 1);

        let empty = authored(INCLUDE);
        assert!(empty.is_empty());
        assert!(sidecar(&empty, &point_body(), 91).is_none());

        let unclosed = "[[include some-page\n|text=[[span]]\n[[module Rate]]\n";
        assert_eq!(authored(unclosed).module_count, 1);
    }

    #[test]
    fn include_termination_requires_line_ending_or_eof() {
        for source in [
            "[[include some-page\n|arg=x]] trailing\n[[module Rate]]\n",
            "[[include some-page\r\n|arg=x]] trailing\r\n[[module Rate]]\r\n",
            "[[include some-page\n|arg=x]] trailing\n[[module Rate]]",
            "  [[include some-page\n|arg=x]] trailing\n[[module Rate]]\n",
        ] {
            let registry = authored(source);
            assert!(registry.is_empty(), "{source:?}");
            assert!(sidecar(&registry, &point_body(), 91).is_none());
        }
        assert_eq!(
            authored("prefix [[include some-page\n|arg=x]] trailing\n[[module Rate]]\n")
                .module_count,
            1,
        );
    }

    #[test]
    fn literal_code_include_head_does_not_mask_authored_rate_module() {
        let source = "[[code]]\n[[include example\n[[/code]]\n[[module Rate]]\n]]\n";
        assert_eq!(authored(source).module_count, 1);
        assert_eq!(authored("[[includex]]\n[[module Rate]]\n").module_count, 1);
    }

    #[test]
    fn incomplete_include_heads_are_scanned_once() {
        let source = format!("{}x]]", "[[include x\n".repeat(4_000));
        assert!(authored(&source).is_empty());

        for count in [4_000, 8_000] {
            let source = format!("{}[[module Rate]]\n", "[[include x\n".repeat(count));
            let literal_regions =
                LiteralRegionIndex::new_wikidot_module_recognition(&source);
            let (ranges, scanned_bytes) =
                rate_multiline_include_ranges_with_scan_count(&source, &literal_regions);
            assert_eq!(ranges.len(), 1);
            assert!(scanned_bytes <= source.len() + 64);
            assert!(authored(&source).is_empty());
        }
    }

    #[test]
    fn rate_body_self_closing_and_inline_suffix_are_not_executable() {
        let open = "[[module Rate]]";
        let self_closing = "[[module Rate]][[/module]]";
        let literal_regions =
            LiteralRegionIndex::new_wikidot_module_recognition(self_closing);
        assert_eq!(
            rate_module_occurrence_body(self_closing, 0, open.len(), &literal_regions),
            (self_closing.len(), Some("")),
        );

        let source = "[[module Rate]] trailing\nbody\n[[/module]]\n";
        let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(source);
        assert_eq!(
            rate_module_occurrence_body(source, 0, open.len(), &literal_regions),
            (open.len(), None),
        );
    }

    #[test]
    fn authored_registry_excludes_literal_quoted_and_footnote_scopes() {
        let source = concat!(
            "[[module Rate]]\n",
            "[[code]]\n[[module Rate]]\n[[/code]]\n",
            "[!-- [[module Rate]] --]\n",
            "[[span title='[[module Rate]]']]literal[[/span]]\n",
            "> [[module Rate]]\n",
            "inline [[module Rate]] text\n",
            "[[footnote]]note [[module Rate]] inner[[/footnote]]\n",
            "[[footnote]]\n[[module Rate]]\n[[/footnote]]\n",
            "[[module Rate]]\n",
        );
        let registry = authored(source);
        assert_eq!(registry.module_count, 2);
        assert_eq!(registry.actions.len(), 6);
        assert!(
            RateActionRegistry::from_authored_wikidot_source(
                "no rate here",
                PageRatingType::Plus,
            )
            .is_empty(),
        );
    }

    #[test]
    fn authored_registry_consumes_declared_body_before_scanning_nested_matches() {
        let source = concat!(
            "[[module Rate]]\n",
            "**[[module Rate]]**\n",
            "[[/module]]\n",
            "[[module Rate]]\n",
        );
        let registry = RateActionRegistry::from_authored_wikidot_source(
            source,
            PageRatingType::Plus,
        );
        assert_eq!(registry.module_count, 2);
        assert_eq!(registry.actions.len(), 4);
    }

    #[test]
    fn transclusions_are_never_authorized_from_the_raw_revision() {
        let registry =
            authored("[[include some-page | rate=[[module Rate]] ]]\n[[module Rate]]\n");
        assert_eq!(registry.module_count, 1);

        let forged = format!("{}{}", point_body(), point_body());
        assert!(sidecar(&registry, &forged, 91).is_none());

        let empty = authored("[[include page-with-rate]]\n");
        assert!(empty.is_empty());
        assert!(sidecar(&empty, &point_body(), 91).is_none());
    }

    #[test]
    fn policy_gates_disabled_and_locked_sources_before_recognition() {
        let source = "[[module Rate]]";
        let base = RateActionPolicy {
            enabled: true,
            rating_disabled: false,
            locked: false,
            rating_type: PageRatingType::PlusMinus,
        };
        assert!(base.authored_registry(source).is_some());
        for policy in [
            RateActionPolicy {
                enabled: false,
                ..base
            },
            RateActionPolicy {
                rating_disabled: true,
                ..base
            },
            RateActionPolicy {
                locked: true,
                ..base
            },
        ] {
            assert!(policy.authored_registry(source).is_none());
        }
    }

    #[test]
    fn point_registry_rejects_authored_control_cardinality_drift() {
        let registry =
            RateActionRegistry::for_rendered_modules(1, PageRatingType::PlusMinus);
        let body = point_body();
        let browser = registry
            .browser_registry_for_wikidot_html(&body, 7, 42, 91, Some(-1))
            .expect("the exact renderer output should receive a sidecar");
        assert_eq!(browser.site_id, 7);
        assert_eq!(browser.page_id, 42);
        assert_eq!(browser.revision_id, 91);
        assert_eq!(browser.current_value, Some(-1));
        assert_eq!(browser.actions.len(), 3);
        for (index, expected) in [
            LegacyActionDescriptor::Rate(1),
            LegacyActionDescriptor::Rate(-1),
            LegacyActionDescriptor::CancelRate,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                registry.resolve(index, fingerprint_of(&browser.actions[index])),
                Some(&expected)
            );
        }
        assert!(sidecar(&registry, &format!("{body}{body}"), 91).is_none());
        assert!(sidecar(&registry, "", 91).is_none());
    }

    #[test]
    fn plus_only_registry_reconciles_up_and_cancel_controls() {
        let registry = RateActionRegistry::from_authored_wikidot_source(
            "[[module Rate]]\n",
            PageRatingType::Plus,
        );
        let body = render_read_only_rate_module(
            ScoreValue::Integer(0),
            "en",
            PageRatingType::Plus,
        );
        let browser = sidecar(&registry, &body, 92).unwrap();
        assert_eq!(browser.revision_id(), 92);
        assert_eq!(browser.actions().len(), 2);
        assert!(sidecar(&registry, &point_body(), 92).is_none());
    }

    #[test]
    fn star_registry_owns_only_values_one_through_five() {
        let (registry, browser) = star_browser();
        assert_eq!(
            browser
                .actions
                .iter()
                .map(|action| match action {
                    RateBrowserAction::Rate { value, .. } => *value,
                    RateBrowserAction::RateCancel { .. } => 0,
                })
                .collect::<Vec<_>>(),
            [1, 2, 3, 4, 5],
        );
        assert!(
            browser
                .actions
                .iter()
                .all(|action| matches!(action, RateBrowserAction::Rate { .. }))
        );
        let fingerprints: Vec<&str> =
            browser.actions.iter().map(fingerprint_of).collect();
        for (index, fingerprint) in fingerprints.iter().enumerate() {
            assert!(registry.resolve(index, fingerprint).is_some());
            assert!(
                registry
                    .resolve(index, "00000000000000000000000000000000")
                    .is_none()
            );
            let other = (index + 1) % fingerprints.len();
            assert!(registry.resolve(other, fingerprint).is_none());
        }
        assert!(
            registry
                .resolve(fingerprints.len(), fingerprints[0])
                .is_none()
        );
        assert!(sidecar(&registry, &point_body(), 91).is_none());
    }
}
