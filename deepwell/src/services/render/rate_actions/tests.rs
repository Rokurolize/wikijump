use super::*;
use crate::services::render::rate_module::{
    render_read_only_rate_module, render_read_only_star_rate_module,
};
use ftml::data::ScoreValue;

fn point_body() -> String {
    render_read_only_rate_module(ScoreValue::Integer(0), "en", PageRatingType::PlusMinus)
}

fn star_body() -> String {
    render_read_only_star_rate_module(ScoreValue::Integer(0), Some(0), "")
}

fn authored(source: &str) -> RateActionRegistry {
    RateActionRegistry::from_authored_wikidot_source(source, PageRatingType::PlusMinus)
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
        let (ranges, scanned_bytes) =
            rate_multiline_include_ranges_with_scan_count(&source);
        assert_eq!(ranges.len(), 1);
        assert!(scanned_bytes <= source.len() * 2 + 128);
        assert!(authored(&source).is_empty());
    }
}

#[test]
fn malformed_and_commented_includes_match_ftml_rate_visibility() {
    for (source, expected) in [
        ("[[include\n[[module Rate]]", 1),
        ("[[include\n[[module Rate]]\n", 1),
        ("[[include :scp-wiki:/\n[[module Rate]]\n", 1),
        ("[[include x]] trailing\n[[module Rate]]\n", 1),
        ("[[include\nvalid-page\n[[module Rate]]\n", 0),
        ("[[include\r\nvalid-page\r\n[[module Rate]]\r\n", 0),
        ("[[module Rate]][[/module]]\n", 0),
        ("[!--\n[[include x\n--]\n[[module Rate]]", 0),
        ("[!--\n  [[include x\n--]\n[[module Rate]]", 1),
    ] {
        assert_eq!(authored(source).module_count, expected, "{source:?}");
    }
}

#[test]
fn nested_alias_closes_and_inline_formatting_match_rendered_modules() {
    for source in [
        "[[module Rate]]\n[[module Rate]]\n[[/module654]]\n[[/module654]]",
        "[[module Rate]]\n[[module Rate]]\n[[/module_]]\n[[/module_]]",
        "[[module Rate]]\n[[module Rate]]\n[[/module654_]]\n[[/module654_]]",
        "[[module Rate]]\n**a** **b**\n###fff|[[/module]]##\n##bad!|x##\n## no pipe ## no pipe\n[[/module]]\n",
    ] {
        let registry = authored(source);
        assert_eq!(registry.module_count, 1, "{source:?}");
        assert!(
            sidecar(&registry, &point_body(), 91).is_some(),
            "{source:?}"
        );
    }
    assert_eq!(
        authored(&format!(
            "[[module Rate]]\n##|[[/module]]##\n##{}|[[/module]]##\n[[/module]]\n",
            "a".repeat(129),
        ))
        .module_count,
        1,
    );
    assert_eq!(
        authored("[[module Rate]]\n[[div]]\n[[/module]]\n").module_count,
        1
    );
    assert_eq!(
        authored("[[module Rate]] trailing\n[[module Rate]]\n[[/module]]\n").module_count,
        1
    );
}

#[test]
fn monotone_include_and_footnote_cursors_skip_earlier_ranges() {
    let source = concat!(
        "[[include first\n|a=1]]\n",
        "[[include second\n|b=2]]\n",
        "[[footnote]]\n[[module Rate]]\n[[/footnote]]\n",
        "[[footnote]]\n[[module Rate]]\n[[/footnote]]\n",
        "[[module Rate]]\n",
    );
    assert_eq!(authored(source).module_count, 1);
}

