use super::color_and_inline_protection::{
    ProtectedWikidotColorSpans, ProtectedWikidotInlineHtml,
};
use super::html_fragments::{CompatHtmlFragments, html_fragment_text};
use super::text_fragments::CompatTextFragments;
use ftml::data::PageRef;
use ftml::tree::{
    Container, DefinitionListItem, Element, LinkLabel, LinkLocation, LinkType, ListItem,
    PartialElement, SyntaxTree,
};
use std::borrow::Cow;
use wikidot_normalize::normalize;

const MAX_DEPTH: usize = 512;

pub(in crate::services::render) fn restore_compat_text_in_link_targets(
    tree: &mut SyntaxTree<'_>,
    fragments: &CompatTextFragments,
) {
    if fragments.is_empty() {
        return;
    }
    restore_elements(&mut tree.elements, fragments, 0);
    restore_elements(&mut tree.table_of_contents, fragments, 0);
    for footnote in &mut tree.footnotes {
        restore_elements(footnote, fragments, 0);
    }
}

/// Table-of-contents entry names are text: ftml builds them by rendering
/// the heading's elements as text, so any protection marker left in a
/// heading lands in the entry name as inert text. The post-render markup
/// restores would then turn those markers back into live markup inside
/// the entry link (a protected `##color|...##` span in a heading produced
/// a `<span>` inside its table-of-contents anchor). Restore the markup
/// fragment families in entry names as the text they wrap instead, so
/// the post-render restores have nothing left to convert there. The
/// heading itself keeps its markers and restores as markup as before.
pub(in crate::services::render) fn restore_html_fragments_as_text_in_table_of_contents(
    tree: &mut SyntaxTree<'_>,
    color_spans: &ProtectedWikidotColorSpans,
    compat_html: &CompatHtmlFragments,
    inline_html: &[ProtectedWikidotInlineHtml],
) {
    if color_spans.fragments.is_empty()
        && compat_html.is_empty()
        && inline_html.is_empty()
    {
        return;
    }
    scrub_table_of_contents_labels(
        &mut tree.table_of_contents,
        color_spans,
        compat_html,
        inline_html,
    );
}

