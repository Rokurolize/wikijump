use super::*;

#[test]
fn indexes_wikidot_and_rendered_html_literal_regions() {
    let source = concat!(
        "outside\n",
        "[[code]]\ncode-example\n[[/code]]\n",
        "@@escaped-example@@\n",
        "[!-- comment-example --]\n",
        "[[html]]\nhtml-example\n[[/html]]\n",
        "> [[raw]]\n> raw-example\n> [[/raw]]\n",
        "<pre>pre-example</pre>\n",
        r#"<div class="code"><div>panel-example</div></div>"#,
    );
    let index = LiteralRegionIndex::new(source);

    assert!(!index.contains(source.find("outside").unwrap()));
    for needle in [
        "code-example",
        "escaped-example",
        "comment-example",
        "html-example",
        "raw-example",
        "pre-example",
        "panel-example",
    ] {
        assert!(index.contains(source.find(needle).unwrap()), "{needle}");
    }
}

#[test]
fn syntax_without_comments_excludes_comment_ranges() {
    let source = concat!(
        "[[code]]\ncode-example\n[[/code]]\n",
        "@@escaped-example@@\n",
        "[!-- comment-example --]\n",
        "[[html]]\nhtml-example\n[[/html]]\n",
    );
    let index = LiteralRegionIndex::new_wikidot_syntax_without_comments(source);

    for needle in ["code-example", "escaped-example", "html-example"] {
        assert!(index.contains(source.find(needle).unwrap()), "{needle}");
    }
    assert!(!index.contains(source.find("comment-example").unwrap()));
}

#[test]
fn earlier_block_literal_owns_inline_delimiters() {
    let source = concat!(
        "[[code]]\n@@\n[!--\n[[/code]]\n",
        "[!-- @@ --]\n",
        "@@[!--@@\n",
        "following-live-text",
    );
    let index = LiteralRegionIndex::new_wikidot_syntax(source);

    assert!(index.contains(source.find("@@\n[!--").unwrap()));
    assert!(!index.contains(source.find("following-live-text").unwrap()));
}

#[test]
fn earlier_comment_owns_block_delimiters() {
    for block in ["code", "html", "math", "raw"] {
        let source =
            format!("[!--before\n[[{block}]]\nafter--]\n[[/{block}]]\nfollowing",);
        let index = LiteralRegionIndex::new_wikidot_syntax(&source);
        let block_open = format!("[[{block}]]");
        let block_close = format!("[[/{block}]]");

        assert!(index.contains(source.find(block_open.as_str()).unwrap()));
        assert!(!index.contains(source.find(block_close.as_str()).unwrap()));
        assert!(!index.contains(source.find("following").unwrap()));
    }
}

#[test]
fn module_recognition_preserves_literal_html_and_tag_interiors() {
    let source = concat!(
        "[[module Members]]\n",
        "[[div data-module=\"[[module NewPage]]\"]]body[[/div]]\n",
        "<div data-module=\"[[module Clone]]\">body</div>\n",
        "<pre>[[module Members]]</pre>\n",
        "<!-- [[module NewPage]] -->\n",
        "[[code]]\n[[module Clone]]\n[[/code]]\n",
    );
    let index = LiteralRegionIndex::new_wikidot_module_recognition(source);

    assert!(!index.contains(source.find("[[module Members]]").unwrap()));
    for module in ["[[module NewPage]]", "[[module Clone]]"] {
        for (offset, _) in source.match_indices(module) {
            assert!(index.contains(offset), "{module} at {offset}");
        }
    }
    let pre_members = source.rfind("[[module Members]]").unwrap();
    assert!(index.contains(pre_members));
}

#[test]
fn merges_dense_sorted_range_streams_in_source_order() {
    const RANGE_COUNT: usize = 20_000;
    let left = (0..RANGE_COUNT)
        .map(|index| index * 4..index * 4 + 1)
        .collect();
    let right = (0..RANGE_COUNT)
        .map(|index| index * 4 + 2..index * 4 + 3)
        .collect();
    let merged = merge_sorted_ranges(left, right);

    assert_eq!(merged.len(), RANGE_COUNT * 2);
    assert!(merged.windows(2).all(|pair| pair[0].end < pair[1].start));
}

