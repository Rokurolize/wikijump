use super::super::tests::parse_and_render_wikidot;
use super::*;

const ORDINARY: &str =
    r#"[[iframe https://example.com bogus=bare width="41" height="42"]]"#;
const BLOCKED: &str = concat!(
    r#"<iframe src="https://example.com" align="" frameborder="" "#,
    r#"height="42" scrolling="" width="" class="" style=""></iframe>"#,
);

fn bibliography(contents: &str) -> String {
    format!("[[bibliography]]\n+ Title\n{contents}\n[[/bibliography]]")
}

fn embed(html: &str) -> String {
    format!("[[embedvideo]]{html}[[/embedvideo]]")
}

#[test]
fn closed_bibliography_preserves_the_identical_ordinary_iframe_after_it() {
    let bibliography = bibliography(&embed(BLOCKED));
    let html = parse_and_render_wikidot(&format!("{bibliography}\n\n{ORDINARY}"));
    assert!(
        html.contains(&format!(
            "{WIKIDOT_EMBED_VIDEO_NO_MATCH}</div><p>{BLOCKED}</p>"
        )),
        "{html}"
    );
    assert_eq!(html.matches(BLOCKED).count(), 1, "{html}");
}

#[test]
fn ordinary_iframes_and_html_blocks_keep_their_markup_around_bibliographies() {
    let bibliography = bibliography(&embed(BLOCKED));
    let html_blocks = concat!(
        "[[html]]\n<p>first</p>\n[[/html]]\n\n",
        "[[html class=\"wrapper\" style=\" height: 42px; \"]]\n<p>second</p>\n[[/html]]",
    );
    let class = r#"[[iframe https://example.com class=" before after "]]"#;
    let after = format!("{class}\n\n{html_blocks}");
    let source = format!(
        "{ORDINARY}\n\n{bibliography}\n\n{ORDINARY}\n\n{bibliography}\n\n{after}"
    );
    let html = parse_and_render_wikidot(&source);
    let ordinary = format!("<p>{BLOCKED}</p>");
    assert!(html.starts_with(&ordinary), "{html}");
    assert_eq!(html.matches(&ordinary).count(), 2, "{html}");
    assert_eq!(
        html.matches(WIKIDOT_EMBED_VIDEO_NO_MATCH).count(),
        2,
        "{html}"
    );
    assert!(html.ends_with(&parse_and_render_wikidot(&after)), "{html}");
}

#[test]
fn identical_iframes_in_a_bibliography_follow_their_source_order() {
    let source = bibliography(&format!("{ORDINARY}\n\n{}\n\n{ORDINARY}", embed(BLOCKED)));
    let html = parse_and_render_wikidot(&source);
    let (before, after) = html.split_once(WIKIDOT_EMBED_VIDEO_NO_MATCH).unwrap();
    assert_eq!(before.matches(BLOCKED).count(), 1, "{html}");
    assert_eq!(after.matches(BLOCKED).count(), 1, "{html}");
}

#[test]
fn guard_collisions_keep_the_source_and_tree_values() {
    let source = "WikijumpBibliographyIframeGuard0XClass";
    let tree = SyntaxTree {
        elements: vec![Element::Text(Cow::Borrowed(
            "WikijumpBibliographyIframeGuard1XClass",
        ))],
        ..SyntaxTree::default()
    };
    let rewrites = HashMap::from([(
        Cow::Borrowed("iframe"),
        Some("WikijumpBibliographyIframeGuard2XClass".to_owned()),
    )]);
    let guards = IframeGuards::new(source, &tree, &rewrites);
    assert_eq!(guards.prefix, "WikijumpBibliographyIframeGuard3X");

    let bibliography = bibliography(&embed(BLOCKED));
    let authored =
        format!(r#"[[iframe https://example.com class="{source}" height="42"]]"#);
    let html = parse_and_render_wikidot(&format!("{bibliography}\n\n{authored}"));
    assert!(
        html.ends_with(&parse_and_render_wikidot(&authored)),
        "{html}"
    );
}

fn render(tree: &SyntaxTree<'_>) -> String {
    use ftml::render::{Render, html::HtmlRender};
    use ftml::settings::{WikitextMode, WikitextSettings};

    HtmlRender
        .render(
            tree,
            &ftml::data::PageInfo::dummy(),
            &WikitextSettings::from_mode(
                WikitextMode::Page,
                ftml::layout::Layout::Wikidot,
            ),
        )
        .body
}

fn block(index: usize) -> Element<'static> {
    Element::BibliographyBlock {
        index,
        title: None,
        hide: false,
    }
}

fn entry(bibliography: &mut Bibliography<'static>, elements: Vec<Element<'static>>) {
    bibliography.add(Cow::Borrowed("reference"), elements);
}

fn iframe_element() -> Element<'static> {
    let mut attributes = AttributeMap::new();
    attributes.insert("height", Cow::Borrowed("42"));
    Element::Iframe {
        url: Box::new(Cow::Borrowed("https://example.com")),
        attributes,
        source: None,
    }
}

