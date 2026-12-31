use super::*;

#[test]
fn quote_balance_counts_only_unescaped_quotes() {
    for balanced in [r#"abc"#, r#""a""#, r#""a\\""#, r#"'a'"#, r#""""#] {
        let (head, quote) = if balanced.contains('\'') {
            (balanced, b'\'')
        } else {
            (balanced, b'"')
        };
        assert!(
            list_pages_head_quotes_are_balanced(head, quote),
            "{balanced:?}"
        );
    }

    assert!(!list_pages_head_quotes_are_balanced(r#""a"#, b'"'));
    assert!(!list_pages_head_quotes_are_balanced(r#""a\""#, b'"'));
    assert!(!list_pages_head_quotes_are_balanced(r#"'a"#, b'\''));
    assert!(list_pages_head_quotes_are_balanced(r#""a""#, b'"'));
    assert!(!list_pages_head_double_quotes_are_balanced(r#""a"#));
    assert!(list_pages_head_double_quotes_are_balanced(r#""a""#));
}

#[test]
fn nested_module_tokens_are_detected_through_whitespace_and_closing_markers() {
    for module in [
        "[[module ListPages]]",
        "[[ module ListPages]]",
        "[[/module]]",
        "[[module_ ListPages]]",
        "[[MoDuLe ListPages]]",
    ] {
        assert!(
            list_pages_head_contains_nested_module_token(module),
            "{module}"
        );
    }
    for not_module in ["[[a]]", "[[moduleX]]", "no brackets", ""] {
        assert!(
            !list_pages_head_contains_nested_module_token(not_module),
            "{not_module}"
        );
    }
}

#[test]
fn bracket_tokens_require_a_closed_pair_and_reject_nested_modules() {
    for supported in ["", "[[a]]", "[[a]] [[b]]", "plain"] {
        assert!(
            list_pages_head_bracket_tokens_are_supported(supported),
            "{supported}"
        );
    }
    for unsupported in [
        "[a]",
        "[a]]",
        "x [ y",
        "a ]] b",
        "[[a]",
        "[[module x]]",
        "[[/module]]",
    ] {
        assert!(
            !list_pages_head_bracket_tokens_are_supported(unsupported),
            "{unsupported}"
        );
    }
}

#[test]
fn definite_invalid_heads_do_not_execute() {
    for invalid in [
        "a\u{000b}b",
        "a\u{000c}b",
        "a\u{00a0}b",
        "[[!-- comment --]]",
        "x --] y",
        "[[a]",
        "]",
        "tags='unbalanced",
    ] {
        assert!(
            !list_pages_definite_invalid_head_can_execute(invalid),
            "{invalid:?}"
        );
    }

    assert!(list_pages_definite_invalid_head_can_execute("ListPages"));
    assert!(list_pages_definite_invalid_head_can_execute(
        r#"ListPages tags="a""#
    ));
    assert!(!list_pages_definite_invalid_head_can_execute(
        r#"ListPages tags="[[module x]]""#
    ));
}

#[test]
fn backslash_escaping_depends_on_parity() {
    for (source, start, expected) in [
        ("[[a]]", 0, false),
        (r"\[[a]]", 1, true),
        (r"\\[[a]]", 2, false),
        (r"x\[[a]]", 2, true),
        (r"x\\[[a]]", 3, false),
        (r"x\\\[[a]]", 4, true),
    ] {
        assert_eq!(
            source_block_open_is_backslash_escaped(source, start),
            expected,
            "{source:?} at {start}",
        );
    }
}

#[test]
fn url_value_quote_recognition_requires_the_at_url_prefix() {
    let starts = |value: &str, quote: usize| {
        list_pages_url_value_quote_starts_at(value.as_bytes(), quote)
    };
    assert!(starts(r#""@URL""#, 0));
    assert!(starts(r#""@url|""#, 0));
    assert!(!starts(r#""@URL ""#, 0));
    assert!(!starts(r#""@URL""#, 5));
    assert!(!starts(r#""other""#, 0));

    let ends = |value: &str, quote: usize, lower_bound: usize| {
        list_pages_url_value_quote_ends_at(value.as_bytes(), quote, lower_bound)
    };
    assert!(ends(r#""@URL""#, 5, 0));
    assert!(!ends(r#""other""#, 5, 0));
    assert!(!ends(r#""@URL"x""#, 7, 0));
    assert!(!ends("abc", 3, 0));
    assert!(ends(r#"xx"@URL""#, 7, 2));
}

#[test]
fn empty_list_pages_assignment_leaves_later_arguments_and_body_available() {
    let source = concat!(
        "[[module ListPages category=\"*\" limit=\"1\" order=\"name\" prependLine=]]\n",
        "ROW|%%fullname%%\n",
        "[[/module]]",
    );
    let modules = find_list_pages_module_matches(source);

    assert_eq!(modules.len(), 1, "{modules:#?}");
    assert!(list_pages_runtime_head_can_execute(modules[0].head));
    assert!(!modules[0].preserve_original, "{modules:#?}");
    assert_eq!(modules[0].body, "\nROW|%%fullname%%\n");

    let arguments = wikidot_list_pages_arguments(modules[0].head);
    assert_eq!(
        arguments
            .iter()
            .map(|argument| (argument.key, argument.op, argument.value))
            .collect::<Vec<_>>(),
        vec![
            ("category", "=", "*"),
            ("limit", "=", "1"),
            ("order", "=", "name")
        ],
    );
}

fn generic_head_is_valid(source: &str) -> bool {
    let tokens = TextTokenCursor::new(source);
    let scan = WikidotTagArgumentScan::new(source.as_bytes(), 0, &mut tokens.clone());
    let head_end = source.rfind("]]").unwrap();
    validate_generic_head_arguments(source.as_bytes(), head_end, scan, &tokens).valid
}

#[test]
fn generic_heads_need_complete_quoted_arguments() {
    for source in [
        "[[div]]",
        "[[div ]]",
        "[[div a=\"b\"]]",
        "[[div a = \"b\"  c-d=\"e\"\n]]",
        "[[div a=\"b\"c\" d=\"e\"]]",
        "[[div a=\"b\" $=\"c\"]]",
        "[[div a=\"b\\\nc\"]]",
        "[[image a=b.png link=/x alt=\"c\"]]",
    ] {
        assert!(generic_head_is_valid(source), "{source:?}");
    }
    for source in [
        "[[div $]]",
        "[[div a]]",
        "[[div a=]]",
        "[[div a=b]]",
        "[[div a='b']]",
        "[[div a=\"b]]",
        "[[div a=\"b\nc\"]]",
        "[[div a=\"b\"]] c]]",
    ] {
        assert!(!generic_head_is_valid(source), "{source:?}");
    }
}

#[test]
fn a_head_that_ends_inside_its_spacing_is_invalid() {
    let source = "[[div \n\n]]";
    let tokens = TextTokenCursor::new(source);
    let scan = WikidotTagArgumentScan::new(source.as_bytes(), 0, &mut tokens.clone());
    let end = source.find("\n\n").unwrap();
    assert!(
        !validate_generic_head_arguments(source.as_bytes(), end, scan, &tokens).valid
    );
}

#[test]
fn generic_quotes_end_at_a_boundary_or_before_the_next_key() {
    for (tail, expected) in [
        ("", (true, 0)),
        ("\n", (true, 1)),
        ("]] x", (true, 1)),
        ("x", (false, 1)),
        ("  ", (true, 2)),
        (" \n", (false, 2)),
        (" ]] x", (true, 2)),
        (" a=", (true, 3)),
        (" =", (false, 2)),
        (" a b=", (true, 5)),
        (" $", (false, 2)),
    ] {
        let source = format!("\"{tail}");
        assert_eq!(
            pinned_double_quote_ends_generic_argument(
                source.as_bytes(),
                0,
                source.len(),
                &TextTokenCursor::new(&source),
            ),
            expected,
            "{tail:?}",
        );
    }
}

#[test]
fn module_heads_are_graded_by_their_arguments() {
    use ModuleHeadValidation::{DefiniteInvalid, RuntimeSafe, ValidRuntimeUnsafe};
    for (head, list_pages, expected) in [
        ("", true, RuntimeSafe),
        ("limit=1 name=\"x\"", true, RuntimeSafe),
        ("rating>5", true, RuntimeSafe),
        ("rating<>\"5\"", true, RuntimeSafe),
        ("_field!=\"x\"", true, RuntimeSafe),
        ("a=\"1\"", false, RuntimeSafe),
        ("foo@bar.example=\"x\"", true, ValidRuntimeUnsafe),
        ("https://e.test/a =\"x\"", true, ValidRuntimeUnsafe),
        ("{$name}=\"x\"", true, ValidRuntimeUnsafe),
        ("name=\"a\"[!-- b --]", true, ValidRuntimeUnsafe),
        ("name=a\"b", true, ValidRuntimeUnsafe),
        ("https://e.test/a=\"x\"", true, DefiniteInvalid),
        ("{$name=\"x\"", true, DefiniteInvalid),
        ("{$}=\"x\"", true, DefiniteInvalid),
        ("{$a b}=\"x\"", true, DefiniteInvalid),
        ("é=\"x\"", true, DefiniteInvalid),
        ("a!=\"x\"", false, DefiniteInvalid),
        ("a!b", false, DefiniteInvalid),
        ("category>5", true, DefiniteInvalid),
        ("name=\"a\"[!-- b", true, DefiniteInvalid),
        ("name=\"a", true, DefiniteInvalid),
        ("name=a]b", true, DefiniteInvalid),
        ("name=a\u{3000}b", true, DefiniteInvalid),
        ("name=", true, DefiniteInvalid),
        ("name=1", false, DefiniteInvalid),
    ] {
        assert_eq!(
            validate_module_head(head, list_pages),
            expected,
            "{head:?} {list_pages}",
        );
    }
}

#[test]
fn nested_head_tokens_without_a_name_are_not_modules() {
    assert!(!nested_list_pages_head_token_is_module(b"[[ ]]", 0));
    assert!(nested_list_pages_head_token_is_module(b"[[ / module ]]", 0));
}

#[test]
fn argument_boundaries_after_a_quote() {
    for (tail, expected) in [
        ("", true),
        ("  ", true),
        (" ]]", true),
        (" ]", false),
        (" a=", true),
        (" a = ", true),
        (" a", false),
        (" _a!=", true),
        (" a!=\"", true),
        (" a!=b", false),
        (" rating>=  5", true),
        (" rating<> \0\"5", true),
        (" mailto:a=", false),
        (" $=", false),
    ] {
        let source = format!("\"{tail}");
        assert_eq!(
            scanner_argument_boundary_at(
                source.as_bytes(),
                1,
                &TextTokenCursor::new(&source),
            ),
            expected,
            "{tail:?}",
        );
    }
}
