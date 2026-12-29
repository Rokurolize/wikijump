/*
 * services/render/service/tests/alignment.rs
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

fn assert_renders(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(
            render_wikidot_page_body_with_compat_restore(source),
            *expected,
            "{source:?}",
        );
    }
}

#[test]
fn closers_after_content_end_the_alignment_block() {
    assert_renders(&[
        (
            "[[=]]\nA[[/=]]",
            r#"<div style="text-align: center;"><p>A</p></div>"#,
        ),
        (
            "[[>]]\nA[[/>]]",
            r#"<div style="text-align: right;"><p>A</p></div>"#,
        ),
        (
            "[[<]]\n* a[[/<]]",
            "<div style=\"text-align: left;\"><ul>\n<li>a</li>\n</ul></div>",
        ),
    ]);
}

#[test]
fn repeated_opener_prints_inside_the_paired_block() {
    assert_renders(&[(
        "[[=]]\n[[=]]\nx\n[[/=]]",
        "<div style=\"text-align: center;\"><p>[[=]]<br />\nx</p></div>",
    )]);
}

#[test]
fn comment_after_opener_keeps_the_alignment_block() {
    assert_renders(&[(
        "[[>]][!-- x --]\n[[/>]]",
        r#"<div style="text-align: right;"></div>"#,
    )]);
}

#[test]
fn indented_opener_after_text_prints_the_pair() {
    assert_renders(&[(
        "z\n [[=]]\nA\n[[/=]]\n\nz",
        "<p>z<br />\n[[=]]<br />\nA<br />\n[[/=]]</p><p>z</p>",
    )]);
}

#[test]
fn nested_pairs_render_and_code_markers_stay_literal() {
    let html = render_wikidot_page_body_with_compat_restore(
        "[[=]]\n[[<]]\nbody\n[[/<]]\n[[/=]]\n[[code]]\n[[=]]\n[[/code]]\n",
    );
    assert!(
        html.contains(concat!(
            r#"<div style="text-align: center;"><div style="text-align: left;">"#,
            "<p>body</p></div></div>",
        )),
        "{html}",
    );
    assert_eq!(html.matches("[[=]]").count(), 1, "{html}");
    assert!(!html.contains("[[/"), "{html}");
}

#[test]
fn commented_alignment_blocks_are_hidden() {
    assert_renders(&[("[!--\n[[>]]\nbody\n[[/>]]\n--]\nz", "<p>z</p>")]);
}

#[test]
fn rate_widget_renders_directly_inside_a_native_right_alignment_block() {
    let page_info = fallback_test_page_info("rate", "Rate");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let widget = r#"<div class="page-rate-widget-box">rating</div>"#;
    let mut fragments = CompatHtmlFragments::new("");
    let marker = fragments.push_block_html(widget.to_owned());
    let mut source = format!("[[>]]\n{marker}\n[[/>]]");
    ftml::preprocess_for_layout(&mut source, settings.layout);
    let tokens = ftml::tokenize(&source);
    let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
    assert!(errors.is_empty(), "{errors:#?}");
    let html = HtmlRender.render(&tree, &page_info, &settings).body;

    assert_eq!(
        RenderService::restore_wikidot_render_compatibility_for_context_with_resources(
            &fragments.restore(&html),
            None,
            &Config::integration_testing(),
            true,
            &[],
        ),
        format!(r#"<div style="text-align: right;">{widget}</div>"#),
    );
}

#[test]
fn lone_opener_before_a_blank_line_does_not_open_a_div() {
    assert_renders(&[("[[=]]\n\nA", "<p>[[=]]</p><p>A</p>")]);
}

#[test]
fn leading_blank_lines_are_trimmed_before_alignment_blocks() {
    let expected = r#"<div style="text-align: center;"><p>A</p></div>"#;
    assert_renders(&[
        ("[[=]]\nA\n[[/=]]", expected),
        ("\r\n\t\n[[=]]\nA\n[[/=]]", expected),
    ]);
}