#[test]
fn monotone_cursor_advances_each_literal_range_at_most_once() {
    const RANGE_COUNT: usize = 20_000;
    let source = "@@x@@.".repeat(RANGE_COUNT);
    let index = LiteralRegionIndex::new_list_pages_syntax(&source);
    let mut cursor = index.monotone_cursor();
    let base = super::base_candidates::collect_base_candidates(
        &source,
        super::base_candidates::BaseCandidatePolicy::FAIL_CLOSED_RUNTIME,
    );

    for (offset, _) in source.match_indices('.') {
        assert!(
            !cursor.contains(offset),
            "offset={offset}, ranges={:?}, base_tail={:?}",
            index.ranges,
            &base[base.len().saturating_sub(4)..],
        );
    }
    assert_eq!(cursor.advances(), RANGE_COUNT);
}

#[test]
fn shared_list_pages_scanner_indexes_match_independent_builds() {
    for source in [
        concat!(
            "\n[[module css]]\n.example { content: '[[module ListPages]]'; }\n[[/module]]\n",
            "[[# anchor]]\n[[module ListPages range=\".\"]]body[[/module]]",
        ),
        concat!(
            "\t> quoted [[module ListPages]]ignored[[/module]]\r\n",
            "\r\n[[module ListPages name=\"live\"]]body[[/module]]\r\n",
        ),
    ] {
        let projection = ListPagesSourceProjection::new(source)
            .expect("fixture should require a source projection");
        let expected_direct = LiteralRegionIndex::new_list_pages_scanner_syntax(source)
            .expect("fixture should stay within the scanner work budget");
        let expected_projected =
            LiteralRegionIndex::new_already_projected_list_pages_syntax(
                projection.source(),
            );
        let expected_css =
            LiteralRegionIndex::new_list_pages_downstream_css_syntax(source);
        let expected_anchors = LiteralRegionIndex::new_list_pages_anchor_syntax(source);

        let indexes =
            LiteralRegionIndex::new_list_pages_scanner_indexes(source, Some(&projection))
                .expect("fixture should stay within the scanner work budget");

        assert_eq!(indexes.direct.ranges, expected_direct.ranges);
        assert_eq!(
            indexes.projected.expect("projected index").ranges,
            expected_projected.ranges,
        );
        assert_eq!(
            indexes.original_css.expect("original CSS index").ranges,
            expected_css.ranges,
        );
        assert_eq!(
            indexes
                .original_anchors
                .expect("original anchor index")
                .ranges,
            expected_anchors.ranges,
        );
    }
}

#[test]
fn handles_dense_single_kind_inline_literals() {
    const LITERAL_COUNT: usize = 20_000;

    for source in [
        "@@x@@.".repeat(LITERAL_COUNT),
        "[!--x--].".repeat(LITERAL_COUNT),
    ] {
        let index = LiteralRegionIndex::new_wikidot_syntax(&source);

        assert_eq!(index.ranges.len(), LITERAL_COUNT);
        assert!(index.contains(source.rfind('x').unwrap()));
        assert!(!index.contains(source.len() - 1));
    }
}

#[test]
fn runtime_meta_raw_owns_exactly_six_delimiter_bytes() {
    let source = "@@@@@@ live";
    let runtime = LiteralRegionIndex::new_list_pages_syntax(source);

    assert!((0..6).all(|offset| runtime.contains(offset)));
    assert!(!runtime.contains(source.find("live").unwrap()));
    assert!(
        !LiteralRegionIndex::new_wikidot_syntax(source)
            .contains(source.find("live").unwrap())
    );
}