fn embed_element(html: &str) -> Element<'static> {
    Element::Embed(Box::new(Embed::Iframe {
        url: Cow::Borrowed("https://example.com"),
        html: Cow::Owned(html.to_owned()),
    }))
}

#[test]
fn bibliography_actions_follow_the_rendered_block_order() {
    let mut tree = SyntaxTree {
        elements: vec![block(2), block(1), block(0)],
        ..SyntaxTree::default()
    };
    let mut first = Bibliography::new();
    entry(&mut first, vec![embed_element(BLOCKED)]);
    let mut second = Bibliography::new();
    entry(&mut second, vec![iframe_element()]);
    tree.bibliographies.push(first);
    tree.bibliographies.push(second);
    let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
    let mut html = render(&rewrites.guarded_tree(&tree));
    rewrites.apply(&tree, &mut html, render);
    assert!(
        html.find(BLOCKED).unwrap() < html.find(WIKIDOT_EMBED_VIDEO_NO_MATCH).unwrap(),
        "{html}"
    );
    assert_eq!(html.matches(BLOCKED).count(), 1, "{html}");
}

#[test]
fn omitted_closers_and_non_empty_tails_do_not_consume_an_empty_iframe_action() {
    use ftml::tree::{Container, ContainerType, Heading, HeadingLevel};

    let anchor_paragraph = Element::Container(Box::new(Container::new(
        ContainerType::Paragraph,
        vec![Element::Anchor {
            target: None,
            attributes: AttributeMap::new(),
            elements: Box::new(vec![iframe_element()]),
        }],
        AttributeMap::new(),
    )));
    let heading = Element::Container(Box::new(Container::new(
        ContainerType::Header(Heading {
            level: HeadingLevel::Two,
            has_toc: false,
        }),
        vec![iframe_element(), Element::Text(Cow::Borrowed("tail"))],
        AttributeMap::new(),
    )));
    let mut tree = SyntaxTree {
        elements: vec![block(0)],
        ..SyntaxTree::default()
    };
    let mut bibliography = Bibliography::new();
    entry(&mut bibliography, vec![heading]);
    entry(&mut bibliography, vec![embed_element(BLOCKED)]);
    entry(&mut bibliography, vec![anchor_paragraph]);
    tree.bibliographies.push(bibliography);
    let original = render(&tree);
    assert!(original.contains("tail</iframe>"), "{original}");
    assert_eq!(original.matches("</iframe>").count(), 2, "{original}");

    let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
    let mut plan = HashMap::new();
    rewrites.plan_bibliography(
        tree.bibliographies.get_bibliography(0),
        &render,
        &mut plan,
    );
    assert_eq!(plan[BLOCKED], [Some(None)]);
    let mut html = render(&rewrites.guarded_tree(&tree));
    rewrites.apply(&tree, &mut html, render);
    assert_eq!(
        html,
        original.replace(BLOCKED, WIKIDOT_EMBED_VIDEO_NO_MATCH)
    );
}

#[test]
fn html_and_video_guards_restore_bytes_for_whitespace_and_existing_classes() {
    let mut tree = SyntaxTree::default();
    for (class, style) in [
        ("", ""),
        (" authored ", ""),
        ("", "  height: 42px;  "),
        (" authored ", " height: 42px; "),
    ] {
        let mut attributes = AttributeMap::new();
        attributes.insert("class", Cow::Borrowed(class));
        attributes.insert("style", Cow::Borrowed(style));
        tree.elements.push(Element::Html {
            contents: Box::new(Cow::Borrowed("<p>hello</p>")),
            attributes,
            index: None,
        });
    }
    tree.elements.extend([
        Element::Embed(Box::new(Embed::Youtube {
            video_id: Cow::Borrowed(" id with spaces "),
        })),
        Element::Embed(Box::new(Embed::Vimeo {
            video_id: Cow::Borrowed(" 123 "),
        })),
    ]);
    let expected = render(&tree);
    let mut bibliography = Bibliography::new();
    entry(&mut bibliography, vec![embed_element(BLOCKED)]);
    tree.bibliographies.push(bibliography);
    let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
    let mut html = render(&rewrites.guarded_tree(&tree));
    assert_eq!(html.matches(&rewrites.guards.prefix).count(), 6, "{html}");
    rewrites.guards.strip(&mut html);
    assert_eq!(html, expected);
}

#[test]
fn guards_reach_iframes_in_the_toc_and_footnotes() {
    let mut tree = SyntaxTree {
        table_of_contents: vec![iframe_element()],
        footnotes: vec![vec![iframe_element()]],
        ..SyntaxTree::default()
    };
    let mut bibliography = Bibliography::new();
    entry(&mut bibliography, vec![embed_element(BLOCKED)]);
    tree.bibliographies.push(bibliography);

    let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
    let guarded = rewrites.guarded_tree(&tree);
    for element in [&guarded.table_of_contents[0], &guarded.footnotes[0][0]] {
        let Element::Iframe { attributes, .. } = element else {
            unreachable!()
        };
        assert_eq!(
            attributes.get().get("class").unwrap(),
            &rewrites.guards.class
        );
    }
    assert_eq!(guarded.bibliographies, tree.bibliographies);
}

