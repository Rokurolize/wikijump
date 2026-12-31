use super::html_fragments::CompatHtmlFragments;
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
    compat_html: &CompatHtmlFragments,
) {
    if compat_html.is_empty() {
        return;
    }
    scrub_table_of_contents_labels(&mut tree.table_of_contents, compat_html);
}

pub(in crate::services::render) fn split_compat_markers_from_emails(
    tree: &mut SyntaxTree<'_>,
    compat_text: &CompatTextFragments,
    compat_html: &CompatHtmlFragments,
) {
    if compat_text.is_empty() && compat_html.is_empty() {
        return;
    }
    let matcher = EmailMarkerMatcher {
        compat_text,
        compat_html,
    };
    split_emails_in_vec(&mut tree.elements, &matcher, 0);
    split_emails_in_vec(&mut tree.table_of_contents, &matcher, 0);
    for footnote in &mut tree.footnotes {
        split_emails_in_vec(footnote, &matcher, 0);
    }
}

struct EmailMarkerMatcher<'a> {
    compat_text: &'a CompatTextFragments,
    compat_html: &'a CompatHtmlFragments,
}

impl EmailMarkerMatcher<'_> {
    fn contains_any(&self, text: &str) -> bool {
        self.compat_text.contains_marker(text) || self.compat_html.contains_marker(text)
    }

    fn leading_marker_len(&self, text: &str) -> Option<usize> {
        self.compat_text
            .issued_marker_len_at(text)
            .or_else(|| self.compat_html.issued_marker_len_at(text))
    }

    fn trailing_marker_len(&self, text: &str) -> Option<usize> {
        self.compat_text
            .trailing_marker_len(text)
            .or_else(|| self.compat_html.trailing_marker_len(text))
    }
}

fn is_single_ftml_email(text: &str) -> bool {
    let tokens = ftml::tokenize(text);
    let mut inner = tokens.tokens().iter().filter(|token| {
        !matches!(
            token.token,
            ftml::parsing::Token::InputStart | ftml::parsing::Token::InputEnd
        )
    });
    matches!(
        (inner.next(), inner.next()),
        (Some(token), None)
            if token.token == ftml::parsing::Token::Email && token.slice_in(text) == text
    )
}

fn elements_contain_marker_email(
    elements: &[Element<'_>],
    matcher: &EmailMarkerMatcher<'_>,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    elements
        .iter()
        .any(|element| element_contains_marker_email(element, matcher, depth))
}

fn element_contains_marker_email(
    element: &Element<'_>,
    matcher: &EmailMarkerMatcher<'_>,
    depth: usize,
) -> bool {
    let next = depth + 1;
    match element {
        Element::Email(email) => matcher.contains_any(email.as_ref()),
        Element::Container(container) => {
            elements_contain_marker_email(container.elements(), matcher, next)
        }
        Element::Table(table) => table.rows.iter().any(|row| {
            row.cells
                .iter()
                .any(|cell| elements_contain_marker_email(&cell.elements, matcher, next))
        }),
        Element::TabView(tabs) => tabs
            .iter()
            .any(|tab| elements_contain_marker_email(tab.elements(), matcher, next)),
        Element::Anchor { elements, .. } => {
            elements_contain_marker_email(elements, matcher, next)
        }
        Element::Color(color) => {
            elements_contain_marker_email(&color.elements, matcher, next)
        }
        Element::WikidotBlockFrame(frame) => {
            elements_contain_marker_email(&frame.children, matcher, next)
        }
        Element::Collapsible(collapsible) => {
            elements_contain_marker_email(&collapsible.elements, matcher, next)
        }
        Element::Include(include) => {
            elements_contain_marker_email(&include.elements, matcher, next)
        }
        Element::List { items, .. } => items
            .iter()
            .any(|item| list_item_contains_marker_email(item, matcher, next)),
        Element::DefinitionList(items) => items.iter().any(|item| {
            elements_contain_marker_email(&item.key_elements, matcher, next)
                || elements_contain_marker_email(&item.value_elements, matcher, next)
        }),
        Element::Partial(partial) => match partial {
            PartialElement::ListItem(item) => {
                list_item_contains_marker_email(item, matcher, next)
            }
            PartialElement::TableRow(row) => row
                .cells
                .iter()
                .any(|cell| elements_contain_marker_email(&cell.elements, matcher, next)),
            PartialElement::TableCell(cell) => {
                elements_contain_marker_email(&cell.elements, matcher, next)
            }
            PartialElement::Tab(tab) => {
                elements_contain_marker_email(&tab.elements, matcher, next)
            }
            _ => false,
        },
        _ => false,
    }
}

fn list_item_contains_marker_email(
    item: &ListItem<'_>,
    matcher: &EmailMarkerMatcher<'_>,
    depth: usize,
) -> bool {
    match item {
        ListItem::Elements { elements, .. } => {
            elements_contain_marker_email(elements, matcher, depth)
        }
        ListItem::SubList { element } => {
            element_contains_marker_email(element, matcher, depth)
        }
    }
}

fn split_emails_in_vec<'t>(
    elements: &mut Vec<Element<'t>>,
    matcher: &EmailMarkerMatcher<'_>,
    depth: usize,
) {
    if !elements_contain_marker_email(elements, matcher, depth) {
        return;
    }
    let original = std::mem::take(elements);
    elements.reserve(original.len());
    for mut element in original {
        match element {
            Element::Email(email) if matcher.contains_any(email.as_ref()) => {
                push_split_email(elements, email, matcher);
            }
            _ => {
                split_emails_in_element(&mut element, matcher, depth);
                elements.push(element);
            }
        }
    }
}

