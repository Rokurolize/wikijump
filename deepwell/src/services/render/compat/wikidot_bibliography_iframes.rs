use super::{
    WIKIDOT_EMBED_VIDEO_NO_MATCH, embed_iframe_html, render_allowlisted_media_iframe,
    visit_iframe_elements_mut,
};
use crate::services::render::html_text::{
    TagKind, opaque_element_end, protected_construct_end, tag_kind,
};
use ftml::tree::{
    AttributeMap, Bibliography, Element, Embed, ListItem, PartialElement, SyntaxTree,
};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};

type Rewrites<'a> = HashMap<Cow<'a, str>, Option<String>>;
type RewritePlan<'a> = HashMap<&'a str, VecDeque<Option<Option<&'a str>>>>;

pub(in crate::services::render) struct BibliographyIframeRewrites<'a> {
    rewrites: Rewrites<'a>,
    guards: IframeGuards,
}

impl<'a> BibliographyIframeRewrites<'a> {
    pub(in crate::services::render) fn collect(
        tree: &'a SyntaxTree<'_>,
        source: &str,
    ) -> Option<Self> {
        let mut rewrites = HashMap::new();
        for bibliography in tree.bibliographies.slice() {
            for (_, elements) in bibliography_entries(bibliography) {
                collect_bibliography_embed_iframes(elements, &mut rewrites);
            }
        }
        if rewrites.is_empty() {
            return None;
        }

        let guards = IframeGuards::new(source, tree, &rewrites);
        Some(Self { rewrites, guards })
    }

    pub(in crate::services::render) fn guarded_tree<'t>(
        &self,
        tree: &SyntaxTree<'t>,
    ) -> SyntaxTree<'t> {
        let mut tree = tree.clone();
        self.guards.tag_elements(&mut tree.elements);
        self.guards.tag_elements(&mut tree.table_of_contents);
        for footnote in &mut tree.footnotes {
            self.guards.tag_elements(footnote);
        }
        tree
    }

    pub(in crate::services::render) fn apply(
        &self,
        tree: &SyntaxTree<'_>,
        body: &mut String,
        render_entry: impl Fn(&SyntaxTree<'_>) -> String,
    ) {
        let mut plan = HashMap::new();
        let mut saw_block = false;
        let mut visit_block = |element: &Element<'_>| {
            if let Element::BibliographyBlock { index, .. } = element {
                saw_block = true;
                if let Some(bibliography) =
                    tree.bibliographies.get_bibliography_opt(*index)
                {
                    self.plan_bibliography(bibliography, &render_entry, &mut plan);
                }
            }
        };
        visit_elements(&tree.elements, &mut |element| match element {
            Element::TableOfContents { .. } => {
                visit_elements(&tree.table_of_contents, &mut visit_block);
            }
            Element::FootnoteBlock { .. } => {
                visit_footnotes(tree, &mut visit_block);
            }
            _ => visit_block(element),
        });
        if tree.needs_footnote_block {
            visit_footnotes(tree, &mut visit_block);
        }
        if !saw_block {
            for bibliography in tree.bibliographies.slice() {
                self.plan_bibliography(bibliography, &render_entry, &mut plan);
            }
        }
        apply_bibliography_embed_iframe_rewrites(body, &mut plan);
        self.guards.strip(body);
    }

    fn plan_bibliography<'r>(
        &'r self,
        bibliography: &Bibliography<'_>,
        render_entry: &impl Fn(&SyntaxTree<'_>) -> String,
        plan: &mut RewritePlan<'r>,
    ) {
        for (label, elements) in bibliography_entries(bibliography) {
            let mut has_ordinary_iframe = false;
            visit_elements(elements, &mut |element| {
                has_ordinary_iframe |= is_ordinary_iframe(element);
            });

            if has_ordinary_iframe {
                let mut elements = elements.to_vec();
                self.guards.tag_elements(&mut elements);
                let mut bibliography = Bibliography::new();
                bibliography.add(label.clone(), elements);
                let mut probe = SyntaxTree {
                    elements: vec![Element::BibliographyBlock {
                        index: 0,
                        title: None,
                        hide: false,
                    }],
                    ..SyntaxTree::default()
                };
                probe.bibliographies.push(bibliography);
                let rendered = render_entry(&probe);
                for_each_empty_iframe(&rendered, |start, end| {
                    let html = &rendered[start..end];
                    if let Some((key, replacement)) = self.rewrites.get_key_value(html) {
                        plan.entry(key.as_ref())
                            .or_default()
                            .push_back(Some(replacement.as_deref()));
                    } else if self.guards.contains(html) {
                        let mut original = html.to_owned();
                        self.guards.strip(&mut original);
                        if let Some((key, _)) =
                            self.rewrites.get_key_value(original.as_str())
                        {
                            plan.entry(key.as_ref()).or_default().push_back(None);
                        }
                    }
                });
            } else {
                visit_elements(elements, &mut |element| {
                    if let Element::Embed(embed) = element
                        && let Some(html) = embed_iframe_html(embed.as_ref())
                        && let Some((key, replacement)) =
                            self.rewrites.get_key_value(html.as_ref())
                    {
                        plan.entry(key.as_ref())
                            .or_default()
                            .push_back(Some(replacement.as_deref()));
                    }
                });
            }
        }
    }
}