fn scrub_table_of_contents_labels(
    elements: &mut [Element<'_>],
    color_spans: &ProtectedWikidotColorSpans,
    compat_html: &CompatHtmlFragments,
    inline_html: &[ProtectedWikidotInlineHtml],
) {
    for element in elements {
        match element {
            Element::Link {
                ltype: LinkType::TableOfContents,
                label: LinkLabel::Text(text),
                ..
            } => {
                let mut restored = text.as_ref().to_owned();
                for span in inline_html {
                    if restored.contains(&span.marker) {
                        restored = restored
                            .replace(&span.marker, &html_fragment_text(&span.html));
                    }
                }
                restored = color_spans.fragments.restore_as_text(&restored);
                restored = compat_html.restore_as_text(&restored);
                if restored != text.as_ref() {
                    *text = Cow::Owned(restored);
                }
            }
            Element::List { items, .. } => {
                for item in items {
                    match item {
                        ListItem::Elements { elements, .. } => {
                            scrub_table_of_contents_labels(
                                elements,
                                color_spans,
                                compat_html,
                                inline_html,
                            );
                        }
                        ListItem::SubList { element } => {
                            scrub_table_of_contents_labels(
                                std::slice::from_mut(element.as_mut()),
                                color_spans,
                                compat_html,
                                inline_html,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn restore_elements(
    elements: &mut [Element<'_>],
    fragments: &CompatTextFragments,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for element in elements {
        restore_element(element, fragments, depth);
    }
}

fn restore_element(
    element: &mut Element<'_>,
    fragments: &CompatTextFragments,
    depth: usize,
) {
    let next = depth + 1;
    match element {
        Element::Link { link, label, .. } => {
            let derived = label_derived_from_target(label, link, fragments);
            restore_location(link, fragments);
            restore_label(label, link, derived, fragments);
        }
        Element::Image(image) => {
            if let Some(link) = &mut image.link {
                restore_location(link, fragments);
            }
        }
        Element::Container(container) => {
            let ctype = container.ctype();
            let attributes = container.attributes().clone();
            let placeholder = Container::new(ctype, Vec::new(), attributes.clone());
            let mut children: Vec<Element<'_>> =
                std::mem::replace(container, placeholder).into();
            restore_elements(&mut children, fragments, next);
            *container = Container::new(ctype, children, attributes);
        }
        Element::Table(table) => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    restore_elements(&mut cell.elements, fragments, next);
                }
            }
        }
        Element::TabView(tabs) => {
            for tab in tabs {
                restore_elements(tab.elements_mut(), fragments, next);
            }
        }
        Element::Anchor { elements, .. } => {
            restore_elements(elements, fragments, next);
        }
        Element::Color {
            color, elements, ..
        } => {
            if fragments.contains_marker(color) {
                *color = Cow::Owned(fragments.restore_ignoring_case(color));
            }
            restore_elements(elements, fragments, next);
        }
        Element::WikidotBlockFrame(frame) => {
            restore_elements(&mut frame.children, fragments, next);
        }
        Element::Collapsible(collapsible) => {
            restore_elements(&mut collapsible.elements, fragments, next);
        }
        Element::Include(include) => {
            restore_elements(&mut include.elements, fragments, next);
        }
        Element::List { items, .. } => {
            for item in items {
                restore_list_item(item, fragments, next);
            }
        }
        Element::DefinitionList(items) => {
            for DefinitionListItem {
                key_elements,
                value_elements,
                ..
            } in items
            {
                restore_elements(key_elements, fragments, next);
                restore_elements(value_elements, fragments, next);
            }
        }
        Element::Partial(partial) => match partial {
            PartialElement::ListItem(item) => restore_list_item(item, fragments, next),
            PartialElement::TableRow(row) => {
                for cell in &mut row.cells {
                    restore_elements(&mut cell.elements, fragments, next);
                }
            }
            PartialElement::TableCell(cell) => {
                restore_elements(&mut cell.elements, fragments, next);
            }
            PartialElement::Tab(tab) => {
                restore_elements(&mut tab.elements, fragments, next)
            }
            _ => {}
        },
        _ => {}
    }
}

fn restore_list_item(
    item: &mut ListItem<'_>,
    fragments: &CompatTextFragments,
    depth: usize,
) {
    match item {
        ListItem::Elements { elements, .. } => {
            restore_elements(elements, fragments, depth)
        }
        ListItem::SubList { element } => restore_element(element, fragments, depth),
    }
}

fn restore_location(location: &mut LinkLocation<'_>, fragments: &CompatTextFragments) {
    match location {
        LinkLocation::Page(PageRef { site, page, extra }) => {
            if fragments.contains_marker(page) {
                let mut restored = fragments.restore_ignoring_case(page);
                normalize(&mut restored);
                *page = restored;
            }
            if let Some(site) = site {
                restore_string(site, fragments);
            }
            if let Some(extra) = extra {
                restore_string(extra, fragments);
            }
        }
        LinkLocation::Url(url) => {
            if fragments.contains_marker(url) {
                *url = Cow::Owned(fragments.restore_ignoring_case(url));
            }
        }
    }
}

fn restore_string(value: &mut String, fragments: &CompatTextFragments) {
    if fragments.contains_marker(value) {
        *value = fragments.restore_ignoring_case(value);
    }
}

fn label_derived_from_target(
    label: &LinkLabel<'_>,
    location: &LinkLocation<'_>,
    fragments: &CompatTextFragments,
) -> bool {
    match (label, location) {
        (
            LinkLabel::Text(text) | LinkLabel::Title(text),
            LinkLocation::Page(PageRef { site, page, .. }),
        ) => {
            fragments.contains_marker(text)
                && match site {
                    None => text.as_ref() == page.as_str(),
                    Some(site) => {
                        text.as_ref() == page.as_str()
                            || text.as_ref() == format!("{site}:{page}")
                    }
                }
        }
        _ => false,
    }
}

fn restore_label(
    label: &mut LinkLabel<'_>,
    location: &LinkLocation<'_>,
    derived: bool,
    fragments: &CompatTextFragments,
) {
    if derived {
        if let LinkLocation::Page(PageRef { site, page, .. }) = location {
            let text = match site {
                Some(site) => format!("{site}:{page}"),
                None => page.clone(),
            };
            *label = match label {
                LinkLabel::Title(_) => LinkLabel::Title(Cow::Owned(text)),
                _ => LinkLabel::Text(Cow::Owned(text)),
            };
        }
        return;
    }
    match label {
        LinkLabel::Text(text) | LinkLabel::Slug(text) | LinkLabel::Title(text)
            if fragments.contains_marker(text) =>
        {
            *text = Cow::Owned(fragments.restore_ignoring_case(text));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::restore_compat_text_in_link_targets;
    use crate::services::render::compat::text_fragments::{
        COMPAT_TEXT_MARKER_PREFIX, CompatTextFragments,
    };
    use ftml::data::PageInfo;
    use ftml::layout::Layout;
    use ftml::render::Render;
    use ftml::render::html::HtmlRender;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use ftml::tree::Element;

    #[test]
    fn restores_markers_inside_block_frame_color_and_anchor_elements() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut fragments = CompatTextFragments::new("");
        let page_marker = fragments.push("authorpage");
        let color_marker = fragments.push("##");
        let wikitext = format!(
            concat!(
                "[[div class=\"title\"]]\n++* [[[{page_marker}|]]]\n[[/div]]\n\n",
                "##{color_marker}var(--c-builtin)|x## ##red|y##\n\n",
                "[[a href=\"/ok\"]][[[{page_marker}|label]]][[/a]]\n",
            ),
            page_marker = page_marker,
            color_marker = color_marker,
        );
        let tokens = ftml::tokenize(&wikitext);
        let (mut tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        assert!(
            tree.elements
                .iter()
                .any(|el| matches!(el, Element::WikidotBlockFrame(_))),
            "{:#?}",
            tree.elements
        );

        restore_compat_text_in_link_targets(&mut tree, &fragments);

        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        assert!(
            html.contains(r#"<a href="/authorpage">authorpage</a>"#),
            "{html}"
        );
        assert!(html.contains(r#"color: ##var(--c-builtin)"#), "{html}");
        assert!(html.contains(r#"color: red"#), "{html}");
        assert!(
            html.contains(r#"<a href="/authorpage">label</a>"#),
            "{html}"
        );
        assert!(
            !html
                .to_ascii_uppercase()
                .contains(COMPAT_TEXT_MARKER_PREFIX),
            "{html}"
        );
    }
}
