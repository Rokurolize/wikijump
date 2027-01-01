use super::*;
use crate::services::render::include_resolution::include_target_matches_with_work;
use crate::services::render::literal_regions::LiteralRegionIndex;
use crate::services::render::native_list_context::collect_module_closes;
use crate::services::render::rate_actions::source::rate_include_ranges_with_scan_count;

#[test]
fn full_authored_rate_scan_stays_linear() {
    for (source, expected) in [
        ("[[module Rate]]\r**x**[[/module]]".repeat(4_000), 1),
        ("[[module Rate]]\n".repeat(512) + "[[/module]]", 512),
        ("[[module Rate]][[/module]]\n".repeat(4_000), 0),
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
            "[[code]]x[[/code]]\n".repeat(8_000) + "[!-- end --]\n[[module Rate]]\n",
            1,
        ),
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
        (
            format!(
                "[[module Rate x=\"{}{}\"]]\n[[/module]]\n",
                "https://example.org/ ".repeat(8_000),
                "\\\"".repeat(8_000),
            ),
            1,
        ),
        (
            "[[module Rate]]\n[[include box{2}]]\n".to_owned()
                + &"x [[include y\n".repeat(4_000),
            1,
        ),
        (
            "[[module Rate]]\n[[include box{license}]]\n".to_owned()
                + &"x [[include y\n".repeat(4_000),
            1,
        ),
        (
            "[[module Rate]]\n[[include box{2}]]\n".to_owned()
                + &"[[include y\n".repeat(4_000),
            1,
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
            scanned_bytes <= source.len() * 8 + 128,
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
fn section_selector_include_scans_stay_linear_with_midline_openers() {
    for count in [4_000, 8_000] {
        for source in [
            "[[module Rate]]\n[[include box{2}]]\n".to_owned()
                + &"x [[include y\n".repeat(count),
            "[[module Rate]]\n[[include box{license}]]\n".to_owned()
                + &"x [[include y\n".repeat(count),
            "[[module Rate]]\n[[include box{2}]]\n".to_owned()
                + &"[[include y\n".repeat(count),
            "[[module Rate]]\n[[include box{license}]]\n".to_owned()
                + &"[[include y\n".repeat(count),
        ] {
            ftml::reset_work();
            ftml::work::observe_input(source.len());
            let (ranges, scanned_bytes) = rate_include_ranges_with_scan_count(&source);
            assert_eq!(ranges.len(), 1);
            assert!(
                scanned_bytes <= source.len() * 8 + 128,
                "scanned {scanned_bytes} bytes for {} byte input",
                source.len()
            );
            let (registry, authored_scan) =
                RateActionRegistry::from_authored_wikidot_source_with_scan_count(
                    &source,
                    PageRatingType::PlusMinus,
                );
            assert_eq!(registry.module_count, 1);
            assert!(
                authored_scan <= source.len() * 8 + 128,
                "authored scan {authored_scan} for {} byte input",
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
}

#[test]
fn include_recovery_and_literal_cursor_work_stays_linear() {
    for count in [4_000, 8_000] {
        let prefix = "[[module Rate]]\n[[include box{2}]]\n";
        for (suffix, matches) in [
            ("x [[include y [!--\n".repeat(count) + "]]\n", 1),
            ("x [[include y [[[\n".repeat(count) + "]]\n", 1),
            ("x [[include y]] ".repeat(count), 1),
            (
                "[!-- comment --]\n[[include box{license}]]\n".repeat(count),
                count + 1,
            ),
        ] {
            let source = format!("{prefix}{suffix}");
            ftml::reset_work();
            ftml::work::observe_input(source.len());
            let (targets, work) = include_target_matches_with_work(&source);
            assert_eq!(targets.len(), matches);
            assert!(
                work <= source.len() * 10 + 128,
                "{work} for {} bytes",
                source.len()
            );
            let (registry, scanned_bytes) =
                RateActionRegistry::from_authored_wikidot_source_with_scan_count(
                    &source,
                    PageRatingType::PlusMinus,
                );
            assert_eq!(registry.module_count, 1);
            assert!(scanned_bytes <= source.len() * 8 + 128);
            assert!(ftml::work_within_linear_bound(64, 4096));
        }
    }
}

#[test]
fn section_targets_charge_each_literal_cursor_advance() {
    use deepwell_render::include_attachment_owners::wikidot_include_directive_ranges_with_work;

    for count in [4_000, 8_000] {
        let source =
            "[!--\n[[include box{2}]]\n--]\n[[include box{license}]]\n".repeat(count);
        let (ranges, directive_work) =
            wikidot_include_directive_ranges_with_work(&source);
        let (targets, work) = include_target_matches_with_work(&source);
        assert_eq!(ranges.len(), count * 2);
        assert_eq!(targets.len(), count);
        assert!(
            targets
                .iter()
                .all(|target| &target["target"] == "box{license}")
        );
        assert_eq!(work, directive_work + source.len() * 2 + count * 5 - 1);
    }
}

#[test]
fn incomplete_include_heads_are_scanned_once() {
    let source = format!("{}x]]", "[[include x\n".repeat(4_000));
    assert!(authored(&source).is_empty());

    for count in [4_000, 8_000] {
        let source = format!("{}[[module Rate]]\n", "[[include x\n".repeat(count));
        let (ranges, scanned_bytes) = rate_include_ranges_with_scan_count(&source);
        assert_eq!(ranges.len(), 1);
        assert!(scanned_bytes <= source.len() * 2 + 128);
        assert!(authored(&source).is_empty());
    }
}

#[test]
fn module_close_index_recovers_after_non_innermost_and_alias_closes() {
    let source = concat!(
        "[[module Rate]]\n",
        "[[custom]]\n",
        "[[/module]]\n",
        "[[/custom]]\n",
        "[[module Rate]]\n",
        "[[module CSS]]\n",
        "[[/module654]]\n",
        "[[/module]]\n",
        "[[/module654]]\n",
        "[[/module trailing]]\n",
        "[[unclosed",
    );
    let literals = LiteralRegionIndex::new_wikidot_module_recognition(source);
    let (closes, _) = collect_module_closes(source, &literals);
    let rate_start = source.rfind("[[module Rate]]").unwrap();
    let css_start = source.find("[[module CSS]]").unwrap();
    assert_eq!(closes.len(), 2);
    assert_eq!(&source[closes[&css_start].clone()], "[[/module654]]");
    assert_eq!(&source[closes[&rate_start].clone()], "[[/module]]");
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
fn rate_module_occurrence_body_stops_on_removed_target_and_malformed_opener() {
    let open = "[[module Rate]]";
    let removed = "[[module Rate]]\n[[div]]\n[[/module]]\n[[/div]]\n";
    assert_eq!(occurrence_body(removed), (open.len(), None),);

    let malformed = "[[module Rate x=\"]]\n[[/module]]\n";
    let malformed_open = "[[module Rate x=\"]]";
    assert_eq!(occurrence_body(malformed), (malformed_open.len(), None),);

    let inline_span = "[[module Rate]]\n**a** **b**\n##no-pipe ##no-pipe\n###fff|[[/module]]##\n[[/module]]\n";
    assert!(occurrence_body(inline_span).1.is_some());
}

fn expand_rate(source: &str, rating_type: PageRatingType) -> (String, usize) {
    use crate::services::render::compat::{
        CompatHtmlFragments, text_fragments::CompatTextFragments,
    };
    use crate::services::render::{RenderService, runtime_modules::RateModuleContext};
    use ftml::data::PageInfo;
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut html = CompatHtmlFragments::new(source);
    let mut text = CompatTextFragments::new(source);
    let expanded = RenderService::expand_rate_modules_with_registry(
        source.to_owned(),
        &PageInfo::dummy(),
        &settings,
        RateModuleContext {
            rating_type,
            score: ScoreValue::Integer(0),
            rating_votes: Some(0),
            nice_score_easter_egg: false,
        },
        &mut html,
        &mut text,
    );
    let work = ftml::work_units();
    let rendered = html.restore(&expanded);
    (rendered, work)
}

#[test]
fn deeply_nested_rate_modules_share_the_renderer_depth_limit() {
    let nested = "[[module Rate]]\n".repeat(1_024) + &"[[/module]]\n".repeat(1_024);
    for (source, expected) in [
        (nested.clone(), 1),
        (format!("[[module Rate]]\n{nested}[[/module]]\n"), 2),
        (
            format!("[[div]]\n[[module Rate]]\n[[/div]]\n{nested}[[/module]]\n"),
            2,
        ),
    ] {
        let (rendered, _) = expand_rate(&source, PageRatingType::PlusMinus);
        assert_eq!(authored(&source).module_count, expected);
        assert_eq!(rendered.matches("page-rate-widget-box").count(), expected);
    }
}

#[test]
fn rate_rendering_stays_linear_across_pairs_and_dense_lines() {
    for count in [4_000, 8_000] {
        for (unit, widgets) in [
            ("[[module Rate]]\n[[/module]]\n", count),
            ("[[module Rate]]", 0),
        ] {
            let source = unit.repeat(count);
            ftml::reset_work();
            ftml::work::observe_input(source.len());
            let (rendered, work) = expand_rate(&source, PageRatingType::PlusMinus);
            assert!(
                work <= 64 * source.len() + 4096,
                "{work} work for {count} copies of {unit:?}"
            );
            assert_eq!(rendered.matches("page-rate-widget-box").count(), widgets);
        }
    }
}

#[test]
fn include_ranges_preserve_rate_visibility_after_expansion() {
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    for (source, expected) in [
        ("[[module Rate\n[[include x\n|a=b]]", 0),
        ("[[include x |a=[!-- x]]\n[[module Rate]]", 1),
    ] {
        let (expanded, included) =
            ftml::include(source, &settings, MarkerIncluder, || "mismatch").unwrap();
        assert_eq!(included.len(), 1, "{source:?}");
        assert!(expanded.contains("EXPANDED"), "{expanded:?}");
        assert_eq!(authored(source).module_count, expected, "{source:?}");
        let (rendered, _) = expand_rate(&expanded, PageRatingType::PlusMinus);
        assert_eq!(
            rendered.matches("page-rate-widget-box").count(),
            expected,
            "{expanded:?}"
        );
    }
}

#[test]
fn include_sections_and_carriage_returns_preserve_rate_visibility() {
    use crate::services::render::include_resolution::extract_include_targets;
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};

    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    for (target, spacing, rewrite) in [
        ("box{2}", "\n", true),
        ("box{license}", "\n", true),
        ("box{license}", "\r\n", true),
        ("box\r", " ", false),
    ] {
        for following in ["", "[[module Rate]]\n"] {
            let source = format!(
                "[[include {target}{spacing}|a=\n[[module Rate]]\n]]\n{following}"
            );
            let rewritten =
                extract_include_targets(&source, &settings).map(|(text, _)| text);
            assert_eq!(rewritten.is_some(), rewrite, "{source:?}");
            let (expanded, included) = ftml::include(
                rewritten.as_deref().unwrap_or(&source),
                &settings,
                MarkerIncluder,
                || "mismatch",
            )
            .unwrap();
            assert_eq!(included, [PageRef::page_only("box")]);
            assert!(expanded.contains("EXPANDED"), "{expanded:?}");
            let expected = usize::from(!following.is_empty());
            let (rendered, _) = expand_rate(&expanded, PageRatingType::PlusMinus);
            assert_eq!(rendered.matches("page-rate-widget-box").count(), expected);
            assert_eq!(authored(&source).module_count, expected, "{source:?}");
        }
    }
}

#[test]
fn rate_inside_a_paired_widget_does_not_interrupt_the_next_widget_in_a_span() {
    let source = concat!(
        "[[span]]\n",
        "[[module Rate]]\n",
        "[[module Rate]]\n[[/module]]\n",
        "[[/module]]\n",
        "[[module Rate]]\n",
        "[[/span]]\n",
        "[[module Rate]]",
    );
    let (rendered, _) = expand_rate(source, PageRatingType::PlusMinus);
    assert_eq!(authored(source).module_count, 3);
    assert_eq!(rendered.matches("page-rate-widget-box").count(), 3);
}

#[test]
fn paired_star_rate_uses_its_body_and_unpaired_rate_renders_separately() {
    let source = concat!(
        "[[module Rate]]\nStars: %%rating_votes%%\n[[/module]]\n",
        "[[module Rate]]",
    );
    let (rendered, _) = expand_rate(source, PageRatingType::Stars);
    assert_eq!(
        rendered
            .matches("page-rate-widget-start-text-rating-votes")
            .count(),
        1
    );
    assert_eq!(
        rendered.matches("class=\"page-rate-widget-start\"").count(),
        2
    );
}

#[test]
fn list_pages_suppression_keeps_footnote_rate_and_removes_paired_widget() {
    use crate::services::render::RenderService;
    use ftml::layout::Layout;
    use ftml::settings::{WikitextMode, WikitextSettings};

    let footnote = "[[footnote]]\n[[module Rate]]\n[[/footnote]]\n";
    let source =
        format!("{footnote}[[module Rate]]\n[[module Rate]]\n[[/module]]\n[[/module]]");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    assert_eq!(
        RenderService::suppress_rate_modules_in_list_pages_content(source, &settings),
        footnote,
    );
}