#[test]
fn color_restoration_treats_authored_code_div_as_ordinary() {
    let source = concat!(
        r#"<code class="wj-monospace">inline-marker</code>"#,
        "\n<pre><code>pre-marker</code></pre>",
        "\n<div class=\"code\"><code>panel-marker</code></div>",
        "\n<script>script-marker</script>",
    );
    let index = LiteralRegionIndex::new_html_color_restoration(source);

    for marker in ["inline-marker", "panel-marker"] {
        assert!(!index.contains(source.find(marker).unwrap()), "{marker}");
    }
    for marker in ["pre-marker", "script-marker"] {
        assert!(index.contains(source.find(marker).unwrap()), "{marker}");
    }
}

#[test]
fn identifies_valid_wikidot_native_quote_lines() {
    for source in [
        "> [[module CSS]]",
        ">> [[module CSS]]",
        "> > [[module CSS]]",
        " \t>> text [[module CSS]]",
    ] {
        let offset = source.find("[[module").unwrap();
        let index = WikidotNativeQuoteIndex::new(source);
        assert!(index.contains(offset), "{source:?}");
    }
    for source in [
        ">[[module CSS]]",
        "text [[module CSS]]",
        " \t[[module CSS]]",
    ] {
        let offset = source.find("[[module").unwrap();
        let index = WikidotNativeQuoteIndex::new(source);
        assert!(!index.contains(offset), "{source:?}");
    }
}

#[test]
fn leaves_html_opening_attributes_outside_the_literal_body() {
    let source = r#"<code data-example="marker">body</code> tail"#;
    let index = LiteralRegionIndex::new(source);

    assert!(!index.contains(source.find("marker").unwrap()));
    assert!(index.contains(source.find("body").unwrap()));
    assert!(!index.contains(source.find("tail").unwrap()));
}

#[test]
fn ends_wikidot_blocks_at_the_closing_marker() {
    let source = "[[code]]\ninside\n[[/code]] [[#expr 1+1]]";
    let index = LiteralRegionIndex::new(source);

    assert!(index.contains(source.find("inside").unwrap()));
    assert!(!index.contains(source.find("[[#expr").unwrap()));
}

#[test]
fn resumes_inline_scanning_after_same_line_block_close() {
    let source = "[[code]]inside[[/code]] @@escaped@@ following";
    let index = LiteralRegionIndex::new_wikidot_syntax(source);

    assert!(index.contains(source.find("inside").unwrap()));
    assert!(index.contains(source.find("escaped").unwrap()));
    assert!(!index.contains(source.find("following").unwrap()));
}

#[test]
fn unclosed_wikidot_comments_and_blocks_extend_to_eof() {
    for source in ["live [!--comment", "live\n[[code]]\nblock"] {
        let index = LiteralRegionIndex::new_wikidot_syntax(source);

        assert!(!index.contains(source.find("live").unwrap()), "{source:?}");
        assert!(index.contains(source.len() - 1), "{source:?}");
    }
}

#[test]
fn common_index_pairs_inline_raw_within_physical_lines() {
    for source in [
        "live @@raw\nacross lines@@ following",
        "live @@unclosed\nthrough eof",
        "live {{@@}} lone\n\nacross paragraphs @@ following",
    ] {
        let offset = source.find("across").or(source.find("through")).unwrap();
        for index in [
            LiteralRegionIndex::new_wikidot_syntax(source),
            LiteralRegionIndex::new(source),
            LiteralRegionIndex::new_list_pages_syntax(source),
        ] {
            assert!(!index.contains(offset), "offset {source:?}");
        }
        for index in [
            LiteralRegionIndex::new_wikidot_syntax(source),
            LiteralRegionIndex::new(source),
        ] {
            assert!(!index.contains(source.len() - 1), "end {source:?}");
        }
    }

    let balanced = "a @@raw text@@ b";
    let index = LiteralRegionIndex::new_wikidot_syntax(balanced);
    assert!(index.contains(balanced.find("raw text").unwrap()));
    assert!(!index.contains(balanced.find(" b").unwrap()));
}

