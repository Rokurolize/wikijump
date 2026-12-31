/*
 * services/render/service/native_list/tests.rs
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

use super::*;

fn inline(value: &str) -> String {
    render_native_list_inline_html_with_titles(value, None)
}

#[test]
fn balanced_list_end_follows_nesting_and_rejects_broken_markup() {
    for (html, expected) in [
        ("<ul><li>a</li></ul>after", Some("<ul><li>a</li></ul>")),
        (
            "<ul><li><ul></ul></li></ul></ul>",
            Some("<ul><li><ul></ul></li></ul>"),
        ),
        ("</ul><ul></ul>", None),
        ("<ul><li>open", None),
        ("no list", None),
    ] {
        assert_eq!(
            find_balanced_ul_end(html).map(|end| &html[..end]),
            expected,
            "{html}"
        );
    }
}

#[test]
fn numbered_rows_become_one_ordered_list_with_span_continuations() {
    for (source, expected) in [
        (
            "# one\n# two\ntail\n",
            "<ol data-wikijump-compat-listpages=\"1\">\n<li>one</li>\n<li>two</li>\n</ol>\ntail\n",
        ),
        (
            "# one _\n[[span class=\"note\"]]two[[/span]]\n# three\n",
            "<ol data-wikijump-compat-listpages=\"1\">\n<li>one<br>\n<span class=\"note\">two</span></li>\n<li>three</li>\n</ol>\n",
        ),
        (
            "# one\n[[span class=\"note\"]] [[/span]]\n",
            "<ol data-wikijump-compat-listpages=\"1\">\n<li>one<br>\n</li>\n</ol>\n",
        ),
        (
            "# one _\n[[span]]two[[/span]] three\n",
            "<ol data-wikijump-compat-listpages=\"1\">\n<li>one _</li>\n</ol>\n[[span]]two[[/span]] three\n",
        ),
    ] {
        assert_eq!(
            render_list_pages_numbered_rows_with_titles(source, None),
            expected,
            "{source}"
        );
    }
}

#[test]
fn numbered_rows_with_a_footnote_stay_wikitext() {
    let source =
        "# one[[FOOTNOTE]]note[[/footnote]]\n[[span]]x[[/span]]\n# two\n\n# three\n";
    assert_eq!(
        render_list_pages_numbered_rows_with_titles(source, None),
        "# one[[FOOTNOTE]]note[[/footnote]]\n[[span]]x[[/span]]\n# two\n\n<ol data-wikijump-compat-listpages=\"1\">\n<li>three</li>\n</ol>\n",
    );
}

#[test]
fn a_bracketed_multibyte_line_after_a_numbered_row_stays_literal() {
    assert_eq!(
        render_list_pages_numbered_rows_with_titles("# 一\n[[日本語]]\n", None),
        "<ol data-wikijump-compat-listpages=\"1\">\n<li>一</li>\n</ol>\n[[日本語]]\n",
    );
}

#[test]
fn table_rows_need_a_header_or_centered_marker_on_every_line() {
    for source in ["", "\n \n", "||~ a ||\n|| b ||", "||~ a ||\nplain"] {
        assert_eq!(render_list_pages_table_rows(source), None, "{source}");
    }
}

#[test]
fn table_cells_escape_unknown_tags_and_leave_nameless_users_literal() {
    assert_eq!(
        render_list_pages_table_rows("||= <b>x</b> 1 < 2 [[user  ]] & ||"),
        Some(
            concat!(
                r#"<table class="wiki-content-table" data-wikijump-compat-listpages="1">"#,
                r#"<tr><td style="text-align: center;">"#,
                "&lt;b&gt;x&lt;/b&gt; 1 &lt; 2 [[user  ]] &amp;</td></tr></table>",
            )
            .to_owned()
        ),
    );
}

#[test]
fn table_user_slugs_drop_combining_marks() {
    assert_eq!(list_pages_table_user_slug("Zoe\u{301} -- B 2 "), "zoe-b-2");
}

#[test]
fn inline_links_render_each_wikidot_form() {
    for (source, expected) in [
        ("[[[[some page]]]]", r#"<a href="/some-page">some page</a>"#),
        ("[[[scp-173]]]", r#"<a href="/scp-173">SCP-173</a>"#),
        ("[[[a|b & c]]]", r#"<a href="/a">b &amp; c</a>"#),
        ("[/a_page label]", r#"<a href="/a-page">label</a>"#),
        (
            "[[*user example-user]]",
            r#"<span class="printuser"><a href="http://www.wikidot.com/user:info/example-user">example-user</a></span>"#,
        ),
        (
            "[wikipedia:Cat the cat]",
            r#"<a href="https://en.wikipedia.org/wiki/Cat" onclick="window.open(this.href, '_blank'); return false;">the cat</a>"#,
        ),
        (
            "[*https://example.com/a label]",
            r#"<a href="https://example.com/a">label</a>"#,
        ),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
}

#[test]
fn link_addresses_with_an_ampersand_are_escaped_once() {
    for (source, expected) in [
        (
            "[https://example.com/?a=1&b=2 x & y]",
            r#"<a href="https://example.com/?a=1&amp;b=2">x &amp; y</a>"#,
        ),
        (
            "[/search?a=1&b=2 x]",
            r#"<a href="/search?a=1&amp;b=2">x</a>"#,
        ),
        (
            "[wikipedia:AT&T]",
            r#"<a href="https://en.wikipedia.org/wiki/AT&amp;T" onclick="window.open(this.href, '_blank'); return false;">AT&amp;T</a>"#,
        ),
        (
            "[[[*https://example.com/?a=1&b=2]]]",
            r#"<a target="_blank" href="https://example.com/?a=1&amp;b=2">https://example.com/?a=1&amp;b=2</a>"#,
        ),
        (
            "[[*user a&b]]",
            r#"<span class="printuser"><a href="http://www.wikidot.com/user:info/a&amp;b">a&amp;b</a></span>"#,
        ),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
}

#[test]
fn authored_markup_and_entities_in_link_parts_stay_text() {
    for (source, expected) in [
        (
            "[https://example.com/<img> <b>]",
            r#"<a href="https://example.com/&lt;img&gt;">&lt;b&gt;</a>"#,
        ),
        (
            "[https://example.com/&lt; x]",
            r#"<a href="https://example.com/&amp;lt;">x</a>"#,
        ),
        (
            r#"[https://example.com/"onclick=" x]"#,
            r#"<a href="https://example.com/&quot;onclick=&quot;">x</a>"#,
        ),
        (
            "[wikipedia:<b> <i>]",
            r#"<a href="https://en.wikipedia.org/wiki/&lt;b&gt;" onclick="window.open(this.href, '_blank'); return false;">&lt;i&gt;</a>"#,
        ),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
}

#[test]
fn double_slashes_become_italics_only_around_text() {
    for (source, expected) in [
        ("a //b// c", "a <em>b</em> c"),
        ("//a //b// c", "<em>a //b</em> c"),
        ("//open", "//open"),
        ("//a///", "//a///"),
        ("a // b //", "a // b //"),
        ("http://example.com", "http://example.com"),
        (
            "[[span]]//a//[[/span]] //b//",
            "<span><em>a</em></span> <em>b</em>",
        ),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
    assert_eq!(
        render_native_list_inline_wikidot_italics("//a// < //b//"),
        "<em>a</em> < <em>b</em>"
    );
}

#[test]
fn inline_spans_nest_and_leave_other_markers_literal() {
    for (source, expected) in [
        (
            "a [[spanner]] [[span class=\"n\"]]x [[span]]y[[/span]] z[[/span]] < b",
            "a [[spanner]] <span class=\"n\">x <span>y</span> z</span> &lt; b",
        ),
        (
            "[[span]]a [[spanner]] b[[/span]]",
            "<span>a [[spanner]] b</span>",
        ),
        (
            "[[span]]x [[span y[[/span]] z[[/span]]",
            "<span>x [[span y</span> z[[/span]]",
        ),
        ("[[span]]a [[span b", "[[span]]a [[span b"),
    ] {
        assert_eq!(
            render_native_list_inline_wikidot_spans(source),
            expected,
            "{source}"
        );
    }
}

#[test]
fn spans_nested_past_the_limit_stay_literal() {
    let depth = MAX_NATIVE_LIST_WIKIDOT_SPAN_NESTING;
    let source = format!(
        "{}x{}",
        "[[span]]".repeat(depth + 1),
        "[[/span]]".repeat(depth + 1)
    );
    assert_eq!(
        render_native_list_inline_wikidot_spans(&source),
        format!(
            "{}[[span]]x[[/span]]{}",
            "<span>".repeat(depth),
            "</span>".repeat(depth)
        ),
    );
}

#[test]
fn only_a_complete_span_marker_opens_a_span() {
    for (marker, expected) in [
        (" [[ SPAN class=\"a\" ]] ", Some("<span class=\"a\">")),
        ("[[span]]", Some("<span>")),
        ("[[span", None),
        ("span]]", None),
        ("[[sp]]", None),
        ("[[spanner]]", None),
        ("[[span title=\"<b>\"]]", None),
        ("[[日本語]]", None),
    ] {
        assert_eq!(
            wikidot_inline_span_marker_open(marker).as_deref(),
            expected,
            "{marker}"
        );
    }
}

#[test]
fn page_links_without_a_label_describe_their_target() {
    for (target, expected) in [
        (
            "https://example.com/a",
            r#"<a href="https://example.com/a">https://example.com/a</a>"#,
        ),
        ("Some _ Page", r#"<a href="/some-page">Some _ Page</a>"#),
        ("a--b", r#"<a href="/a--b">A  B</a>"#),
        ("scp-173-a.b", r#"<a href="/scp-173-a.b">Scp 173 A.b</a>"#),
        ("scp-173-", r#"<a href="/scp-173">Scp 173 </a>"#),
    ] {
        assert_eq!(
            render_native_list_page_link(target, None, None),
            expected,
            "{target}"
        );
    }
}

#[test]
fn page_link_slugs_reject_targets_that_are_not_local_pages() {
    for (target, expected) in [
        (" Component:Some Page ", Some("component:some-page")),
        ("", None),
        ("#toc", None),
        ("http://example.com", None),
        (":other:page", None),
        ("a?b", None),
        ("a/b", None),
        ("--", None),
        ("日本", None),
    ] {
        assert_eq!(
            native_list_page_link_slug(target).as_deref(),
            expected,
            "{target}"
        );
    }
    assert_eq!(
        native_list_page_link_slug(&"a".repeat(256)),
        Some("a".repeat(256))
    );
    assert_eq!(native_list_page_link_slug(&"a".repeat(257)), None);
}

#[test]
fn title_lookup_collects_links_that_show_no_label() {
    let slugs = collect_wikidot_compat_empty_label_link_slugs(concat!(
        "[[[[quad]]]] [[[[a?b]]]] [[[plain]]] [[[c/d]]] ",
        "[[[blank| ]]] [[[e=f|]]] [[[labeled|Label]]]",
    ));
    assert_eq!(
        slugs.into_iter().collect::<Vec<_>>(),
        ["blank", "plain", "quad"]
    );
}

#[test]
fn title_lookup_stops_at_its_page_limit_for_every_link_form() {
    for (open, close) in [("[[[[", "]]]]"), ("[[[", "]]]"), ("[[[", "|]]]")] {
        let source = (0..=MAX_WIKIDOT_COMPAT_FALLBACK_TITLE_LINKS)
            .map(|index| format!("{open}page-{index:03}{close}\n"))
            .collect::<String>();
        let slugs = collect_wikidot_compat_empty_label_link_slugs(&source);
        assert_eq!(slugs.len(), MAX_WIKIDOT_COMPAT_FALLBACK_TITLE_LINKS);
        assert_eq!(slugs.last().map(String::as_str), Some("page-127"));
    }
}