#[test]
fn indented_include_parity_matches_pinned_ftml_after_leading_trim() {
    use ftml::data::PageRef;
    use ftml::includes::{FetchedPage, IncludeRef, Includer};
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    struct MarkerIncluder;

    impl<'t> Includer<'t> for MarkerIncluder {
        type Error = &'static str;

        fn include_pages(
            &mut self,
            includes: &[IncludeRef<'t>],
        ) -> std::result::Result<Vec<FetchedPage<'t>>, Self::Error> {
            Ok(includes
                .iter()
                .map(|include| FetchedPage {
                    page_ref: include.page_ref().clone(),
                    content: Some(Cow::Borrowed("EXPANDED")),
                })
                .collect())
        }

        fn no_such_include(
            &mut self,
            _page_ref: &PageRef,
        ) -> std::result::Result<Cow<'t, str>, Self::Error> {
            Ok(Cow::Borrowed("MISSING"))
        }
    }

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    for (source, expected) in [
        (
            "  [[include some-page\n|arg=x]] trailing\n[[module Rate]]\n",
            0,
        ),
        (
            "intro\n  [[include some-page\n|arg=x]] trailing\n[[module Rate]]\n",
            1,
        ),
    ] {
        let trimmed = source.trim_start_matches([' ', '\t', '\n', '\r']);
        let (expanded, included) =
            ftml::include(trimmed, &settings, MarkerIncluder, || "mismatch")
                .expect("pinned ftml include should run");
        assert_eq!(included.len(), usize::from(expected == 0), "{source:?}");
        assert_eq!(
            expanded.contains("[[module Rate]]"),
            expected == 1,
            "{source:?}"
        );
        assert_eq!(authored(source).module_count, expected, "{source:?}");
    }
}

#[test]
fn full_authored_rate_scan_stays_linear() {
    for (source, expected) in [
        ("[[module Rate]]".repeat(4_000), 0),
        ("[[module Rate]]".repeat(8_000), 0),
        (
            format!("{}{}", " ".repeat(20_000), "[[module Rate]]".repeat(2_000)),
            0,
        ),
        ("[[module Rate]]\n[[/module]]\n".repeat(4_000), 4_000),
        ("[[module Rate]]\n[[/module]]\n".repeat(8_000), 8_000),
        (
            "[[module Rate]]\n[[div]]\n[[/module]]\n[[/div]]\n".repeat(4_000),
            4_000,
        ),
        ("[!-- x --]\n[[module Rate]]\n".repeat(4_000), 4_000),
        (
            format!("[[module Rate]]\n{}\n[[/module]]\n", "x".repeat(40_000)),
            1,
        ),
        (
            format!("[[module Rate]]\n{}\n[[/module]]\n", "x".repeat(80_000)),
            1,
        ),
        (
            format!("[[module Rate]]\n{}\n[[/module]]\n", "## ".repeat(4_000)),
            1,
        ),
        (
            format!("[[module Rate]]\n{}|\n[[/module]]\n", "## ".repeat(4_000)),
            1,
        ),
        ("[[module Rate]]\n".repeat(4_000), 4_000),
        (
            format!("{}[[module Rate]]\n", "[[include\n".repeat(8_000)),
            1,
        ),
        (
            format!(
                "{}{}",
                "[[module Rate x=\"]]\n".repeat(4_000),
                "[[/module]]\n"
            ),
            4_000,
        ),
        (
            format!(
                "{}{}",
                "https://example.org/\n".repeat(4_000),
                "[[module Rate x=\"v\"]]\n[[div]]\n[[/module]]\n[[/div]]\n".repeat(4_000),
            ),
            4_000,
        ),
    ] {
        ftml::reset_work();
        ftml::work::observe_input(source.len());
        let (registry, scanned_bytes) =
            RateActionRegistry::from_authored_wikidot_source_with_scan_count(
                &source,
                PageRatingType::PlusMinus,
            );
        assert_eq!(registry.module_count, expected);
        assert!(
            scanned_bytes <= source.len() * 4 + 128,
            "scanned {scanned_bytes} bytes for {} byte input",
            source.len()
        );
        assert!(
            ftml::work_within_linear_bound(64, 4096),
            "work {} exceeded linear bound for {} input bytes",
            ftml::work_units(),
            ftml::input_bytes(),
        );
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
    let registry =
        RateActionRegistry::from_authored_wikidot_source(source, PageRatingType::Plus);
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
    let registry = RateActionRegistry::for_rendered_modules(1, PageRatingType::PlusMinus);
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
    let body =
        render_read_only_rate_module(ScoreValue::Integer(0), "en", PageRatingType::Plus);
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
    let fingerprints: Vec<&str> = browser.actions.iter().map(fingerprint_of).collect();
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