#[test]
fn angle_raw_claims_its_opener_before_double_at_pairs() {
    let source = "@@\n@@<[[module Rate]]>@ [[module Rate]]";
    let literal = source.find("[[module Rate]]").unwrap();
    let live = source.rfind("[[module Rate]]").unwrap();
    for index in [
        LiteralRegionIndex::new_wikidot_syntax(source),
        LiteralRegionIndex::new_wikidot_conditional_syntax(source),
        LiteralRegionIndex::new_count_pages_syntax(source),
        LiteralRegionIndex::new_list_pages_syntax(source),
    ] {
        assert!(!index.contains(source.find('\n').unwrap() + 1));
        assert!(index.contains(literal));
        assert!(!index.contains(live));
    }
}

#[test]
fn a_lone_raw_marker_does_not_invert_later_raw_pairs() {
    let source = concat!(
        "an unpaired {{@@}} marker\n",
        "example: @@[[ul class=\"creditRate\"]]@@\n",
        "[[module Rate]]\n",
    );
    for index in [
        LiteralRegionIndex::new(source),
        LiteralRegionIndex::new_wikidot_syntax(source),
        LiteralRegionIndex::new_count_pages_syntax(source),
    ] {
        assert!(index.contains(source.find("[[ul class").unwrap()));
        assert!(!index.contains(source.find("[[module Rate]]").unwrap()));
    }
}

#[test]
fn conditional_index_confines_inline_raw_to_physical_lines() {
    let source = concat!(
        "before @@same-line[[/iftags]]@@ after\r\n",
        "Escaping with @@\n",
        "[[/iftags]]\r",
        "outside",
    );
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    let protected = source.find("same-line[[/iftags]]").unwrap();
    let unmatched = source.find("Escaping with @@").unwrap() + "Escaping with ".len();
    let first_real_closer = source.match_indices("[[/iftags]]").nth(1).unwrap().0;
    assert!(index.contains(protected));
    assert!(!index.contains(unmatched));
    assert!(!index.contains(first_real_closer));
    assert!(!index.contains(source.find("outside").unwrap()));
}

#[test]
fn conditional_index_matches_ftml_special_inline_raw_runs() {
    let source = "@@@@@@[[/iftags]]@@";
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    assert!(index.contains(3));
    assert!(!index.contains(4));
    assert!(!index.contains(source.find("[[/iftags]]").unwrap()));
    assert!(!index.contains(source.len() - 1));
}

#[test]
fn conditional_index_honors_pinned_url_adjacent_raw_delimiters() {
    let source = "https://e.test/a@@b[[/iftags]]@@tail";
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    assert!(index.contains(source.find("@@").unwrap()));
    assert!(index.contains(source.find("[[/iftags]]").unwrap()));
    assert!(index.contains(source.rfind("@@").unwrap()));
}

#[test]
fn conditional_index_skips_raw_delimiters_in_wikidot_tag_heads() {
    let source = "[[iftags +x]][[div data=\"@@\"]]body[[/iftags]]@@tail";
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    assert!(!index.contains(source.find("@@").unwrap()));
    assert!(!index.contains(source.find("[[/iftags]]").unwrap()));
    assert!(!index.contains(source.rfind("@@").unwrap()));
}

#[test]
fn conditional_index_rejects_url_owned_comment_closer() {
    let source = "[!-- https://e.test/a--] [[/iftags]] --]tail";
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    assert!(index.contains(source.find("[[/iftags]]").unwrap()));
    assert!(!index.contains(source.find("tail").unwrap()));
}

#[test]
fn conditional_index_accepts_extended_hyphen_comment_closers() {
    let source = "[!------ INT-Block Start ------]\nX\n[!------ INT-Block Ende ------]\n[[iftags +x]]\nB\n[[/iftags]]\n";
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    assert!(index.contains(source.find("INT-Block Start").unwrap()));
    assert!(!index.contains(source.find("[[iftags").unwrap()));
    assert!(!index.contains(source.rfind("[[/iftags]]").unwrap()));
}

#[test]
fn conditional_index_rejects_malformed_literal_block_closer() {
    let source = "[[code]]\n[[/code]]]\n[[/iftags]]\n[[/code]]\n[[/iftags]]";
    let index = LiteralRegionIndex::new_wikidot_conditional_syntax(source);

    let first_closer = source.find("[[/iftags]]").unwrap();
    let second_closer = source.rfind("[[/iftags]]").unwrap();
    assert!(index.contains(first_closer));
    assert!(!index.contains(second_closer));
}