fn push_split_email<'t>(
    out: &mut Vec<Element<'t>>,
    email: Cow<'t, str>,
    matcher: &EmailMarkerMatcher<'_>,
) {
    let text = email.as_ref();
    let mut prefix_end = 0;
    while let Some(len) = matcher.leading_marker_len(&text[prefix_end..]) {
        prefix_end += len;
    }
    let mut suffix_start = text.len();
    while suffix_start > prefix_end {
        let Some(len) = matcher.trailing_marker_len(&text[prefix_end..suffix_start])
        else {
            break;
        };
        suffix_start -= len;
    }
    let prefix = &text[..prefix_end];
    let middle = &text[prefix_end..suffix_start];
    let suffix = &text[suffix_start..];
    if !matcher.contains_any(middle) && is_single_ftml_email(middle) {
        if !prefix.is_empty() {
            out.push(Element::Text(Cow::Owned(prefix.to_owned())));
        }
        out.push(Element::Email(Cow::Owned(middle.to_owned())));
        if !suffix.is_empty() {
            out.push(Element::Text(Cow::Owned(suffix.to_owned())));
        }
    } else {
        out.push(Element::Text(email));
    }
}

fn split_emails_in_element(
    element: &mut Element<'_>,
    matcher: &EmailMarkerMatcher<'_>,
    depth: usize,
) {
    let next = depth + 1;
    match element {
        Element::Container(container) => {
            if !elements_contain_marker_email(container.elements(), matcher, next) {
                return;
            }
            let ctype = container.ctype();
            let attributes = container.attributes().clone();
            let placeholder = Container::new(ctype, Vec::new(), attributes.clone());
            let mut children: Vec<Element<'_>> =
                std::mem::replace(container.as_mut(), placeholder).into();
            split_emails_in_vec(&mut children, matcher, next);
            *container.as_mut() = Container::new(ctype, children, attributes);
        }
        Element::Table(table) => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    split_emails_in_vec(&mut cell.elements, matcher, next);
                }
            }
        }
        Element::TabView(tabs) => {
            for tab in tabs {
                split_emails_in_vec(tab.elements_mut(), matcher, next);
            }
        }
        Element::Anchor { elements, .. } => {
            split_emails_in_vec(elements, matcher, next);
        }
        Element::Color(color) => {
            split_emails_in_vec(&mut color.elements, matcher, next);
        }
        Element::WikidotBlockFrame(frame) => {
            split_emails_in_vec(&mut frame.children, matcher, next);
        }
        Element::Collapsible(collapsible) => {
            split_emails_in_vec(&mut collapsible.elements, matcher, next);
        }
        Element::Include(include) => {
            split_emails_in_vec(&mut include.elements, matcher, next);
        }
        Element::List { items, .. } => {
            for item in items.iter_mut() {
                split_emails_in_list_item(item, matcher, next);
            }
        }
        Element::DefinitionList(items) => {
            for item in items {
                split_emails_in_vec(&mut item.key_elements, matcher, next);
                split_emails_in_vec(&mut item.value_elements, matcher, next);
            }
        }
        Element::Partial(partial) => match partial {
            PartialElement::ListItem(item) => {
                split_emails_in_list_item(item, matcher, next)
            }
            PartialElement::TableRow(row) => {
                for cell in &mut row.cells {
                    split_emails_in_vec(&mut cell.elements, matcher, next);
                }
            }
            PartialElement::TableCell(cell) => {
                split_emails_in_vec(&mut cell.elements, matcher, next);
            }
            PartialElement::Tab(tab) => {
                split_emails_in_vec(&mut tab.elements, matcher, next);
            }
            _ => {}
        },
        _ => {}
    }
}

fn split_emails_in_list_item(
    item: &mut ListItem<'_>,
    matcher: &EmailMarkerMatcher<'_>,
    depth: usize,
) {
    match item {
        ListItem::Elements { elements, .. } => {
            split_emails_in_vec(elements, matcher, depth);
        }
        ListItem::SubList { element } => {
            split_emails_in_element(element, matcher, depth);
        }
    }
}

