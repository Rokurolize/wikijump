/*
 * services/render/footnote_dom.rs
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

const DIV_OPEN: &str = "<div";
const DIV_CLOSE: &str = "</div>";

pub fn enclose_list_pages_footnote_footer(html: &str) -> String {
    const WRAPPER_OPENS: [&str; 2] = [
        r#"<div class="list-pages-box">"#,
        r#"<div class="list-pages-item">"#,
    ];
    const FOOTNOTES_OPEN: &str = r#"<div class="footnotes-footer">"#;

    let mut enclosed = html.to_owned();
    let mut search_start = 0usize;
    while let Some(relative_start) = enclosed[search_start..].find(FOOTNOTES_OPEN) {
        crate::scan_work::record_scan_work();
        let mut footnotes_start = search_start + relative_start;
        loop {
            crate::scan_work::record_scan_work();
            let close_end = enclosed[..footnotes_start]
                .trim_end_matches([' ', '\t', '\r', '\n'])
                .len();
            let Some(before_close) = enclosed[..close_end].strip_suffix(DIV_CLOSE) else {
                break;
            };
            let close_start = before_close.len();
            let Some(wrapper_start) = WRAPPER_OPENS
                .iter()
                .filter_map(|wrapper| enclosed[..close_start].rfind(wrapper))
                .find(|start| balanced_div_end(&enclosed, *start) == Some(close_end))
            else {
                break;
            };
            let Some(footnotes_end) = balanced_div_end(&enclosed, footnotes_start) else {
                break;
            };
            if !wrapper_owns_footnote_footer(
                &enclosed[wrapper_start..close_end],
                &enclosed[footnotes_start..footnotes_end],
            ) {
                break;
            }

            let move_start = enclosed[..close_start]
                .trim_end_matches([' ', '\t', '\r', '\n'])
                .len();
            let moved_close = enclosed[move_start..close_end].to_owned();
            enclosed.replace_range(move_start..close_end, "");
            footnotes_start -= moved_close.len();
            let insertion = footnotes_end - moved_close.len();
            enclosed.insert_str(insertion, &moved_close);
        }
        search_start = footnotes_start + FOOTNOTES_OPEN.len();
    }
    enclosed
}

fn wrapper_owns_footnote_footer(wrapper_html: &str, footer_html: &str) -> bool {
    const FOOTNOTE_ID_PREFIX: &str = r#"id="footnote-"#;
    let mut cursor = 0usize;
    let mut saw_footnote = false;
    while let Some(relative) = footer_html[cursor..].find(FOOTNOTE_ID_PREFIX) {
        let id_start = cursor + relative + FOOTNOTE_ID_PREFIX.len();
        let Some(id_end_rel) = footer_html[id_start..].find('"') else {
            return false;
        };
        let number = &footer_html[id_start..id_start + id_end_rel];
        cursor = id_start + id_end_rel + 1;
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        saw_footnote = true;
        let exact_ref = format!(r#"id="footnoteref-{number}""#);
        let multi_ref = format!(r#"id="footnoteref-{number}-"#);
        if !wrapper_html.contains(&exact_ref) && !wrapper_html.contains(&multi_ref) {
            return false;
        }
    }
    saw_footnote
}

fn balanced_div_end(html: &str, start: usize) -> Option<usize> {
    let html = html.as_bytes();
    let mut depth = 1usize;
    let mut cursor = start + DIV_OPEN.len();
    while cursor < html.len() {
        crate::scan_work::record_scan_work();
        if html[cursor..].starts_with(DIV_OPEN.as_bytes()) {
            depth += 1;
            cursor += DIV_OPEN.len();
        } else if html[cursor..].starts_with(DIV_CLOSE.as_bytes()) {
            depth -= 1;
            cursor += DIV_CLOSE.len();
            if depth == 0 {
                return Some(cursor);
            }
        } else {
            cursor += 1;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_an_adjacent_generated_footer_inside_a_list_pages_wrapper() {
        let html = concat!(
            r#"<div class="list-pages-box"><p>HEAD<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;">1</a></sup></p>"#,
            "\n    </div>",
            r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
            r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div>"#,
        );

        let enclosed = enclose_list_pages_footnote_footer(html);

        assert_eq!(
            enclosed,
            concat!(
                r#"<div class="list-pages-box"><p>HEAD<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;">1</a></sup></p>"#,
                r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
                r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div>"#,
                "\n    </div>",
            ),
        );
    }

    #[test]
    fn keeps_an_adjacent_generated_footer_inside_the_list_pages_item() {
        let html = concat!(
            r#"<div class="list-pages-box"><div class="list-pages-item"><p>ROW<sup class="footnoteref"><a id="footnoteref-1-ref-1" href="javascript:;">1</a></sup></p>"#,
            "</div></div>",
            r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
            r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div>"#,
        );

        let enclosed = enclose_list_pages_footnote_footer(html);

        assert_eq!(
            enclosed,
            concat!(
                r#"<div class="list-pages-box"><div class="list-pages-item"><p>ROW<sup class="footnoteref"><a id="footnoteref-1-ref-1" href="javascript:;">1</a></sup></p>"#,
                r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
                r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div>"#,
                "</div></div>",
            ),
        );
    }

    #[test]
    fn keeps_page_footnotes_outside_a_trailing_list_pages_wrapper() {
        let page_only = concat!(
            r#"<p>BODY<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;">1</a></sup></p>"#,
            r#"<div class="list-pages-box"><div class="list-pages-item"><p>ROW</p></div></div>"#,
            r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
            r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div>"#,
        );
        assert_eq!(enclose_list_pages_footnote_footer(page_only), page_only);

        let mixed = concat!(
            r#"<p>BODY<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;">1</a></sup></p>"#,
            r#"<div class="list-pages-box"><div class="list-pages-item"><p>ROW<sup class="footnoteref"><a id="footnoteref-2" href="javascript:;">2</a></sup></p></div></div>"#,
            r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
            r#"<div class="footnote-footer" id="footnote-1">ONE</div>"#,
            r#"<div class="footnote-footer" id="footnote-2">TWO</div></div>"#,
        );
        assert_eq!(enclose_list_pages_footnote_footer(mixed), mixed);

        let box_header_only = concat!(
            r#"<div class="list-pages-box"><p>PRE<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;">1</a></sup></p>"#,
            r#"<div class="list-pages-item"><p>ROW</p></div></div>"#,
            r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
            r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div>"#,
        );
        assert_eq!(
            enclose_list_pages_footnote_footer(box_header_only),
            concat!(
                r#"<div class="list-pages-box"><p>PRE<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;">1</a></sup></p>"#,
                r#"<div class="list-pages-item"><p>ROW</p></div>"#,
                r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
                r#"<div class="footnote-footer" id="footnote-1">NOTE</div></div></div>"#,
            ),
        );

        for unowned in [
            concat!(
                r#"<div class="list-pages-box"><p>HEAD</p></div>"#,
                r#"<div class="footnotes-footer"><div class="title">Footnotes</div>"#,
                r#"<div class="footnote-footer" id="footnote-bad">NOTE</div></div>"#,
            ),
            concat!(
                r#"<div class="list-pages-box"><p>HEAD</p></div>"#,
                r#"<div class="footnotes-footer"><div class="footnote-footer" id="footnote-1>NOTE</div></div>"#,
            ),
        ] {
            assert_eq!(enclose_list_pages_footnote_footer(unowned), unowned);
        }
    }

    #[test]
    fn ignores_a_nonclosing_utf8_prefix_before_a_footnote_footer() {
        let html = concat!(
            r#"<div class="list-pages-box">a。abcd"#,
            r#"<div class="footnotes-footer"><div class="title">Footnotes</div></div>"#,
        );

        assert_eq!(enclose_list_pages_footnote_footer(html), html);
    }

    #[test]
    fn unbalanced_wrappers_and_footers_are_left_alone() {
        for html in [
            r#"<div class="list-pages-box"><p>x</p></div><div class="footnotes-footer">"#,
            r#"<div class="list-pages-box"><div></div><div class="footnotes-footer"></div>"#,
            r#"<div class="other"></div><div class="footnotes-footer"></div>"#,
        ] {
            assert_eq!(enclose_list_pages_footnote_footer(html), html);
        }
    }
}