#[test]
fn iftags_index_requires_physical_line_start_for_php_block_tags() {
    for (open, close) in [
        ("[[html]]", "[[/html]]"),
        ("[[code]]", "[[/code]]"),
        ("[[module CSS]]", "[[/module]]"),
    ] {
        for prefix in ["{{", "x ", "  ", "> "] {
            let source = format!(
                "[[iftags +component]]\n{prefix}{open} x\n[[/iftags]]\n\n{open}\ny\n{close}",
            );
            let index = LiteralRegionIndex::new_wikidot_iftags_syntax(&source);
            assert!(
                !index.contains(source.find("[[/iftags]]").unwrap()),
                "{open} with prefix {prefix:?}"
            );
            assert!(
                index.contains(source.find("\ny\n").unwrap() + 1),
                "{open} with prefix {prefix:?}"
            );
        }

        let wrapped = format!("{open}\n[[iftags +component]]\nx\n[[/iftags]]\n{close}");
        let index = LiteralRegionIndex::new_wikidot_iftags_syntax(&wrapped);
        assert!(
            index.contains(wrapped.find("[[/iftags]]").unwrap()),
            "{open}"
        );
    }

    let raw_source = "[[iftags +component]]\nx [[raw]]\n[[/iftags]]\n[[/raw]]";
    let raw_index = LiteralRegionIndex::new_wikidot_iftags_syntax(raw_source);
    assert!(raw_index.contains(raw_source.find("[[/iftags]]").unwrap()));

    let padded = format!(
        "[[iftags +component]]\n{}\n{{{{[[html]]}}}} x\n[[/iftags]]\n\n[[html]]\ny\n[[/html]]",
        "a".repeat(300),
    );
    let first = LiteralRegionIndex::new_wikidot_iftags_syntax(&padded);
    let second = LiteralRegionIndex::new_wikidot_iftags_syntax(&padded);
    assert_eq!(first.ranges, second.ranges);
    assert!(!second.contains(padded.find("[[/iftags]]").unwrap()));
}

#[test]
fn shallower_quote_ends_unclosed_wikidot_literal_block() {
    let source = "> [[raw]]\n> inside\noutside";
    let index = LiteralRegionIndex::new_wikidot_syntax(source);

    assert!(index.contains(source.find("inside").unwrap()));
    assert!(!index.contains(source.find("outside").unwrap()));
}

#[test]
fn quoted_block_closes_only_at_its_opening_depth() {
    let source = concat!(
        "> [[raw]]\n",
        ">> [[/raw]]\n",
        "> inside\n",
        "> [[/raw]] @@escaped@@\n",
        "outside",
    );
    let index = LiteralRegionIndex::new_wikidot_syntax(source);

    assert!(index.contains(source.find(">> [[/raw]]").unwrap()));
    assert!(index.contains(source.find("inside").unwrap()));
    assert!(index.contains(source.find("escaped").unwrap()));
    assert!(!index.contains(source.find("outside").unwrap()));
}

#[test]
fn protection_index_includes_wikidot_and_html_tag_attributes() {
    let source = concat!(
        "outside ##red|yes##\n",
        "[[span data-value=\"##red|no]] yet##\"]]body[[/span]]\n",
        "<span title='quoted > ##red|no##'>body</span>",
    );
    let index = LiteralRegionIndex::new_wikidot_protection(source);
    assert!(!index.contains(source.find("##red|yes").unwrap()));
    for offset in source.match_indices("##red|no").map(|(offset, _)| offset) {
        assert!(index.contains(offset));
    }
}

#[test]
fn html_restoration_index_includes_tags_comments_and_raw_text() {
    let source = "marker <a title='marker'>marker</a><!-- marker --><code>marker</code>";
    let index = LiteralRegionIndex::new_html_restoration(source);
    let offsets = source
        .match_indices("marker")
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    assert!(!index.contains(offsets[0]));
    assert!(index.contains(offsets[1]));
    assert!(!index.contains(offsets[2]));
    assert!(index.contains(offsets[3]));
    assert!(index.contains(offsets[4]));
}