fn visit_footnotes<'a, 't>(
    tree: &'a SyntaxTree<'t>,
    visitor: &mut impl FnMut(&'a Element<'t>),
) {
    for footnote in &tree.footnotes {
        visit_elements(footnote, visitor);
    }
}

fn bibliography_entries<'a, 't>(
    bibliography: &'a Bibliography<'t>,
) -> impl Iterator<Item = &'a (Cow<'t, str>, Vec<Element<'t>>)> {
    bibliography
        .slice()
        .iter()
        .filter(|(label, _)| !Bibliography::is_nested(label))
}

fn is_ordinary_iframe(element: &Element<'_>) -> bool {
    match element {
        Element::Iframe { .. } | Element::Html { .. } => true,
        Element::Embed(embed) => {
            matches!(embed.as_ref(), Embed::Youtube { .. } | Embed::Vimeo { .. })
        }
        _ => false,
    }
}

struct IframeGuards {
    prefix: String,
    class: String,
    empty_style: String,
    append_style: String,
}

impl IframeGuards {
    fn new(source: &str, tree: &SyntaxTree<'_>, rewrites: &Rewrites<'_>) -> Self {
        let tree = format!("{tree:?}");
        let mut number = 0;
        let prefix = loop {
            let candidate = format!("WikijumpBibliographyIframeGuard{number}X");
            if !source.contains(&candidate)
                && !tree.contains(&candidate)
                && !rewrites.iter().any(|(html, replacement)| {
                    html.contains(&candidate)
                        || replacement
                            .as_deref()
                            .is_some_and(|html| html.contains(&candidate))
                })
            {
                break candidate;
            }
            number += 1;
        };
        Self {
            class: format!("{prefix}Class"),
            empty_style: format!("{prefix}EmptyStyle"),
            append_style: format!("{prefix}AppendStyle"),
            prefix,
        }
    }

