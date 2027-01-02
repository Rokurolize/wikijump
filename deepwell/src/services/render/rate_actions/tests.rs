#[path = "linear_tests.rs"]
mod linear;

use super::source::wikidot_scope_head_is;
use super::*;
use crate::services::render::rate_module::{
    render_read_only_rate_module, render_read_only_star_rate_module,
};
use ftml::data::PageRef;
use ftml::data::ScoreValue;
use ftml::includes::{FetchedPage, IncludeRef, Includer};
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
                content: (include.page_ref().page() != "missing")
                    .then_some(Cow::Borrowed("EXPANDED")),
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

fn occurrence_body(source: &str) -> (usize, Option<&str>) {
    let (occurrences, _) = scan_rate_occurrences(source);
    (occurrences[0].end, occurrences[0].body)
}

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
fn rate_registry_counts_typed_module_invocations_in_tree_order() {
    let source = "[[module Rate]]\n[[module Rate]]\n";
    let layout = ftml::layout::Layout::Wikidot;
    let settings = ftml::settings::WikitextSettings::from_mode(
        ftml::settings::WikitextMode::Page,
        layout,
    );
    let mut prepared = source.to_owned();
    ftml::preprocess_for_layout(&mut prepared, layout);
    let tokens = ftml::tokenize(&prepared);
    let page_info = ftml::data::PageInfo::dummy();
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();

    let registry = RateActionRegistry::from_module_invocations(
        &tree,
        layout,
        PageRatingType::PlusMinus,
    );
    assert_eq!(
        RateActionRegistry::from_authored_wikidot_source(
            source,
            PageRatingType::PlusMinus,
        )
        .module_count,
        registry.module_count,
    );
    assert_eq!(registry.module_count, 2);
    assert_eq!(registry.actions.len(), 6);
    assert_eq!(
        registry.actions,
        [
            LegacyActionDescriptor::Rate(1),
            LegacyActionDescriptor::Rate(-1),
            LegacyActionDescriptor::CancelRate,
            LegacyActionDescriptor::Rate(1),
            LegacyActionDescriptor::Rate(-1),
            LegacyActionDescriptor::CancelRate,
        ],
    );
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
    ] {
        assert!(scan_rate_occurrences(source).0[0].inline, "{source}");
    }
    assert!(scan_rate_occurrences("[[module Rate").0.is_empty());

    for source in [
        "[[module Rate]]\n",
        "before\n  [[module Rate]]  \nafter",
        "[[span]]\n[[module Rate]]\n[[/span]]",
        "[[module Rate]]\nbody\n[[/module]]",
    ] {
        assert!(!scan_rate_occurrences(source).0[0].inline, "{source}");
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
fn malformed_and_commented_includes_match_ftml_rate_visibility() {
    for (source, expected) in [
        ("[[include\n[[module Rate]]", 1),
        ("[[include\n[[module Rate]]\n", 1),
        ("[[include :scp-wiki:/\n[[module Rate]]\n", 1),
        ("[[include x]] trailing\n[[module Rate]]\n", 1),
        ("[[include box{}\n|a=\n[[module Rate]]\n]]\n", 1),
        ("[[include box{2}\n|a=\n[[module Rate]]\n", 0),
        ("[[include box{license}\n|a=\n[[module Rate]]\n", 0),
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
    for (source, expected) in [
        (
            "[[module Rate]]\n[[module Rate]]\n[[/module654]]\n[[/module654]]",
            2,
        ),
        (
            "[[module Rate]]\n[[module Rate]]\n[[/module_]]\n[[/module_]]",
            2,
        ),
        (
            "[[module Rate]]\n[[module Rate]]\n[[/module654_]]\n[[/module654_]]",
            2,
        ),
        (
            "[[module Rate]]\n**a** **b**\n###fff|[[/module]]##\n##bad!|x##\n## no pipe ## no pipe\n[[/module]]\n",
            1,
        ),
    ] {
        let registry = authored(source);
        assert_eq!(registry.module_count, expected, "{source:?}");
        assert!(
            sidecar(&registry, &point_body().repeat(expected), 91).is_some(),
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
fn authored_include_parity_matches_pinned_ftml() {
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};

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
        ("[[include box{2}\n|a=1]]\n[[module Rate]]\n", 1),
        ("[[include box{license}\n|a=1]]\n[[module Rate]]\n", 1),
        ("[[include box{2}\n|a=\n[[module Rate]]\n", 0),
        ("[[include box{license}\n|a=\n[[module Rate]]\n", 0),
        ("[[include box{License}\r\n|a=\r\n[[module Rate]]\r\n", 0),
        ("[[include  ]]\n[[module Rate]]\n", 1),
        ("[[include\t]]\n[[module Rate]]\n", 1),
        ("[[include ]]\n[[module Rate]]\n", 1),
        ("[[include  \n]]\n[[module Rate]]\n", 1),
    ] {
        let trimmed = source.trim_start_matches([' ', '\t', '\n', '\r']);
        let (expanded, included) =
            ftml::include(trimmed, &settings, MarkerIncluder, || "mismatch")
                .expect("pinned ftml include should run");
        assert_eq!(
            expanded.contains("[[module Rate]]"),
            expected == 1,
            "{source:?}"
        );
        if expected == 0 {
            assert_eq!(included.len(), 1, "{source:?}");
        }
        assert_eq!(authored(source).module_count, expected, "{source:?}");
    }

    for (source, ranges) in [
        ("[[include  ]]\n[[module Rate]]\n", 1),
        ("[[include\t]]\n[[module Rate]]\n", 1),
        ("[[include ]]\n[[module Rate]]\n", 0),
        ("[[include  \n]]\n[[module Rate]]\n", 0),
    ] {
        assert_eq!(
            super::source::rate_include_ranges_with_scan_count(source)
                .0
                .len(),
            ranges
        );
        assert_eq!(ftml::scan_includes(source, &settings).len(), ranges);
    }

    let missing = "[[include missing{license}\n|a=\n[[module Rate]]\n";
    let (expanded, included) =
        ftml::include(missing, &settings, MarkerIncluder, || "mismatch").unwrap();
    assert_eq!(included, [PageRef::page_only("missing")]);
    assert_eq!(expanded.trim(), "MISSING");
    assert!(authored(missing).is_empty());

    use crate::services::render::resource_handle::DeepwellRenderHandle;
    use crate::services::render::runtime_modules::RateModuleContext;
    use ftml::data::PageInfo;
    use ftml::render::html::HtmlRender;

    let source =
        "[[footnote]]\n[[include x\n|a=\n[[/footnote]]\n[[module Rate]]\n[[/footnote]]";
    let (expanded, included) =
        ftml::include(source, &settings, MarkerIncluder, || "mismatch").unwrap();
    assert_eq!(included.len(), 1);
    assert!(expanded.contains("EXPANDED"));
    assert_eq!(expanded.matches("[[/footnote]]").count(), 1);
    assert!(expanded.contains("[[module Rate]]"));
    assert!(authored(source).is_empty());
    assert!(authored(&expanded).is_empty());
    let mut prepared = expanded;
    ftml::preprocess_for_layout(&mut prepared, settings.layout);
    let tokens = ftml::tokenize(&prepared);
    let page_info = PageInfo::dummy();
    let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
    let handle =
        DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[])
            .with_rate_context(Some(RateModuleContext {
                rating_type: PageRatingType::PlusMinus,
                score: ScoreValue::Integer(0),
                rating_votes: Some(0),
                nice_score_easter_egg: false,
            }));
    let rendered = HtmlRender
        .render_with_handle(&tree, &page_info, &settings, &handle)
        .body;
    assert!(!rendered.contains("page-rate-widget-box"), "{rendered}");
}

#[test]
fn rate_body_self_closing_and_inline_suffix_are_not_executable() {
    let open = "[[module Rate]]";
    let self_closing = "[[module Rate]][[/module]]";
    assert_eq!(
        occurrence_body(self_closing),
        (self_closing.len(), Some("")),
    );

    let source = "[[module Rate]] trailing\nbody\n[[/module]]\n";
    assert_eq!(occurrence_body(source), (open.len(), None),);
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
    assert_eq!(browser.actions.len(), 5);
    let fingerprints: Vec<&str> = browser.actions.iter().map(fingerprint_of).collect();
    for (index, (action, fingerprint)) in
        browser.actions.iter().zip(&fingerprints).enumerate()
    {
        let expected = i16::try_from(index + 1).unwrap();
        assert!(
            matches!(action, RateBrowserAction::Rate { value, .. } if *value == expected)
        );
        assert_eq!(
            registry.resolve(index, fingerprint),
            Some(&LegacyActionDescriptor::Rate(expected))
        );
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