#[test]
fn module_recognition_keeps_content_after_html_like_text_in_table_cells() {
    let source = concat!(
        "[[div class=\"table3\"]]\n",
        "||~ Item(s) ||~ Chamber ||~ Description||\n",
        "||< Precious metals, jewellery, currency.||< A ||<  Items are stored in chests, in piles, or on the floor and edges of the chamber.||\n",
        "[[/div]]\n",
        "[[footnoteblock]]\n",
        "[[module CSS]]\n",
        ".collection { display: block; }\n",
        "[[/module]]\n",
        "[[module Rate]]\n",
    );
    let index = LiteralRegionIndex::new_wikidot_module_recognition(source);

    for needle in [
        "||< Precious metals",
        "Items are stored",
        "[[/div]]",
        "[[footnoteblock]]",
        "[[module CSS]]",
        ".collection { display: block; }",
        "[[/module]]",
    ] {
        let offset = source.find(needle).expect(needle);
        assert!(!index.contains(offset), "{needle}");
    }
}

#[test]
fn sticky_note_div_inside_raw_spans_is_literal() {
    // F9 / LP-FAILURES-ADJUDICATE: live Wikidot keeps a [[div]] written
    // inside @@ raw spans literal. The `@@\n@@` at the line break is a
    // single collapsed raw opener, so the documented markup must be owned
    // by a literal region in every literal-region view.
    let source = concat!(
        "[[module ListPages]]@@\n",
        "@@[[div class=\"seed\"]]DOC@@[[/div]]@@\n",
        "@@[[/module]]",
    );
    let div = source.find("[[div class=\"seed\"]]").unwrap();
    assert!(
        LiteralRegionIndex::new_list_pages_syntax(source).contains(div),
        "list-pages literal index must own the documented [[div]]",
    );
    assert!(
        LiteralRegionIndex::new_wikidot_protection(source).contains(div),
        "wikidot protection index must own the documented [[div]]",
    );
}

#[test]
fn line_local_ranges_preserve_overlap_quotes_and_trailing_bytes() {
    let mut ranges = Vec::new();
    let raw = "@@one\r\n@@two@@@\n@@三@@@@four@@";
    assert_eq!(
        super::collect_raw_span_ranges(raw, &[], &[])
            .iter()
            .map(|r| &raw[r.clone()])
            .collect::<Vec<_>>(),
        ["@@two@@", "@@三@@"]
    );
    let source = "[[open\n[[tag 'x]]x']]\n[[[a]]]\n[[end]]!";
    ranges.clear();
    super::collect_wikidot_tag_ranges(source, &mut ranges);
    assert_eq!(
        ranges
            .iter()
            .map(|r| &source[r.clone()])
            .collect::<Vec<_>>(),
        ["[[open\n", "[[tag 'x]]x']]\n", "[[[a]]", "[[end]]!"]
    );
}

#[test]
fn block_closers_accept_ascii_case_and_overlapping_open_brackets() {
    let source = "  [[ CoDe test]]三[[[/CODE]]after\n> [[HtMl]]\n> [[/hTmL]]end";
    let mut ranges = Vec::new();
    super::collect_wikidot_block_ranges(source, &mut ranges);
    assert_eq!(
        ranges
            .iter()
            .map(|r| &source[r.clone()])
            .collect::<Vec<_>>(),
        ["[[ CoDe test]]三[[[/CODE]]", "[[HtMl]]\n> [[/hTmL]]"]
    );
}

