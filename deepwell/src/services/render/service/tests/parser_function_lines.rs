use super::*;
use crate::services::render::compat::WikidotHtmlBlockEmission;
use crate::services::render::service::resolve_wikidot_parser_functions_outside_list_pages;

#[test]
fn space_only_parser_function_lines_match_the_php_reference() {
    for (source, expected) in [
        (
            "A\n[[#if false | x ]] [[#if false | y ]]\nB",
            "<p>A<br />\n<br />\nB</p>",
        ),
        ("A\n [[#if false | x ]]\nB", "<p>A<br />\n<br />\nB</p>"),
        ("A\n[[#if false | x ]] \nB", "<p>A<br />\n<br />\nB</p>"),
        ("A\n\t[[#if false | x ]]\nB", "<p>A<br />\n<br />\nB</p>"),
        (
            "A\n[[#ifexpr 0 | x ]] [[#ifexpr 0 | y ]]\nB",
            "<p>A<br />\n<br />\nB</p>",
        ),
        (
            "A\n[[#if false | x\nq | ]] [[#if false | y ]]\nB",
            "<p>A<br />\n<br />\nB</p>",
        ),
        (
            "A\n [[#if false | x ]]\n [[#if false | y ]]\nB",
            "<p>A<br />\n<br />\n<br />\nB</p>",
        ),
        ("A\n[[#if false | x ]]\nB", "<p>A</p>\n<p>B</p>"),
        (
            "A\n\n[[#if false | x ]] [[#if false | y ]]\n\nB",
            "<p>A</p>\n<p>B</p>",
        ),
        (
            "A\n [[#if true | T ]] [[#if false | y ]]\nB",
            "<p>A<br />\nT<br />\nB</p>",
        ),
        (
            "[[div]]\nA\n[[/div]]\n[[#if false | x ]] [[#if false | y ]]\n[[div]]\nB\n[[/div]]",
            "<div>\n<p>A</p>\n</div>\n<div>\n<p>B</p>\n</div>",
        ),
    ] {
        assert_eq!(
            render_wikidot_trimmed_page_body(source).replace('\n', ""),
            expected.replace('\n', ""),
            "{source:?}",
        );
    }
}

#[test]
fn space_only_parser_function_lines_stay_resolved_inside_heads_and_literal_regions() {
    for (source, expected) in [
        (
            "[[module Example\n [[#if false | x ]]\nkey=\"v\"]]",
            "[[module Example\n \nkey=\"v\"]]",
        ),
        (
            "[[code]]\n [[#if false | x ]]\n[[/code]]",
            "[[code]]\n [[#if false | x ]]\n[[/code]]",
        ),
        (
            "[[module ListPages]]\n [[#if %%x%% | y ]]\n[[/module]]",
            "[[module ListPages]]\n [[#if %%x%% | y ]]\n[[/module]]",
        ),
        ("A\n [[#if false | x\nB", "A\n [[#if false | x\nB"),
        ("A ]]\n [[#if false | x ]]z\nB", "A ]]\n z\nB"),
    ] {
        assert_eq!(
            resolve_wikidot_parser_functions_outside_list_pages(source),
            expected,
            "{source:?}",
        );
    }
}

#[test]
fn deferring_space_only_parser_function_lines_is_idempotent() {
    let once = resolve_wikidot_parser_functions_outside_list_pages(
        "A\n[[#if false | x ]] [[#if false | y ]]\nB",
    );

    assert_eq!(once, "A\n [[#if false | ]]\nB");
    assert_eq!(
        resolve_wikidot_parser_functions_outside_list_pages(&once),
        once,
    );
}

#[test]
fn oversized_fallback_resolves_deferred_parser_function_lines() {
    let output = RenderService::render_oversized_wikidot_compatibility_fallback(
        "A\n [[#if false | ]]\nB",
        None,
        &Config::integration_testing(),
        None,
        None,
        WikidotHtmlBlockEmission::default(),
    );

    assert!(output.body.contains("A\n \nB"), "{}", output.body);
}
