use super::{RateActionRegistry, scan_rate_occurrences};
use crate::services::render::resource_handle::DeepwellRenderHandle;
use ftml::render::html::HtmlRender;

fn render_rate_html(
    source: &str,
    settings: &super::WikitextSettings,
    context: super::RateModuleContext,
) -> String {
    let mut prepared = source.to_owned();
    ftml::preprocess_for_layout(&mut prepared, settings.layout);
    let tokens = ftml::tokenize(&prepared);
    let page_info = super::PageInfo::dummy();
    let (tree, _) = ftml::parse(&tokens, &page_info, settings).into();
    let handle = DeepwellRenderHandle::new(None, None, None, None, true, false, None, &[])
        .with_rate_context(Some(context));
    HtmlRender
        .render_with_handle(&tree, &page_info, settings, &handle)
        .body
}

fn occurrence_body(source: &str) -> (usize, Option<&str>) {
    let (occurrences, _) = scan_rate_occurrences(source);
    (occurrences[0].end, occurrences[0].body)
}

#[test]
fn large_source_with_immediate_rate_closes_keeps_rendering_linear() {
    let source = "[[module Rate]][[/module]]\n".repeat(4_000);
    ftml::reset_work();
    ftml::work::observe_input(source.len());
    let settings = super::WikitextSettings::from_mode(
        ftml::settings::WikitextMode::Page,
        ftml::layout::Layout::Wikidot,
    );
    let rendered = render_rate_html(
        &source,
        &settings,
        super::RateModuleContext {
            rating_type: crate::services::settings::PageRatingType::PlusMinus,
            score: super::ScoreValue::Integer(0),
            rating_votes: Some(0),
            nice_score_easter_egg: false,
        },
    );
    assert!(!rendered.contains("page-rate-widget-box"));
    assert_eq!(
        rendered.matches("[[module Rate]][[/module]]").count(),
        4_000
    );
    assert_eq!(
        super::RenderService::suppress_rate_modules_in_list_pages_content(
            source.clone(),
            &settings,
        ),
        source
    );
    assert!(
        ftml::work_within_linear_bound(64, 4096),
        "{}",
        ftml::work_units()
    );
}

#[test]
fn legacy_registry_entrypoints_delegate_to_rate_actions() {
    let expected = RateActionRegistry::from_authored_wikidot_source(
        "[[module Rate]]\n",
        crate::services::settings::PageRatingType::PlusMinus,
    );
    assert_eq!(
        super::RenderService::legacy_rate_action_registry_from_wikidot_source(
            "[[module Rate]]\n",
            crate::services::settings::PageRatingType::PlusMinus,
        ),
        expected,
    );
    assert_eq!(
        super::RenderService::rate_action_registry_from_wikidot_source(
            "[[module Rate]]\n",
            crate::services::settings::PageRatingType::PlusMinus,
        ),
        expected,
    );
}

#[test]
fn unclosed_rate_does_not_claim_a_later_module_closer() {
    let source = concat!(
        "[[module Rate]]\n",
        "visible tail before sibling\n",
        "[[module CSS]]\n",
        ".sibling { display: block; }\n",
        "[[/module]]\n",
        "visible tail after sibling\n",
    );
    let open_end = "[[module Rate]]".len();

    assert_eq!(occurrence_body(source), (open_end, None),);
}

#[test]
fn rate_body_close_inside_color_span_is_literal_text() {
    let source = concat!(
        "[[module Rate]]\n",
        "body text line\n",
        "**##var(--c-keyword)|[[/module]]##**\n",
    );
    let open_end = "[[module Rate]]".len();

    assert_eq!(occurrence_body(source), (open_end, None),);
    assert!(!scan_rate_occurrences(source).0[0].inline);
}

#[test]
fn rate_body_close_inside_bold_span_is_literal_text() {
    let source = concat!(
        "[[module Rate]]\n",
        "prose line\n",
        "**bold [[/module]] text**\n",
        "visible tail\n",
    );
    let open_end = "[[module Rate]]".len();

    assert_eq!(occurrence_body(source), (open_end, None),);
}

#[test]
fn rate_body_close_with_trailing_text_still_binds() {
    let source = concat!(
        "[[module Rate]]\n",
        "body line\n",
        "[[/module]] trailing words\n",
        "visible tail\n",
    );
    let (end, body) = occurrence_body(source);
    assert_eq!(body, Some("\nbody line\n"));
    assert_eq!(end, source.find(" trailing words").unwrap(),);
    assert!(!scan_rate_occurrences(source).0[0].inline);
}

#[test]
fn unclosed_footnote_without_any_close_produces_no_scope() {
    let source = "caption [[footnote]]never closed\n\n[[module Rate]]\n";

    assert!(!scan_rate_occurrences(source).0[0].footnote);
}

#[test]
fn closed_footnote_scope_still_covers_its_body() {
    let source = concat!(
        "intro [[footnote]]note [[module Rate]] inner[[/footnote]]\n",
        "[[module Rate]]\n",
    );
    let (occurrences, _) = scan_rate_occurrences(source);
    assert!(occurrences[0].footnote);
    assert!(!occurrences[1].footnote);
}

#[test]
fn unclosed_footnote_ends_at_the_last_footnote_close() {
    let source = concat!(
        "[[footnote]]outer [[module Rate]] [[footnote]]inner [[module Rate]][[/footnote]] after\n",
        "[[module Rate]]\n",
    );
    let (occurrences, _) = scan_rate_occurrences(source);
    assert_eq!(occurrences.len(), 3);
    assert!(occurrences[0].footnote);
    assert!(occurrences[1].footnote);
    assert!(!occurrences[2].footnote);
}

#[test]
fn rate_module_does_not_swallow_following_css_module_after_prose_angle_bracket() {
    let source = concat!(
        "[[module Rate]]\n",
        "<days\n",
        "LOST\n",
        "[[module CSS]]\n",
        "a > b {}\n",
        "[[/module]]\n",
        "z",
    );
    let open_end = "[[module Rate]]".len();

    assert_eq!(occurrence_body(source), (open_end, None),);
    let settings = super::WikitextSettings::from_mode(
        ftml::settings::WikitextMode::Page,
        ftml::layout::Layout::Wikidot,
    );
    let context = super::RateModuleContext {
        rating_type: crate::services::settings::PageRatingType::PlusMinus,
        score: super::ScoreValue::Integer(0),
        rating_votes: Some(0),
        nice_score_easter_egg: false,
    };
    let rendered = render_rate_html(source, &settings, context);
    for kept in ["page-rate-widget-box", "LOST", "z"] {
        assert!(rendered.contains(kept), "missing {kept:?}: {rendered}");
    }

    let t3_source = concat!(
        "[[module Rate]]\n",
        "LOST\n",
        "[[module ListPages\n",
        "name=\"a\" \n",
        "]]\n",
        "q\n",
        "[[/module]]\n",
        "z",
    );
    assert_eq!(occurrence_body(t3_source), (open_end, None),);
    let t3_rendered = render_rate_html(t3_source, &settings, context);
    for kept in ["page-rate-widget-box", "LOST", "z"] {
        assert!(
            t3_rendered.contains(kept),
            "missing {kept:?}: {t3_rendered}"
        );
    }
}