#[test]
fn html_tag_scanner_rejects_prose_and_accepts_valid_tags() {
    let rate_repro = concat!(
        "[[module Rate]]\n",
        "<days\n",
        "LOST\n",
        "[[module CSS]]\n",
        "a > b {}\n",
        "[[/module]]\n",
        "z",
    );
    let prose_repro = concat!(
        "//<Jessie shakes her head. She's tired.>//\n",
        "[[module CSS]]\n",
        "a > b {}\n",
        "[[/module]]\n",
    );
    for source in [rate_repro, prose_repro] {
        let index = LiteralRegionIndex::new_wikidot_module_recognition(source);
        let css_start = source.find("[[module CSS]]").unwrap();
        assert!(!index.contains(css_start), "{source:?}");
    }

    for valid in [
        "</div>",
        "</div >",
        "<!DOCTYPE html>",
        "<?xml version=\"1.0\"?>",
        "<br/>",
        "<img src=\"a\" />",
        "<input disabled name=\"x\">",
        "<span title='quoted > text'>",
        "<div data-id=42>",
        "<div a = \"1\">",
    ] {
        assert_eq!(super::html_tag_end(valid, 0), Some(valid.len()), "{valid}");
    }

    for invalid in [
        "<",
        "<1>",
        "</1>",
        "</div x>",
        "<!1>",
        "<!bad\n>",
        "<!eof",
        "<br/x>",
        "<a.b>",
        "<a href=>",
        "<a href=\"unclosed>",
        "<div",
        "<a 123>",
        "<span disabled=\"x\"y>",
    ] {
        assert_eq!(super::html_tag_end(invalid, 0), None, "{invalid:?}");
    }
}

