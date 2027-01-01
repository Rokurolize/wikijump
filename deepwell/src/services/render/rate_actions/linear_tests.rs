use super::*;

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
    let removed_literals = LiteralRegionIndex::new_wikidot_module_recognition(removed);
    assert_eq!(
        rate_module_occurrence_body(
            removed,
            0,
            open.len(),
            &removed_literals,
            &OnceCell::new()
        ),
        (open.len(), None),
    );

    let malformed = "[[module Rate x=\"]]\n[[/module]]\n";
    let malformed_open = "[[module Rate x=\"]]";
    let malformed_literals =
        LiteralRegionIndex::new_wikidot_module_recognition(malformed);
    assert_eq!(
        rate_module_occurrence_body(
            malformed,
            0,
            malformed_open.len(),
            &malformed_literals,
            &OnceCell::new()
        ),
        (malformed_open.len(), None),
    );

    let inline_span = "[[module Rate]]\n**a** **b**\n##no-pipe ##no-pipe\n###fff|[[/module]]##\n[[/module]]\n";
    let inline_literals = LiteralRegionIndex::new_wikidot_module_recognition(inline_span);
    assert!(
        rate_module_occurrence_body(
            inline_span,
            0,
            open.len(),
            &inline_literals,
            &OnceCell::new()
        )
        .1
        .is_some()
    );
}