fn scrub_table_of_contents_labels(
    elements: &mut [Element<'_>],
    compat_html: &CompatHtmlFragments,
) {
    for element in elements {
        match element {
            Element::Link {
                ltype: LinkType::TableOfContents,
                label,
                ..
            } => {
                if let LinkLabel::Text(text) = label.as_mut() {
                    let restored = compat_html.restore_as_text(text.as_ref());
                    if restored != text.as_ref() {
                        *text = Cow::Owned(restored);
                    }
                }
            }
            Element::List { items, .. } => {
                for item in items.iter_mut() {
                    match item {
                        ListItem::Elements { elements, .. } => {
                            scrub_table_of_contents_labels(elements, compat_html);
                        }
                        ListItem::SubList { element } => {
                            scrub_table_of_contents_labels(
                                std::slice::from_mut(element.as_mut()),
                                compat_html,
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
                std::mem::replace(container.as_mut(), placeholder).into();
            restore_elements(&mut children, fragments, next);
            *container.as_mut() = Container::new(ctype, children, attributes);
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
        Element::Color(color) => {
            if fragments.contains_marker(&color.color) {
                color.color = Cow::Owned(fragments.restore_ignoring_case(&color.color));
            }
            restore_elements(&mut color.elements, fragments, next);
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
            for item in items.iter_mut() {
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
    if derived && let LinkLocation::Page(PageRef { site, page, .. }) = location {
        let text = match site {
            Some(site) => format!("{site}:{page}"),
            None => page.clone(),
        };
        *label = match label {
            LinkLabel::Title(_) => LinkLabel::Title(Cow::Owned(text)),
            _ => LinkLabel::Text(Cow::Owned(text)),
        };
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
    use ftml::tree::{ColorElement, Element};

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

    #[test]
    fn splits_compat_markers_out_of_email_elements_across_registries_and_tree() {
        use super::{CompatHtmlFragments, split_compat_markers_from_emails};
        use ftml::data::PageRef;
        use ftml::tree::{
            AttributeMap, CollapsibleElement, Container, ContainerType,
            DefinitionListItem, IncludeElement, ListItem, ListType, PartialElement, Tab,
            TabViewItem, Table, TableCell, TableRow, TableType, VariableMap,
            WikidotBlockFrameElement,
        };
        use std::borrow::Cow;
        use std::num::NonZeroU32;

        let empty_text = CompatTextFragments::new("");
        let empty_html = CompatHtmlFragments::new("");
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let empty_tokens = ftml::tokenize("");
        let (mut empty_tree, _) =
            ftml::parse(&empty_tokens, &page_info, &settings).into();
        empty_tree.elements = vec![Element::Email(Cow::Borrowed("a@b.c"))];
        split_compat_markers_from_emails(&mut empty_tree, &empty_text, &empty_html);
        assert_eq!(
            empty_tree.elements,
            vec![Element::Email(Cow::Borrowed("a@b.c"))]
        );

        let mut compat_text = CompatTextFragments::new("");
        let text_marker = compat_text.push("txt");
        let mut compat_html = CompatHtmlFragments::new("");
        let color_marker =
            compat_html.push_html("<span style=\"color: red\">".to_owned());
        let html_marker = compat_html.push_html("<b>".to_owned());
        let inline_marker = compat_html.push_html("<i>".to_owned());

        let email = |value: String| Element::Email(Cow::Owned(value));
        let wrapped = || email(format!("{color_marker}a@b.c{html_marker}"));
        let cell_with = |elements: Vec<Element<'static>>| TableCell {
            header: false,
            column_span: NonZeroU32::new(1).unwrap(),
            align: None,
            attributes: AttributeMap::new(),
            elements,
        };
        let row_with = |elements: Vec<Element<'static>>| TableRow {
            attributes: AttributeMap::new(),
            cells: vec![cell_with(elements)],
        };
        let tab_with = |elements: Vec<Element<'static>>| Tab {
            label: Cow::Borrowed("t"),
            elements,
            wikidot_label_spans: Vec::new(),
            wikidot_row_cut: None,
        };
        let mut nested = Element::Email(Cow::Owned(format!("{text_marker}a@b.c")));
        for _ in 0..514 {
            nested = Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![nested],
                AttributeMap::new(),
            )));
        }

        let run = |elements: Vec<Element<'static>>,
                   footnotes: Vec<Vec<Element<'static>>>| {
            let (tree, _) = ftml::parse(&empty_tokens, &page_info, &settings).into();
            let mut tree = tree.to_owned();
            tree.elements = elements;
            tree.footnotes = footnotes;
            split_compat_markers_from_emails(&mut tree, &compat_text, &compat_html);
            (tree.elements, tree.footnotes)
        };
        let untouched_container = || {
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![Element::Text(Cow::Borrowed("untouched"))],
                AttributeMap::new(),
            )))
        };
        let plain_item = || ListItem::Elements {
            attributes: AttributeMap::new(),
            elements: Box::new(vec![Element::Text(Cow::Borrowed("plain"))]),
        };
        let expected_wrapped = vec![
            Element::Text(Cow::Owned(color_marker.clone())),
            Element::Email(Cow::Owned("a@b.c".to_owned())),
            Element::Text(Cow::Owned(html_marker.clone())),
        ];

        let (direct, footnotes) = run(
            vec![
                email(format!(
                    "{color_marker}{inline_marker}a@b.c{text_marker}{html_marker}"
                )),
                email(format!("a{text_marker}@b.c")),
                email(format!("{text_marker}@b.c")),
                email("plain@b.c".to_owned()),
                email(format!("{html_marker}a@b.c{inline_marker}")),
                email(format!("a@b.c{text_marker}")),
                email(format!("{text_marker}a@b.c")),
                email(text_marker.clone()),
            ],
            vec![vec![email(format!("{inline_marker}a@b.c{color_marker}"))]],
        );
        assert_eq!(
            &direct[0..3],
            &[
                Element::Text(Cow::Owned(format!("{color_marker}{inline_marker}"))),
                Element::Email(Cow::Owned("a@b.c".to_owned())),
                Element::Text(Cow::Owned(format!("{text_marker}{html_marker}"))),
            ]
        );
        assert_eq!(
            direct[3],
            Element::Text(Cow::Owned(format!("a{text_marker}@b.c")))
        );
        assert_eq!(
            direct[4],
            Element::Text(Cow::Owned(format!("{text_marker}@b.c")))
        );
        assert_eq!(
            direct[5],
            Element::Email(Cow::Owned("plain@b.c".to_owned()))
        );
        assert_eq!(
            &direct[6..9],
            &[
                Element::Text(Cow::Owned(html_marker.clone())),
                Element::Email(Cow::Owned("a@b.c".to_owned())),
                Element::Text(Cow::Owned(inline_marker.clone())),
            ]
        );
        assert_eq!(
            &direct[9..11],
            &[
                Element::Email(Cow::Owned("a@b.c".to_owned())),
                Element::Text(Cow::Owned(text_marker.clone())),
            ]
        );
        assert_eq!(
            &direct[11..13],
            &[
                Element::Text(Cow::Owned(text_marker.clone())),
                Element::Email(Cow::Owned("a@b.c".to_owned())),
            ]
        );
        assert_eq!(direct[13], Element::Text(Cow::Owned(text_marker.clone())));
        assert_eq!(
            footnotes[0],
            vec![
                Element::Text(Cow::Owned(inline_marker.clone())),
                Element::Email(Cow::Owned("a@b.c".to_owned())),
                Element::Text(Cow::Owned(color_marker.clone())),
            ]
        );

        let (untouched_only, _) = run(vec![untouched_container()], Vec::new());
        assert_eq!(untouched_only, vec![untouched_container()]);
        let (text_only, _) = run(vec![Element::Text(Cow::Borrowed("x"))], Vec::new());
        assert_eq!(text_only, vec![Element::Text(Cow::Borrowed("x"))]);
        let (partial_other_only, _) = run(
            vec![Element::Partial(PartialElement::InlineColorClose)],
            Vec::new(),
        );
        assert_eq!(
            partial_other_only,
            vec![Element::Partial(PartialElement::InlineColorClose)]
        );
        let (depth_limited, _) = run(vec![nested], Vec::new());
        assert_eq!(depth_limited.len(), 1);
        let (mixed_untouched, _) = run(
            vec![
                untouched_container(),
                Element::Text(Cow::Borrowed("x")),
                Element::Partial(PartialElement::InlineColorClose),
                wrapped(),
            ],
            Vec::new(),
        );
        assert_eq!(&mixed_untouched[3..6], expected_wrapped.as_slice());

        let make_container = |elements| {
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                elements,
                AttributeMap::new(),
            )))
        };
        let (container_out, _) = run(vec![make_container(vec![wrapped()])], Vec::new());
        assert_eq!(
            container_out,
            vec![make_container(expected_wrapped.clone())]
        );

        let make_table = |elements| {
            Element::Table(Box::new(Table {
                table_type: TableType::Simple,
                attributes: AttributeMap::new(),
                rows: vec![row_with(elements)],
            }))
        };
        let (table_out, _) = run(vec![make_table(vec![wrapped()])], Vec::new());
        assert_eq!(table_out, vec![make_table(expected_wrapped.clone())]);

        let (tabview_out, _) = run(
            vec![Element::TabView(vec![TabViewItem::Tab(tab_with(vec![
                wrapped(),
            ]))])],
            Vec::new(),
        );
        assert_eq!(
            tabview_out,
            vec![Element::TabView(vec![TabViewItem::Tab(tab_with(
                expected_wrapped.clone()
            ))])]
        );

        let make_anchor = |elements| Element::Anchor {
            target: None,
            attributes: AttributeMap::new(),
            elements: Box::new(elements),
        };
        let (anchor_out, _) = run(vec![make_anchor(vec![wrapped()])], Vec::new());
        assert_eq!(anchor_out, vec![make_anchor(expected_wrapped.clone())]);

        let make_color = |elements| {
            Element::Color(Box::new(ColorElement {
                color: Cow::Borrowed("red"),
                background: false,
                elements,
                attributes: AttributeMap::new(),
            }))
        };
        let (color_out, _) = run(vec![make_color(vec![wrapped()])], Vec::new());
        assert_eq!(color_out, vec![make_color(expected_wrapped.clone())]);

        let make_frame = |children| {
            Element::WikidotBlockFrame(Box::new(WikidotBlockFrameElement {
                attributes: AttributeMap::new(),
                children,
                collapsible_link: None,
                omit_close: false,
                outer_close_eof: false,
            }))
        };
        let (frame_out, _) = run(vec![make_frame(vec![wrapped()])], Vec::new());
        assert_eq!(frame_out, vec![make_frame(expected_wrapped.clone())]);

        let make_collapsible = |elements| {
            Element::Collapsible(Box::new(CollapsibleElement {
                elements,
                unfolded_tail_start: None,
                wikidot_label_spans: Vec::new(),
                wikidot_bottom_label_spans: None,
                wikidot_block_open_elements: Vec::new(),
                attributes: AttributeMap::new(),
                start_open: false,
                show_text: None,
                hide_text: None,
                show_top: true,
                show_bottom: false,
            }))
        };
        let (collapsible_out, _) =
            run(vec![make_collapsible(vec![wrapped()])], Vec::new());
        assert_eq!(
            collapsible_out,
            vec![make_collapsible(expected_wrapped.clone())]
        );

        let make_include = |elements| {
            Element::Include(Box::new(IncludeElement {
                paragraph_safe: true,
                variables: VariableMap::new(),
                location: PageRef::page_only("inc"),
                elements,
            }))
        };
        let (include_out, _) = run(vec![make_include(vec![wrapped()])], Vec::new());
        assert_eq!(include_out, vec![make_include(expected_wrapped.clone())]);

        let make_list = |items| Element::List {
            ltype: ListType::Bullet,
            attributes: AttributeMap::new(),
            items: Box::new(items),
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        };
        let (list_elems_out, _) = run(
            vec![make_list(vec![ListItem::Elements {
                attributes: AttributeMap::new(),
                elements: Box::new(vec![wrapped()]),
            }])],
            Vec::new(),
        );
        assert_eq!(
            list_elems_out,
            vec![make_list(vec![ListItem::Elements {
                attributes: AttributeMap::new(),
                elements: Box::new(expected_wrapped.clone()),
            }])]
        );

        let (list_sub_out, _) = run(
            vec![make_list(vec![
                plain_item(),
                ListItem::SubList {
                    element: Box::new(make_anchor(vec![wrapped()])),
                },
            ])],
            Vec::new(),
        );
        assert_eq!(
            list_sub_out,
            vec![make_list(vec![
                plain_item(),
                ListItem::SubList {
                    element: Box::new(make_anchor(expected_wrapped.clone())),
                },
            ])]
        );

        let (deflist_key_out, _) = run(
            vec![Element::DefinitionList(vec![DefinitionListItem {
                key_string: Cow::Borrowed("k"),
                key_elements: vec![wrapped()],
                value_elements: vec![Element::Text(Cow::Borrowed("v"))],
            }])],
            Vec::new(),
        );
        assert_eq!(
            deflist_key_out,
            vec![Element::DefinitionList(vec![DefinitionListItem {
                key_string: Cow::Borrowed("k"),
                key_elements: expected_wrapped.clone(),
                value_elements: vec![Element::Text(Cow::Borrowed("v"))],
            }])]
        );

        let (deflist_val_out, _) = run(
            vec![Element::DefinitionList(vec![DefinitionListItem {
                key_string: Cow::Borrowed("k"),
                key_elements: vec![Element::Text(Cow::Borrowed("k"))],
                value_elements: vec![wrapped()],
            }])],
            Vec::new(),
        );
        assert_eq!(
            deflist_val_out,
            vec![Element::DefinitionList(vec![DefinitionListItem {
                key_string: Cow::Borrowed("k"),
                key_elements: vec![Element::Text(Cow::Borrowed("k"))],
                value_elements: expected_wrapped.clone(),
            }])]
        );

        let (partial_item_out, _) = run(
            vec![Element::Partial(PartialElement::ListItem(
                ListItem::Elements {
                    attributes: AttributeMap::new(),
                    elements: Box::new(vec![wrapped()]),
                },
            ))],
            Vec::new(),
        );
        assert_eq!(
            partial_item_out,
            vec![Element::Partial(PartialElement::ListItem(
                ListItem::Elements {
                    attributes: AttributeMap::new(),
                    elements: Box::new(expected_wrapped.clone()),
                },
            ))]
        );

        let (partial_row_out, _) = run(
            vec![Element::Partial(PartialElement::TableRow(Box::new(
                row_with(vec![wrapped()]),
            )))],
            Vec::new(),
        );
        assert_eq!(
            partial_row_out,
            vec![Element::Partial(PartialElement::TableRow(Box::new(
                row_with(expected_wrapped.clone())
            )))]
        );

        let (partial_cell_out, _) = run(
            vec![Element::Partial(PartialElement::TableCell(Box::new(
                cell_with(vec![wrapped()]),
            )))],
            Vec::new(),
        );
        assert_eq!(
            partial_cell_out,
            vec![Element::Partial(PartialElement::TableCell(Box::new(
                cell_with(expected_wrapped.clone())
            )))]
        );

        let (partial_tab_out, _) = run(
            vec![Element::Partial(PartialElement::Tab(Box::new(tab_with(
                vec![wrapped()],
            ))))],
            Vec::new(),
        );
        assert_eq!(
            partial_tab_out,
            vec![Element::Partial(PartialElement::Tab(Box::new(tab_with(
                expected_wrapped
            ))))]
        );
    }

    #[test]
    fn table_of_contents_labels_restore_protected_markup_as_text() {
        use super::{
            CompatHtmlFragments, restore_html_fragments_as_text_in_table_of_contents,
        };
        use ftml::tree::{LinkLabel, LinkLocation, LinkType};
        use std::borrow::Cow;

        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tokens = ftml::tokenize("");
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let mut tree = tree.to_owned();

        let mut compat_html = CompatHtmlFragments::new("");
        let html_marker =
            compat_html.push_html("<span style=\"color: red\">Red</span>".to_owned());
        let inline_marker = compat_html.push_html("<i>ital</i>".to_owned());

        tree.table_of_contents = vec![Element::Link {
            ltype: LinkType::TableOfContents,
            link: Box::new(LinkLocation::Url(Cow::Borrowed("#toc0"))),
            label: Box::new(LinkLabel::Text(Cow::Owned(format!(
                "{html_marker} section and {inline_marker} part"
            )))),
            target: None,
        }];

        restore_html_fragments_as_text_in_table_of_contents(&mut tree, &compat_html);

        assert_eq!(
            tree.table_of_contents,
            vec![Element::Link {
                ltype: LinkType::TableOfContents,
                link: Box::new(LinkLocation::Url(Cow::Borrowed("#toc0"))),
                label: Box::new(LinkLabel::Text(Cow::Borrowed(
                    "Red section and ital part"
                ))),
                target: None,
            }]
        );
    }

    #[test]
    fn table_of_contents_labels_restore_protected_markup_inside_nested_lists() {
        use super::{
            CompatHtmlFragments, restore_html_fragments_as_text_in_table_of_contents,
        };
        use ftml::tree::{
            AttributeMap, LinkLabel, LinkLocation, LinkType, ListItem, ListType,
        };
        use std::borrow::Cow;

        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tokens = ftml::tokenize("");
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let mut tree = tree.to_owned();

        let mut compat_html = CompatHtmlFragments::new("");
        let html_marker =
            compat_html.push_html("<span style=\"color: red\">Red</span>".to_owned());

        let toc_link = |label: String| Element::Link {
            ltype: LinkType::TableOfContents,
            link: Box::new(LinkLocation::Url(Cow::Borrowed("#toc0"))),
            label: Box::new(LinkLabel::Text(Cow::Owned(label))),
            target: None,
        };
        let make_list = |items| Element::List {
            ltype: ListType::Bullet,
            attributes: AttributeMap::new(),
            items: Box::new(items),
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        };
        let entry = |label: String| ListItem::Elements {
            attributes: AttributeMap::new(),
            elements: Box::new(vec![toc_link(label)]),
        };

        tree.table_of_contents = vec![make_list(vec![
            entry(format!("{html_marker} section")),
            ListItem::SubList {
                element: Box::new(make_list(vec![entry(format!(
                    "{html_marker} subsection"
                ))])),
            },
        ])];

        restore_html_fragments_as_text_in_table_of_contents(&mut tree, &compat_html);

        assert_eq!(
            tree.table_of_contents,
            vec![make_list(vec![
                entry("Red section".to_owned()),
                ListItem::SubList {
                    element: Box::new(make_list(vec![entry(
                        "Red subsection".to_owned()
                    )])),
                },
            ])]
        );
    }

    #[test]
    fn toc_and_list_link_restore_handle_plain_and_url_labels_and_list_items() {
        use super::{
            CompatHtmlFragments, CompatTextFragments,
            restore_compat_text_in_link_targets,
            restore_html_fragments_as_text_in_table_of_contents,
        };
        use ftml::tree::{
            AttributeMap, LinkLabel, LinkLocation, LinkType, ListItem, ListType,
        };
        use std::borrow::Cow;

        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tokens = ftml::tokenize("");
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let mut tree = tree.to_owned();

        let mut compat_html = CompatHtmlFragments::new("");
        let _ = compat_html.push_html("<i>ital</i>".to_owned());
        tree.table_of_contents = vec![
            Element::Link {
                ltype: LinkType::TableOfContents,
                link: Box::new(LinkLocation::Url(Cow::Borrowed("#toc0"))),
                label: Box::new(LinkLabel::Text(Cow::Borrowed("plain"))),
                target: None,
            },
            Element::Link {
                ltype: LinkType::TableOfContents,
                link: Box::new(LinkLocation::Url(Cow::Borrowed("#toc1"))),
                label: Box::new(LinkLabel::Url),
                target: None,
            },
        ];
        restore_html_fragments_as_text_in_table_of_contents(&mut tree, &compat_html);
        assert!(matches!(
            &tree.table_of_contents[0],
            Element::Link { label, .. }
                if matches!(label.as_ref(), LinkLabel::Text(t) if t.as_ref() == "plain")
        ));
        assert!(matches!(
            &tree.table_of_contents[1],
            Element::Link { label, .. }
                if matches!(label.as_ref(), LinkLabel::Url)
        ));

        let mut compat_text = CompatTextFragments::new("");
        let marker = compat_text.push("restored");
        tree.elements = vec![Element::List {
            ltype: ListType::Bullet,
            attributes: AttributeMap::new(),
            items: Box::new(vec![ListItem::Elements {
                attributes: AttributeMap::new(),
                elements: Box::new(vec![Element::Link {
                    ltype: LinkType::Direct,
                    link: Box::new(LinkLocation::Url(Cow::Owned(format!(
                        "https://example.com/{marker}"
                    )))),
                    label: Box::new(LinkLabel::Text(Cow::Owned(marker.clone()))),
                    target: None,
                }]),
            }]),
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        }];
        restore_compat_text_in_link_targets(&mut tree, &compat_text);
        assert!(matches!(
            &tree.elements[0],
            Element::List { items, .. }
                if matches!(
                    &items[0],
                    ListItem::Elements { elements, .. }
                        if matches!(
                            &elements[0],
                            Element::Link { link, label, .. }
                                if matches!(link.as_ref(), LinkLocation::Url(u) if u.as_ref() == "https://example.com/restored")
                                    && matches!(label.as_ref(), LinkLabel::Text(t) if t.as_ref() == "restored")
                        )
                )
        ));
    }

    #[test]
    fn restores_link_targets_inside_every_element() {
        use super::super::wikidot_gallery::tests::element_wrappers;
        use super::{MAX_DEPTH, restore_elements};
        use ftml::tree::{
            AttributeMap, LinkLabel, LinkLocation, LinkType, ListItem, PartialElement,
            Tab, TableCell, TableRow,
        };
        use std::borrow::Cow;

        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("Target");
        let link = |name: &str| Element::Link {
            ltype: LinkType::Direct,
            link: Box::new(LinkLocation::Url(Cow::Owned(format!("/{name}")))),
            label: Box::new(LinkLabel::Slug(Cow::Owned(name.to_owned()))),
            target: None,
        };
        type Wrap = fn(Element<'static>) -> Element<'static>;
        fn cell(element: Element<'static>) -> TableCell<'static> {
            TableCell {
                header: false,
                column_span: std::num::NonZeroU32::MIN,
                align: None,
                attributes: AttributeMap::new(),
                elements: vec![element],
            }
        }
        let partials: [(&str, Wrap); 4] = [
            ("partial list item", |element| {
                Element::Partial(PartialElement::ListItem(ListItem::SubList {
                    element: Box::new(element),
                }))
            }),
            ("partial table row", |element| {
                Element::Partial(PartialElement::TableRow(Box::new(TableRow {
                    attributes: AttributeMap::new(),
                    cells: vec![cell(element)],
                })))
            }),
            ("partial table cell", |element| {
                Element::Partial(PartialElement::TableCell(Box::new(cell(element))))
            }),
            ("partial tab", |element| {
                Element::Partial(PartialElement::Tab(Box::new(Tab {
                    label: Cow::Borrowed("One"),
                    elements: vec![element],
                    wikidot_label_spans: Vec::new(),
                    wikidot_row_cut: None,
                })))
            }),
        ];
        for (place, wrap) in element_wrappers()
            .into_iter()
            .filter(|(place, _)| *place != "collapsible opening")
            .chain(partials)
        {
            let mut elements = [wrap(link(&marker))];
            restore_elements(&mut elements, &fragments, 0);
            assert_eq!(elements, [wrap(link("Target"))], "{place}");
        }

        let untouched = [Element::Partial(PartialElement::InlineColorClose)];
        let mut elements = untouched.clone();
        restore_elements(&mut elements, &fragments, 0);
        assert_eq!(elements, untouched);

        let mut elements = [link(&marker)];
        restore_elements(&mut elements, &fragments, MAX_DEPTH + 1);
        assert_eq!(elements, [link(&marker)], "nested too deeply");
        restore_elements(&mut elements, &fragments, MAX_DEPTH);
        assert_eq!(elements, [link("Target")]);
    }

    #[test]
    fn page_links_and_labels_made_from_them_are_restored_together() {
        use super::restore_elements;
        use ftml::data::PageRef;
        use ftml::tree::{LinkLabel, LinkLocation, LinkType};
        use std::borrow::Cow;

        let mut fragments = CompatTextFragments::new("");
        let page = fragments.push("My Page");
        let site = fragments.push("other-site");
        let extra = fragments.push("/edit");
        let text = |text: String| LinkLabel::Text(Cow::Owned(text));
        let title = |text: String| LinkLabel::Title(Cow::Owned(text));
        for (on_site, label, expected) in [
            (false, text(page.clone()), text("my-page".to_owned())),
            (false, title(page.clone()), title("my-page".to_owned())),
            (
                false,
                text(format!("see {page}")),
                text("see My Page".to_owned()),
            ),
            (
                true,
                text(format!("{site}:{page}")),
                text("other-site:my-page".to_owned()),
            ),
            (
                true,
                title(page.clone()),
                title("other-site:my-page".to_owned()),
            ),
            (true, LinkLabel::Page, LinkLabel::Page),
        ] {
            let link =
                |site: Option<String>, page: &str, extra: &str, label| Element::Link {
                    ltype: LinkType::Page,
                    link: Box::new(LinkLocation::Page(PageRef {
                        site,
                        page: page.to_owned(),
                        extra: Some(extra.to_owned()),
                    })),
                    label: Box::new(label),
                    target: None,
                };
            let mut elements =
                [link(on_site.then(|| site.clone()), &page, &extra, label)];
            restore_elements(&mut elements, &fragments, 0);
            assert_eq!(
                elements,
                [link(
                    on_site.then(|| "other-site".to_owned()),
                    "my-page",
                    "/edit",
                    expected,
                )],
            );
        }
    }

    #[test]
    fn the_link_of_an_image_is_restored() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("target");
        let source = format!(
            "[[image https://example.com/a.png link=\"https://example.com/{marker}\"]] [[image https://example.com/b.png]]"
        );
        let (mut tree, _) =
            ftml::parse_owned(ftml::tokenize(&source), &page_info, &settings).into();
        restore_compat_text_in_link_targets(&mut tree, &fragments);
        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        assert!(
            html.contains(r#"href="https://example.com/target""#),
            "{html}"
        );
        assert!(html.contains("https://example.com/b.png"), "{html}");
    }

    #[test]
    fn contents_entries_other_than_links_are_left_alone() {
        use super::{CompatHtmlFragments, scrub_table_of_contents_labels};
        use std::borrow::Cow;

        let mut fragments = CompatHtmlFragments::new("");
        let marker = fragments.push_html("<i>a</i>".to_owned());
        let text = [Element::Text(Cow::Owned(marker))];
        let mut elements = text.clone();
        scrub_table_of_contents_labels(&mut elements, &fragments);
        assert_eq!(elements, text);
    }

    #[test]
    fn a_page_target_gets_every_part_restored() {
        use super::restore_location;
        use ftml::data::PageRef;
        use ftml::tree::LinkLocation;

        let mut fragments = CompatTextFragments::new("");
        let site = fragments.push("other-site");
        let page = fragments.push("Some Page");
        let extra = fragments.push("#Part");
        let mut location = LinkLocation::Page(PageRef {
            site: Some(site),
            page,
            extra: Some(extra),
        });
        for _ in 0..2 {
            restore_location(&mut location, &fragments);
            assert_eq!(
                location,
                LinkLocation::Page(PageRef {
                    site: Some("other-site".to_owned()),
                    page: "some-page".to_owned(),
                    extra: Some("#Part".to_owned()),
                })
            );
        }
    }

    #[test]
    fn a_link_in_a_footnote_gets_its_target_restored() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("target");
        let source =
            format!("x[[footnote]][https://example.com/{marker} y][[/footnote]]");
        let (mut tree, _) =
            ftml::parse_owned(ftml::tokenize(&source), &page_info, &settings).into();
        restore_compat_text_in_link_targets(&mut tree, &fragments);
        let html = HtmlRender.render(&tree, &page_info, &settings).body;
        assert!(
            html.contains(r#"href="https://example.com/target""#),
            "{html}"
        );
    }
}