#[test]
fn recent_scans_compare_every_byte_and_keep_index_kinds_separate() {
    let prefix = "普通のテキスト".repeat(50);
    let a = format!(r#"{prefix} [[span title="nested"]]x[[/span]] [[module ListPages]]"#);
    let b = a
        .replace("span title", "span class")
        .replace("nested", "literal");
    let c = format!("{prefix} @@{}@@", "a".repeat(a.len() - prefix.len() - 5));
    assert_eq!(a.len(), c.len());
    for source in [&a, &a, &c, &c, &b, &a] {
        let expected = LiteralRegionIndex::build(source, false);
        let mut copy = LiteralRegionIndex::new_wikidot_syntax(source);
        assert_eq!(copy.ranges, expected.ranges);
        copy.ranges.clear();
        let _ = LiteralRegionIndex::new_wikidot_module_recognition(source);
        assert_eq!(
            LiteralRegionIndex::new_wikidot_syntax(source).ranges,
            expected.ranges
        );
    }
}

#[test]
fn large_scans_are_reused_only_inside_a_scope() {
    let list_pages_source = format!(
        "{}[[module ListPages]]\n%%title%%\n[[/module]]",
        "line of text\n".repeat(3000),
    );
    let source = format!("{}@@literal@@", "line of text\n".repeat(8000));
    let scan = |source: &str| ListPagesScan::for_source(source).unwrap();
    let is_retained = || {
        LAST_LIST_PAGES.with_borrow(Option::is_some)
            || LAST_MODULE.with_borrow(Option::is_some)
    };
    assert!(!Rc::ptr_eq(
        &scan(&list_pages_source),
        &scan(&list_pages_source)
    ));
    assert!(!is_retained());

    {
        let _outer = LargeScanScope::enter();
        let first = scan(&list_pages_source);
        {
            let _inner = LargeScanScope::enter();
            assert!(Rc::ptr_eq(&first, &scan(&list_pages_source)));
        }
        assert!(Rc::ptr_eq(&first, &scan(&list_pages_source)));
        let changed = list_pages_source.replacen("line", "lime", 1);
        assert!(!Rc::ptr_eq(&first, &scan(&changed)));

        let index = LiteralRegionIndex::new_wikidot_module_recognition(&source);
        assert!(index.contains(source.find("literal").unwrap()));
        assert_eq!(
            LiteralRegionIndex::new_wikidot_module_recognition(&source).ranges,
            index.ranges,
        );
        assert!(is_retained());
    }
    assert!(!is_retained());

    let small = "small source ".repeat(100);
    {
        let _scope = LargeScanScope::enter();
        scan(&list_pages_source);
        scan(&small);
    }
    assert!(!is_retained(), "a reused large buffer is released too");
    {
        let _scope = LargeScanScope::enter();
        scan(&small);
    }
    assert!(is_retained(), "small scans outlive the scope");
}

#[test]
fn scans_that_exceed_the_work_budget_are_not_retained() {
    let heads = "[[size listpages ".repeat(1_024);
    let source = format!("[[module ListPages]]{heads}");
    assert!(source.len() <= MAX_RETAINED_LIST_PAGES_SOURCE_BYTES);
    assert!(ListPagesScan::for_source(&source).is_err());
    assert!(LAST_LIST_PAGES.with_borrow(Option::is_none));
}

fn owned_text(source: &str, index: &LiteralRegionIndex) -> Vec<String> {
    index
        .ranges
        .iter()
        .map(|range| source[range.clone()].to_owned())
        .collect()
}

#[test]
fn block_and_monospace_indexes_own_only_their_syntax() {
    let source = "[[code]]\na\n[[/code]]\n{{b}} @@c@@";
    assert_eq!(
        owned_text(
            source,
            &LiteralRegionIndex::new_wikidot_block_syntax(source)
        ),
        ["[[code]]\na\n[[/code]]"],
    );
    assert_eq!(
        owned_text(
            source,
            &LiteralRegionIndex::new_wikidot_monospace_syntax(source)
        ),
        ["{{b}}"],
    );
}

#[test]
fn module_bodies_span_nested_modules_and_unclosed_tails() {
    for (source, expected) in [
        (
            "a[[module A]]b[[/module]]c",
            vec!["[[module A]]b[[/module]]"],
        ),
        (
            "[[module A]][[module B]]x[[/module]]y[[/module]]z",
            vec!["[[module A]][[module B]]x[[/module]]y[[/module]]"],
        ),
        ("a[[/module]]b[[ MODULE A ]]c", vec!["[[ MODULE A ]]c"]),
        ("@@[[module A]]@@b[[/module]]", vec![]),
        ("[[modules]]a", vec![]),
    ] {
        assert_eq!(
            owned_text(source, &LiteralRegionIndex::new_wikidot_module_body(source)),
            expected,
            "{source}",
        );
    }
}

#[test]
fn an_exhausted_list_pages_scan_owns_the_whole_source() {
    let source = format!("[[module ListPages]]{}", "[[size listpages ".repeat(1_024));
    for index in [
        LiteralRegionIndex::new_list_pages_syntax(&source),
        LiteralRegionIndex::new_already_projected_list_pages_syntax(&source),
        LiteralRegionIndex::new_count_pages_syntax(&source),
    ] {
        assert_eq!(index.ranges, std::slice::from_ref(&(0..source.len())));
    }
}

#[test]
fn conditional_scans_are_reused_for_the_same_source() {
    let source = format!("{}@@literal@@", "line of text\n".repeat(30));
    let first = LiteralRegionIndex::new_wikidot_conditional_syntax(&source);
    let second = LiteralRegionIndex::new_wikidot_conditional_syntax(&source);
    assert_eq!(first.ranges, second.ranges);
    assert_eq!(owned_text(&source, &first), ["@@literal@@"]);
}

#[test]
fn coalescing_drops_empty_ranges_and_joins_touching_ones() {
    assert_eq!(
        super::coalesce_sorted_ranges(vec![1..1, 2..4, 4..6, 5..5, 8..9]),
        [2..6, 8..9],
    );
}

#[test]
fn rendered_literals_ignore_declarations_and_keep_unclosed_bodies() {
    for (source, literal, live) in [
        ("<pre>a<!doctype x>b</pre>live", "b", "live"),
        ("<pre>a<pre/>b</pre>c", "b", "c"),
        ("<pre>a<pre>b</pre>c</pre>d", "c", "d"),
        ("live <pre>rest", "rest", "live"),
    ] {
        let index = LiteralRegionIndex::new_html_restoration(source);
        assert!(index.contains(source.rfind(literal).unwrap()), "{source}");
        assert!(!index.contains(source.find(live).unwrap()), "{source}");
    }
}