    fn tag_elements(&self, elements: &mut [Element<'_>]) {
        visit_iframe_elements_mut(elements, &mut |element| {
            match element {
                Element::Iframe { attributes, .. } => {
                    append_guard(attributes, "class", &self.class, &self.class);
                }
                Element::Html { attributes, .. } => {
                    append_guard(
                        attributes,
                        "style",
                        &self.empty_style,
                        &self.append_style,
                    );
                }
                Element::Embed(embed) => match embed.as_mut() {
                    Embed::Youtube { video_id } | Embed::Vimeo { video_id } => {
                        video_id.to_mut().push_str(&self.class);
                    }
                    Embed::Candidate(_)
                    | Embed::Iframe { .. }
                    | Embed::GithubGist { .. }
                    | Embed::GitlabSnippet { .. } => {}
                },
                _ => {}
            }
            false
        });
    }

    fn contains(&self, html: &str) -> bool {
        html.contains(&self.prefix)
    }

    fn strip(&self, html: &mut String) {
        if self.contains(html) {
            *html = html
                .replace(&format!(r#" style="{}""#, self.empty_style), "")
                .replace(&self.append_style, "")
                .replace(&self.class, "");
        }
    }
}

fn append_guard(
    attributes: &mut AttributeMap<'_>,
    name: &str,
    empty: &str,
    suffix: &str,
) {
    let value = attributes.get().get(name).map_or("", AsRef::as_ref);
    let guarded = if value.is_empty() {
        empty.to_owned()
    } else {
        format!("{value}{suffix}")
    };
    attributes.insert(name, Cow::Owned(guarded));
}

fn apply_bibliography_embed_iframe_rewrites(
    body: &mut String,
    plan: &mut RewritePlan<'_>,
) {
    let mut output = String::new();
    let mut copied = 0;
    for_each_empty_iframe(body, |mut start, mut end| {
        let Some(Some(replacement)) = plan
            .get_mut(&body[start..end])
            .and_then(VecDeque::pop_front)
        else {
            return;
        };
        if replacement.is_none()
            && body[copied..start].ends_with("<p>")
            && body[end..].starts_with("</p>")
        {
            start -= "<p>".len();
            end += "</p>".len();
        }
        output.push_str(&body[copied..start]);
        output.push_str(replacement.unwrap_or(WIKIDOT_EMBED_VIDEO_NO_MATCH));
        copied = end;
    });

    if copied != 0 {
        output.push_str(&body[copied..]);
        *body = output;
    }
}

fn for_each_empty_iframe(body: &str, mut visit: impl FnMut(usize, usize)) {
    let mut cursor = 0;
    while let Some(relative) = body[cursor..].find('<') {
        let start = cursor + relative;
        let Some(kind) = tag_kind(&body[start..]) else {
            cursor = start + 1;
            continue;
        };
        let Some(end) = protected_construct_end(body, start, kind) else {
            break;
        };
        cursor = end;

        if let TagKind::Element { closing: false } = kind {
            let tag = &body[start..end];
            let name = tag[1..]
                .split(|ch: char| ch.is_ascii_whitespace() || matches!(ch, '>' | '/'))
                .next()
                .unwrap_or_default();
            if name == "iframe" && body[end..].starts_with("</iframe>") {
                cursor += "</iframe>".len();
                visit(start, cursor);
            } else if let Some(&opaque) = [
                "iframe",
                "script",
                "style",
                "textarea",
                "title",
                "xmp",
                "noembed",
                "noframes",
                "plaintext",
            ]
            .iter()
            .find(|opaque| name.eq_ignore_ascii_case(opaque))
            {
                cursor = opaque_element_end(body, end, opaque).unwrap_or(body.len());
            }
        }
    }
}

pub(super) fn collect_bibliography_embed_iframes<'a>(
    elements: &'a [Element<'_>],
    rewrites: &mut Rewrites<'a>,
) {
    visit_elements(elements, &mut |element| {
        if let Element::Embed(embed) = element
            && let Some(html) = embed_iframe_html(embed.as_ref())
            && !html.is_empty()
        {
            let replacement = render_allowlisted_media_iframe(html.as_ref());
            if replacement.as_deref() != Some(html.as_ref()) {
                rewrites.insert(html, replacement);
            }
        }
    });
}

fn visit_elements<'a, 't>(
    elements: &'a [Element<'t>],
    visitor: &mut impl FnMut(&'a Element<'t>),
) {
    for element in elements {
        visitor(element);
        let mut visit = |children: &'a [Element<'t>]| visit_elements(children, visitor);
        match element {
            Element::Container(container) => visit(container.elements()),
            Element::Anchor { elements, .. } => visit(elements),
            Element::Color(color) => visit(&color.elements),
            Element::Include(include) => visit(&include.elements),
            Element::Collapsible(collapsible) => {
                visit(&collapsible.wikidot_block_open_elements);
                visit(&collapsible.elements);
            }
            Element::WikidotBlockFrame(frame) => visit(&frame.children),
            Element::TabView(tabs) => tabs.iter().for_each(|tab| visit(tab.elements())),
            Element::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| &row.cells) {
                    visit(&cell.elements);
                }
            }
            Element::List { items, .. } => {
                for item in items.iter() {
                    visit(bibliography_list_item_elements(item));
                }
            }
            Element::DefinitionList(items) => {
                for item in items {
                    visit(&item.key_elements);
                    visit(&item.value_elements);
                }
            }
            Element::Code(code) => visit(&code.wikidot_block_open_elements),
            Element::Math(math) => visit(&math.wikidot_block_open_elements),
            Element::Partial(partial) => match partial {
                PartialElement::WikidotFoster(elements)
                | PartialElement::WikidotCollapsibleTail(elements)
                | PartialElement::WikidotEquationNumber(_, elements) => visit(elements),
                PartialElement::ListItem(item) => {
                    visit(bibliography_list_item_elements(item))
                }
                PartialElement::TableRow(row) => {
                    for cell in &row.cells {
                        visit(&cell.elements);
                    }
                }
                PartialElement::TableCell(cell) => visit(&cell.elements),
                PartialElement::Tab(tab) => visit(&tab.elements),
                PartialElement::RubyText(ruby) => visit(&ruby.elements),
                _ => {}
            },
            _ => {}
        }
    }
}

fn bibliography_list_item_elements<'a, 't>(item: &'a ListItem<'t>) -> &'a [Element<'t>] {
    match item {
        ListItem::Elements { elements, .. } => elements,
        ListItem::SubList { element } => std::slice::from_ref(element),
    }
}

#[cfg(test)]
#[path = "wikidot_bibliography_iframe_tests.rs"]
mod tests;