#[test]
fn rendered_toc_and_footnote_blocks_take_their_place_in_the_rewrite_plan() {
    let mut tree = SyntaxTree {
        elements: vec![
            Element::TableOfContents {
                attributes: AttributeMap::new(),
                align: None,
                wikidot_label_spans: Box::default(),
            },
            block(1),
            Element::FootnoteBlock {
                title: None,
                hide: false,
                wikidot_wrappers: Box::default(),
                wikidot_inline_suffix: false,
                wikidot_inline_prefix: false,
                wikidot_tail_attached: false,
                wikidot_head_attached: false,
            },
            block(2),
        ],
        table_of_contents: vec![block(0)],
        footnotes: vec![vec![block(3)]],
        ..SyntaxTree::default()
    };
    for element in [
        iframe_element(),
        embed_element(BLOCKED),
        iframe_element(),
        embed_element(BLOCKED),
    ] {
        let mut bibliography = Bibliography::new();
        entry(&mut bibliography, vec![element]);
        tree.bibliographies.push(bibliography);
    }
    let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
    let mut html = render(&rewrites.guarded_tree(&tree));
    rewrites.apply(&tree, &mut html, render);
    let iframes: Vec<_> = html
        .match_indices(BLOCKED)
        .map(|(index, _)| index)
        .collect();
    let errors: Vec<_> = html
        .match_indices(WIKIDOT_EMBED_VIDEO_NO_MATCH)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(iframes.len(), 2, "{html}");
    assert_eq!(errors.len(), 2, "{html}");
    assert!(
        iframes[0] < errors[0] && errors[0] < errors[1] && errors[1] < iframes[1],
        "{html}"
    );

    tree.elements.remove(2);
    tree.needs_footnote_block = true;
    let rewrites = BibliographyIframeRewrites::collect(&tree, "").unwrap();
    let mut html = render(&rewrites.guarded_tree(&tree));
    rewrites.apply(&tree, &mut html, render);
    let (before_footnotes, footnotes) = html
        .split_once(r#"<div class="footnotes-footer">"#)
        .unwrap();
    assert_eq!(before_footnotes.matches(BLOCKED).count(), 2, "{html}");
    assert_eq!(
        before_footnotes
            .matches(WIKIDOT_EMBED_VIDEO_NO_MATCH)
            .count(),
        1,
        "{html}"
    );
    assert!(footnotes.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH), "{html}");
}

#[test]
fn bibliography_embed_candidates_match_ftml_serialized_iframe_html() {
    let blocked_allowfullscreen = concat!(
        r#"<iframe src="https://media.example.com/player" width="640" height="360""#,
        r#" frameborder="0" allowfullscreen></iframe>"#,
    );
    let blocked_whitespace = concat!(
        r#"<iframe src="https://media.example.com/player" width="640" height="360""#,
        r#" frameborder="0">   </iframe>"#,
    );
    let blocked_entity_title = concat!(
        r#"<iframe src="https://media.example.com/player" width="640" height="360""#,
        r#" frameborder="0" title="a &amp; b &#150; c"></iframe>"#,
    );
    for raw in [
        blocked_allowfullscreen,
        blocked_whitespace,
        blocked_entity_title,
    ] {
        for source in [
            bibliography(&embed(raw)),
            bibliography(&format!("{ORDINARY}\n\n{}", embed(raw))),
        ] {
            let html = parse_and_render_wikidot(&source);
            assert!(!html.contains("media.example.com"), "{source}\n{html}");
            assert!(
                html.contains(WIKIDOT_EMBED_VIDEO_NO_MATCH),
                "{source}\n{html}"
            );
            if source.contains(ORDINARY) {
                assert_eq!(html.matches(BLOCKED).count(), 1, "{source}\n{html}");
            }
        }
    }

    let allowed_allowfullscreen = concat!(
        r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
        r#" frameborder="0" allowfullscreen></iframe>"#,
    );
    let html = parse_and_render_wikidot(&bibliography(&embed(allowed_allowfullscreen)));
    assert!(
        html.contains(concat!(
            r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
            r#" frameborder="0" allowfullscreen="allowfullscreen"></iframe>"#,
        )),
        "{html}"
    );

    let allowed_entity_title = concat!(
        r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
        r#" frameborder="0" title='a &#150; b'></iframe>"#,
    );
    let html = parse_and_render_wikidot(&bibliography(&embed(allowed_entity_title)));
    assert!(
        html.contains(concat!(
            r#"<iframe src="https://player.vimeo.com/video/1" width="640" height="360""#,
            r#" frameborder="0" title="a – b"></iframe>"#,
        )),
        "{html}"
    );
}
