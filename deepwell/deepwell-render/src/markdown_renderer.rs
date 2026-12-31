/*
 * services/render/markdown_renderer.rs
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

//! FTML-to-Markdown renderer supporting CommonMark, GitHub-flavored Markdown,
//! and Discord-flavored Markdown output.

#![warn(missing_docs)]

use ftml::data::PageInfo;
use ftml::settings::WikitextSettings;
use ftml::tree::{
    Container, ContainerType, Element, FileSource, ImageSource, LinkLabel, LinkLocation,
    ListItem, ListType, SyntaxTree, TabViewItem, Table,
};
use serde::{Deserialize, Serialize};

/// Target Markdown dialect emitted by [`MarkdownRenderer`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum MarkdownFlavor {
    /// Standard CommonMark output.
    CommonMark,
    /// GitHub-flavored Markdown (pipe tables, strikethrough, footnotes, `<details>`).
    #[default]
    GitHub,
    /// Discord-flavored Markdown (`__underline__`, `~~strike~~`, `||spoiler||`).
    Discord,
}

/// Configuration options for rendering FTML syntax trees to Markdown.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub struct MarkdownRenderOptions {
    /// Target Markdown flavor.
    #[serde(default)]
    pub flavor: MarkdownFlavor,
    /// Optional base URL prepended to internal wiki page links (for example `https://example.org`).
    #[serde(default)]
    pub base_url: Option<String>,
}

impl MarkdownRenderOptions {
    /// Creates options configured for the given [`MarkdownFlavor`].
    pub const fn new(flavor: MarkdownFlavor) -> Self {
        Self {
            flavor,
            base_url: None,
        }
    }

    /// Sets a base URL used when expanding relative wiki page links.
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }
}

/// Renders parsed FTML [`SyntaxTree`] documents into Markdown.
#[derive(Debug, Default, Clone)]
pub struct MarkdownRenderer {
    options: MarkdownRenderOptions,
}

impl MarkdownRenderer {
    /// Creates a renderer using the given [`MarkdownRenderOptions`].
    pub const fn new(options: MarkdownRenderOptions) -> Self {
        Self { options }
    }

    /// Renders `tree` into a Markdown string.
    pub fn render(&self, tree: &SyntaxTree<'_>) -> String {
        render_tree_to_markdown(tree, &self.options)
    }
}

/// Convenience helper that tokenizes, parses, and renders wikitext to Markdown.
pub fn render_wikitext_to_markdown(
    wikitext: &str,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    options: &MarkdownRenderOptions,
) -> String {
    let tokens = ftml::tokenize(wikitext);
    let (tree, _errors): (SyntaxTree<'_>, _) =
        ftml::parse_owned(tokens, page_info, settings).into();
    render_tree_to_markdown(&tree, options)
}

/// Renders an FTML [`SyntaxTree`] into Markdown using `options`.
pub fn render_tree_to_markdown(
    tree: &SyntaxTree<'_>,
    options: &MarkdownRenderOptions,
) -> String {
    let mut ctx = RenderCtx {
        tree,
        options,
        out: String::new(),
        list_depth: 0,
    };
    ctx.render_elements(&tree.elements);
    if tree.needs_footnote_block {
        ctx.render_footnotes();
    }
    ctx.out.trim_end().to_owned()
}

struct RenderCtx<'a> {
    tree: &'a SyntaxTree<'a>,
    options: &'a MarkdownRenderOptions,
    out: String,
    list_depth: usize,
}

impl<'a> RenderCtx<'a> {
    fn ensure_blank_line(&mut self) {
        if self.out.is_empty() {
            return;
        }
        if !self.out.ends_with('\n') {
            self.out.push_str("\n\n");
        } else if !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn render_elements_to_string(&self, elements: &[Element<'a>]) -> String {
        let mut sub = RenderCtx {
            tree: self.tree,
            options: self.options,
            out: String::new(),
            list_depth: self.list_depth,
        };
        sub.render_elements(elements);
        sub.out
    }

    fn render_elements(&mut self, elements: &[Element<'a>]) {
        for element in elements {
            self.render_element(element);
        }
    }

    fn render_element(&mut self, element: &Element<'a>) {
        match element {
            Element::Container(container) => self.render_container(container),
            Element::Text(text)
            | Element::LiteralText(text)
            | Element::Raw(text)
            | Element::AngleRaw(text) => self.out.push_str(text),
            Element::Variable(name) => {
                self.out.push_str("{$");
                self.out.push_str(name);
                self.out.push('}');
            }
            Element::Email(email) => {
                self.out.push('<');
                self.out.push_str(email);
                self.out.push('>');
            }
            Element::EmailDescribed { email, label, .. } => {
                self.out.push('[');
                self.out.push_str(label);
                self.out.push_str("](mailto:");
                self.out.push_str(email);
                self.out.push(')');
            }
            Element::Link { link, label, .. } => {
                let href = self.format_link_location(link);
                let text = match label.as_ref() {
                    LinkLabel::Text(t) | LinkLabel::TextPreservingNul(t) => t.to_string(),
                    LinkLabel::Slug(s) => s.to_string(),
                    LinkLabel::Url | LinkLabel::Page | LinkLabel::Title(_) => {
                        href.clone()
                    }
                };
                self.out.push('[');
                self.out.push_str(&text);
                self.out.push_str("](");
                self.out.push_str(&href);
                self.out.push(')');
            }
            Element::FileLink { file, label } => {
                self.out.push('[');
                self.out.push_str(label);
                self.out.push_str("](");
                self.out.push_str(file);
                self.out.push(')');
            }
            Element::Anchor { elements, .. } => {
                let inner = self.render_elements_to_string(elements);
                self.out.push_str(&inner);
            }
            Element::Image(image) => {
                let alt = image
                    .attributes
                    .get()
                    .get("alt")
                    .map(AsRef::as_ref)
                    .unwrap_or("");
                let src = match &image.source {
                    ImageSource::Direct(FileSource::Url(url)) => url.to_string(),
                    ImageSource::Direct(FileSource::File1 { file }) => file.to_string(),
                    ImageSource::Direct(FileSource::File2 { page, file }) => {
                        format!("/local--files/{page}/{file}")
                    }
                    ImageSource::Direct(FileSource::File3 { site, page, file }) => {
                        format!("https://{site}.wikidot.com/local--files/{page}/{file}")
                    }
                    ImageSource::ImplicitAttachment { file, .. } => file.to_string(),
                    ImageSource::Flickr { photo_id } => {
                        format!("https://www.flickr.com/photos/{photo_id}")
                    }
                    ImageSource::FirstAttachment { .. } => {
                        String::from("attachment:first")
                    }
                };
                self.out.push_str("![");
                self.out.push_str(alt);
                self.out.push_str("](");
                self.out.push_str(&src);
                self.out.push(')');
            }
            Element::Code(code) => {
                self.ensure_blank_line();
                self.out.push_str("```");
                if let Some(lang) = code.language.as_deref() {
                    self.out.push_str(lang);
                }
                self.out.push('\n');
                self.out.push_str(code.contents.trim_end_matches('\n'));
                self.out.push_str("\n```\n\n");
            }
            Element::List { ltype, items, .. } => {
                self.render_list(*ltype, items);
            }
            Element::DefinitionList(items) => {
                self.ensure_blank_line();
                for item in items {
                    let key = self.render_elements_to_string(&item.key_elements);
                    let val = self.render_elements_to_string(&item.value_elements);
                    self.out.push_str("**");
                    self.out.push_str(key.trim());
                    self.out.push_str("**: ");
                    self.out.push_str(val.trim());
                    self.out.push('\n');
                }
                self.out.push('\n');
            }
            Element::Table(table) => self.render_table(table),
            Element::Collapsible(collapsible) => {
                let summary = collapsible.show_text.as_deref().unwrap_or("Details");
                let body = self.render_elements_to_string(&collapsible.elements);
                match self.options.flavor {
                    MarkdownFlavor::Discord => {
                        self.out.push_str("||");
                        self.out.push_str(body.trim());
                        self.out.push_str("||");
                    }
                    MarkdownFlavor::GitHub | MarkdownFlavor::CommonMark => {
                        self.ensure_blank_line();
                        self.out.push_str("<details>\n<summary>");
                        self.out.push_str(summary);
                        self.out.push_str("</summary>\n\n");
                        self.out.push_str(body.trim());
                        self.out.push_str("\n\n</details>\n\n");
                    }
                }
            }
            Element::TabView(items) => {
                self.ensure_blank_line();
                for item in items {
                    match item {
                        TabViewItem::Tab(tab) | TabViewItem::Remote(tab) => {
                            self.out.push_str("### ");
                            self.out.push_str(&tab.label);
                            self.out.push_str("\n\n");
                            let body = self.render_elements_to_string(&tab.elements);
                            self.out.push_str(body.trim());
                            self.out.push_str("\n\n");
                        }
                        TabViewItem::Content(elements) => {
                            self.render_elements(elements);
                        }
                    }
                }
            }
            Element::Footnote(reference) => match self.options.flavor {
                MarkdownFlavor::GitHub => {
                    self.out.push_str(&format!("[^{}]", reference.index));
                }
                MarkdownFlavor::CommonMark | MarkdownFlavor::Discord => {
                    self.out.push_str(&format!("[{}]", reference.index));
                }
            },
            Element::FootnoteBlock { hide, .. } => {
                if !*hide {
                    self.render_footnotes();
                }
            }
            Element::Math(math) => {
                self.ensure_blank_line();
                match self.options.flavor {
                    MarkdownFlavor::GitHub => {
                        self.out.push_str("$$\n");
                        self.out.push_str(math.latex_source.trim());
                        self.out.push_str("\n$$\n\n");
                    }
                    MarkdownFlavor::CommonMark | MarkdownFlavor::Discord => {
                        self.out.push_str("```tex\n");
                        self.out.push_str(math.latex_source.trim());
                        self.out.push_str("\n```\n\n");
                    }
                }
            }
            Element::MathInline { latex_source } => match self.options.flavor {
                MarkdownFlavor::GitHub => {
                    self.out.push('$');
                    self.out.push_str(latex_source);
                    self.out.push('$');
                }
                MarkdownFlavor::CommonMark | MarkdownFlavor::Discord => {
                    self.out.push('`');
                    self.out.push_str(latex_source);
                    self.out.push('`');
                }
            },
            Element::CheckBox { checked, .. } => {
                self.out.push_str(if *checked { "[x] " } else { "[ ] " });
            }
            Element::Color(color) => self.render_elements(&color.elements),
            Element::Include(include) => self.render_elements(&include.elements),
            Element::WikidotBlockFrame(frame) => self.render_elements(&frame.children),
            Element::LineBreak => self.out.push_str("  \n"),
            Element::LineBreaks(count) => {
                for _ in 0..count.get() {
                    self.out.push('\n');
                }
            }
            Element::HorizontalRule => {
                self.ensure_blank_line();
                self.out.push_str("---\n\n");
            }
            Element::User { name, .. } => {
                self.out.push('@');
                self.out.push_str(name);
            }
            _ => {}
        }
    }

    fn render_container(&mut self, container: &Container<'a>) {
        let inner = self.render_elements_to_string(container.elements());
        match container.ctype() {
            ContainerType::Bold => {
                self.out.push_str("**");
                self.out.push_str(&inner);
                self.out.push_str("**");
            }
            ContainerType::Italics => {
                self.out.push('*');
                self.out.push_str(&inner);
                self.out.push('*');
            }
            ContainerType::Underline => match self.options.flavor {
                MarkdownFlavor::Discord => {
                    self.out.push_str("__");
                    self.out.push_str(&inner);
                    self.out.push_str("__");
                }
                MarkdownFlavor::CommonMark | MarkdownFlavor::GitHub => {
                    self.out.push_str("<u>");
                    self.out.push_str(&inner);
                    self.out.push_str("</u>");
                }
            },
            ContainerType::Strikethrough => match self.options.flavor {
                MarkdownFlavor::GitHub | MarkdownFlavor::Discord => {
                    self.out.push_str("~~");
                    self.out.push_str(&inner);
                    self.out.push_str("~~");
                }
                MarkdownFlavor::CommonMark => {
                    self.out.push_str("<s>");
                    self.out.push_str(&inner);
                    self.out.push_str("</s>");
                }
            },
            ContainerType::Monospace => {
                self.out.push('`');
                self.out.push_str(&inner);
                self.out.push('`');
            }
            ContainerType::Superscript => {
                self.out.push_str("<sup>");
                self.out.push_str(&inner);
                self.out.push_str("</sup>");
            }
            ContainerType::Subscript => {
                self.out.push_str("<sub>");
                self.out.push_str(&inner);
                self.out.push_str("</sub>");
            }
            ContainerType::Header(heading) => {
                self.ensure_blank_line();
                let hashes = "#".repeat(usize::from(heading.level.value()));
                self.out.push_str(&hashes);
                self.out.push(' ');
                self.out.push_str(inner.trim());
                self.out.push_str("\n\n");
            }
            ContainerType::Paragraph => {
                self.ensure_blank_line();
                self.out.push_str(inner.trim());
                self.out.push_str("\n\n");
            }
            ContainerType::Blockquote => {
                self.ensure_blank_line();
                for line in inner.trim().lines() {
                    self.out.push_str("> ");
                    self.out.push_str(line);
                    self.out.push('\n');
                }
                self.out.push('\n');
            }
            ContainerType::Hidden => {}
            ContainerType::Invisible => match self.options.flavor {
                MarkdownFlavor::Discord => {
                    self.out.push_str("||");
                    self.out.push_str(&inner);
                    self.out.push_str("||");
                }
                MarkdownFlavor::CommonMark | MarkdownFlavor::GitHub => {
                    self.out.push_str(&inner);
                }
            },
            ContainerType::Div
            | ContainerType::Span
            | ContainerType::HeadingLabel
            | ContainerType::Mark
            | ContainerType::Note
            | ContainerType::Insertion
            | ContainerType::Deletion
            | ContainerType::Size
            | ContainerType::Ruby
            | ContainerType::RubyText
            | ContainerType::Align(_) => {
                self.out.push_str(&inner);
            }
        }
    }

    fn render_footnotes(&mut self) {
        if self.tree.footnotes.is_empty() {
            return;
        }
        self.ensure_blank_line();
        for (idx, footnote) in self.tree.footnotes.iter().enumerate() {
            let number = idx + 1;
            let body = self.render_elements_to_string(footnote);
            match self.options.flavor {
                MarkdownFlavor::GitHub => {
                    self.out
                        .push_str(&format!("[^{number}]: {}\n", body.trim()));
                }
                MarkdownFlavor::CommonMark | MarkdownFlavor::Discord => {
                    self.out.push_str(&format!("{number}. {}\n", body.trim()));
                }
            }
        }
        self.out.push('\n');
    }

    fn render_list(&mut self, ltype: ListType, items: &[ListItem<'a>]) {
        if self.list_depth == 0 {
            self.ensure_blank_line();
        } else if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        let mut ordinal = 1usize;
        let mut content_offset = 2;
        for item in items.iter() {
            let (prefix, elements) = match item {
                ListItem::Elements { elements, .. } => {
                    let prefix = match ltype {
                        ListType::Numbered => {
                            let p = format!("{ordinal}. ");
                            ordinal += 1;
                            p
                        }
                        ListType::Bullet | ListType::Generic => "- ".to_owned(),
                    };
                    content_offset = prefix.len();
                    (prefix, elements.as_slice())
                }
                ListItem::SubList { element } => (
                    " ".repeat(content_offset),
                    std::slice::from_ref(element.as_ref()),
                ),
            };
            self.list_depth += 1;
            let body = self.render_elements_to_string(elements);
            self.list_depth -= 1;

            self.out.push_str(&prefix);
            for (index, line) in body.trim().lines().enumerate() {
                if index > 0 {
                    self.out.push('\n');
                    if !line.is_empty() {
                        self.out.push_str(&" ".repeat(content_offset));
                    }
                }
                self.out.push_str(line);
            }
            self.out.push('\n');
        }
        if self.list_depth == 0 {
            self.out.push('\n');
        }
    }

    fn render_table(&mut self, table: &Table<'a>) {
        let col_count = table
            .rows
            .iter()
            .map(|row| row.cells.len())
            .max()
            .unwrap_or(0);
        if col_count == 0 {
            return;
        }
        self.ensure_blank_line();

        for (row_idx, row) in table.rows.iter().enumerate() {
            self.out.push('|');
            for col_idx in 0..col_count {
                let cell_text = row
                    .cells
                    .get(col_idx)
                    .map(|cell| {
                        self.render_elements_to_string(&cell.elements)
                            .replace('|', "\\|")
                            .replace('\n', " ")
                    })
                    .unwrap_or_default();
                self.out.push(' ');
                self.out.push_str(cell_text.trim());
                self.out.push_str(" |");
            }
            self.out.push('\n');
            if row_idx == 0 {
                self.out.push('|');
                for _ in 0..col_count {
                    self.out.push_str(" --- |");
                }
                self.out.push('\n');
            }
        }
        self.out.push('\n');
    }

    fn format_link_location(&self, location: &LinkLocation<'a>) -> String {
        match location {
            LinkLocation::Url(url) => url.to_string(),
            LinkLocation::Page(page_ref) => {
                let path = format!("/{}", page_ref.page);
                match self.options.base_url.as_deref() {
                    Some(base) => format!("{}{path}", base.trim_end_matches('/')),
                    None => path,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::{PageRef, ScoreValue};
    use ftml::layout::Layout;
    use ftml::settings::WikitextMode;
    use ftml::tree::{
        AttributeMap, EmailDescriptionDetails, ImageElement, ImageSize, IncludeElement,
        TableCell, TableRow, TableType, WikidotBlockFrameElement,
    };
    use std::borrow::Cow;
    use std::num::NonZeroU32;

    fn render(source: &str, flavor: MarkdownFlavor) -> String {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("sandbox"),
            title: Cow::Borrowed("Test Page"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let options = MarkdownRenderOptions::new(flavor);
        render_wikitext_to_markdown(source, &page_info, &settings, &options)
    }

    #[test]
    fn renders_headings_inline_formatting_and_lists_in_github_flavor() {
        let src = "+ Title\n\n**Bold** //Italic// --Strike-- {{code}}\n\n* One\n* Two";
        let md = render(src, MarkdownFlavor::GitHub);
        assert!(md.contains("# Title"), "{md}");
        assert!(md.contains("**Bold**"), "{md}");
        assert!(md.contains("*Italic*"), "{md}");
        assert!(md.contains("~~Strike~~"), "{md}");
        assert!(md.contains("`code`"), "{md}");
        assert!(md.contains("- One\n- Two"), "{md}");
    }

    #[test]
    fn differentiates_discord_and_commonmark_flavors() {
        let src = "__under__ --gone--\n\n[[collapsible show=\"Spoiler\"]]\nsecret\n[[/collapsible]]";
        let discord = render(src, MarkdownFlavor::Discord);
        assert!(discord.contains("__under__"), "{discord}");
        assert!(discord.contains("~~gone~~"), "{discord}");
        assert!(discord.contains("||secret||"), "{discord}");

        let cm = render(src, MarkdownFlavor::CommonMark);
        assert!(cm.contains("<u>under</u>"), "{cm}");
        assert!(cm.contains("<s>gone</s>"), "{cm}");
        assert!(cm.contains("<details>"), "{cm}");
    }

    #[test]
    fn renders_color_text_without_markup() {
        let md = render("##red|colored##", MarkdownFlavor::GitHub);
        assert!(md.contains("colored"), "{md}");
    }

    #[test]
    fn renders_tables_and_code_blocks() {
        let src = "||~ Name ||~ Value ||\n|| A || 1 ||\n\n[[code type=\"rust\"]]\nfn main() {}\n[[/code]]";
        let md = render(src, MarkdownFlavor::GitHub);
        assert!(md.contains("| Name | Value |"), "{md}");
        assert!(md.contains("| --- | --- |"), "{md}");
        assert!(md.contains("| A | 1 |"), "{md}");
        assert!(md.contains("```rust\nfn main() {}\n```"), "{md}");
    }

    #[test]
    fn renders_first_attachment_image_source() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("sandbox"),
            title: Cow::Borrowed("Test Page"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut source = "[[image :first size=\"thumbnail\"]]".to_owned();
        ftml::preprocess_for_layout(&mut source, settings.layout);
        let tokens = ftml::tokenize(&source);
        let (tree, errors) = ftml::parse(&tokens, &page_info, &settings).into();
        assert!(errors.is_empty(), "{errors:?}");
        let md = render_tree_to_markdown(
            &tree,
            &MarkdownRenderOptions::new(MarkdownFlavor::GitHub),
        );
        assert!(md.contains("](attachment:first)"), "{md}");
    }

    #[test]
    fn inline_elements_have_exact_markdown_forms() {
        for (source, expected) in [
            ("a^^b^^ c,,d,,", "a<sup>b</sup> c<sub>d</sub>"),
            (
                "[https://a.example/x label]",
                "[label](https://a.example/x)",
            ),
            ("[[[scp-173]]]", "[scp-173](/scp-173)"),
            ("[[[scp-173|Statue]]]", "[Statue](/scp-173)"),
            (
                "https://a.example/x",
                "[https://a.example/x](https://a.example/x)",
            ),
            ("me@a.example", "<me@a.example>"),
            ("[[$ x^2 $]]", "$x^2$"),
            ("one\ntwo", "one  \ntwo"),
            ("{$name}", "{$name}"),
            ("[[user roku]]", "@roku"),
            ("[[span]]s[[/span]]", "s"),
            ("[[# here]]x", "x"),
            ("[[checkbox]] a [[*checkbox]] b", "[ ] a [x] b"),
            ("[[file a.png | label]]", "[label](a.png)"),
        ] {
            assert_eq!(render(source, MarkdownFlavor::GitHub), expected, "{source}");
        }
    }

    #[test]
    fn image_sources_expand_to_addresses() {
        for (source, expected) in [
            (
                "[[image https://a.example/x.png alt=\"Alt\"]]",
                "![Alt](https://a.example/x.png)",
            ),
            ("[[image x.png]]", "![](x.png)"),
            ("[[image /page/x.png]]", "![](/local--files/page/x.png)"),
            (
                "[[image /site/page/x.png]]",
                "![](https://site.wikidot.com/local--files/page/x.png)",
            ),
        ] {
            assert_eq!(render(source, MarkdownFlavor::GitHub), expected, "{source}");
        }
    }

    #[test]
    fn block_elements_have_exact_markdown_forms() {
        for (source, expected) in [
            ("text\n\n----\n\nmore", "text\n\n---\n\nmore"),
            ("> quoted\n> again", "> quoted  \n> again"),
            (
                "# one\n# two\n * nested\n# three",
                "1. one\n2. two\n   - nested\n3. three",
            ),
            (
                ": key : value\n: other : thing",
                "**key**: value\n**other**: thing",
            ),
            ("[[code]]\nplain\n[[/code]]", "```\nplain\n```"),
            (
                "[[tabview]]\n[[tab One]]\nfirst\n[[/tab]]\n[[tab Two]]\nsecond\n[[/tab]]\n[[/tabview]]",
                "### One\n\nfirst\n\n### Two\n\nsecond",
            ),
            ("[[math]]\nx^2\n[[/math]]", "$$\nx^2\n$$"),
            ("[[=]]\ncentered\n[[/=]]", "centered"),
        ] {
            assert_eq!(render(source, MarkdownFlavor::GitHub), expected, "{source}");
        }
    }

    #[test]
    fn flavors_differ_for_math_footnotes_and_hidden_text() {
        let source = "a[[footnote]]note[[/footnote]] [[$ x $]]\n\n[[math]]\ny\n[[/math]]";
        for (flavor, expected) in [
            (
                MarkdownFlavor::GitHub,
                "a[^1] $x$\n\n$$\ny\n$$\n\n[^1]: note",
            ),
            (
                MarkdownFlavor::CommonMark,
                "a[1] `x`\n\n```tex\ny\n```\n\n1. note",
            ),
            (
                MarkdownFlavor::Discord,
                "a[1] `x`\n\n```tex\ny\n```\n\n1. note",
            ),
        ] {
            assert_eq!(render(source, flavor), expected, "{flavor:?}");
        }
    }

    #[test]
    fn wikidot_layout_links_flickr_photos() {
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        assert_eq!(
            render_wikitext_to_markdown(
                "[[image flickr:1234]]",
                &PageInfo::dummy(),
                &settings,
                &MarkdownRenderOptions::new(MarkdownFlavor::GitHub),
            ),
            "![](https://www.flickr.com/photos/1234)",
        );
    }

    #[test]
    fn nested_list_blocks_stay_inside_their_item() {
        for (source, expected) in [
            ("* a\n * b\n  * c\n* d", "- a\n  - b\n    - c\n- d"),
            ("* a\n # b\n # c", "- a\n  1. b\n  2. c"),
            (
                "[[ul]]\n[[li]]\na\n\nb\n[[/li]]\n[[ul]]\n[[li]]c[[/li]]\n[[/ul]]\n[[/ul]]",
                "- a  \n  b\n  - c",
            ),
        ] {
            assert_eq!(render(source, MarkdownFlavor::GitHub), expected, "{source}");
        }
    }

    #[test]
    fn explicit_footnote_block_places_the_notes_once() {
        assert_eq!(
            render(
                "a[[footnote]]n[[/footnote]]\n\n[[footnoteblock]]\n\nend",
                MarkdownFlavor::GitHub,
            ),
            "a[^1]\n\n[^1]: n\n\nend",
        );
        assert_eq!(
            render("[[footnoteblock]]\n\nend", MarkdownFlavor::GitHub),
            "end",
        );
    }

    #[test]
    fn renderer_expands_page_links_against_the_base_url() {
        let page_info = PageInfo::dummy();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let options = MarkdownRenderOptions::new(MarkdownFlavor::GitHub)
            .with_base_url("https://wiki.example/");
        let tokens = ftml::tokenize("[[[scp-173|Statue]]]");
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();

        assert_eq!(
            MarkdownRenderer::new(options).render(&tree),
            "[Statue](https://wiki.example/scp-173)",
        );
    }

    fn render_elements(
        elements: Vec<Element<'static>>,
        flavor: MarkdownFlavor,
    ) -> String {
        let tree = SyntaxTree {
            elements,
            ..SyntaxTree::default()
        };
        MarkdownRenderer::new(MarkdownRenderOptions::new(flavor)).render(&tree)
    }

    fn text(value: &'static str) -> Element<'static> {
        Element::Text(Cow::Borrowed(value))
    }

    #[test]
    fn blocks_after_inline_text_start_on_a_blank_line() {
        let table = || {
            Element::Table(Box::new(Table {
                table_type: TableType::default(),
                attributes: AttributeMap::default(),
                rows: vec![TableRow {
                    attributes: AttributeMap::default(),
                    cells: vec![TableCell {
                        header: false,
                        column_span: NonZeroU32::MIN,
                        align: None,
                        attributes: AttributeMap::default(),
                        elements: vec![text("cell")],
                    }],
                }],
            }))
        };
        assert_eq!(
            render_elements(vec![text("before"), table()], MarkdownFlavor::GitHub),
            "before\n\n| cell |\n| --- |"
        );
        assert_eq!(
            render_elements(
                vec![text("before"), Element::LineBreak, table()],
                MarkdownFlavor::GitHub
            ),
            "before  \n\n| cell |\n| --- |"
        );
    }

    #[test]
    fn a_table_without_cells_writes_nothing() {
        let table = Element::Table(Box::new(Table {
            table_type: TableType::default(),
            attributes: AttributeMap::default(),
            rows: Vec::new(),
        }));
        assert_eq!(
            render_elements(
                vec![text("before"), table, text(" after")],
                MarkdownFlavor::GitHub
            ),
            "before after"
        );
    }

    #[test]
    fn wrapper_elements_write_their_children() {
        let children = || vec![text("inner")];
        for element in [
            Element::Anchor {
                target: None,
                attributes: AttributeMap::default(),
                elements: Box::new(children()),
            },
            Element::TabView(vec![TabViewItem::Content(children())]),
            Element::Include(Box::new(IncludeElement {
                paragraph_safe: false,
                variables: Default::default(),
                location: PageRef::page_only("component:box"),
                elements: children(),
            })),
            Element::WikidotBlockFrame(Box::new(WikidotBlockFrameElement {
                attributes: AttributeMap::default(),
                children: children(),
                collapsible_link: None,
                omit_close: false,
                outer_close_eof: false,
            })),
        ] {
            let name = element.name();
            assert_eq!(
                render_elements(vec![element], MarkdownFlavor::GitHub),
                "inner",
                "{name}"
            );
        }
    }

    #[test]
    fn links_fall_back_to_their_target_when_the_label_is_a_page_title() {
        assert_eq!(
            render("[[[scp-173|]]]", MarkdownFlavor::GitHub),
            "[/scp-173](/scp-173)"
        );
        assert_eq!(
            render_elements(
                vec![Element::EmailDescribed {
                    email: Box::new(Cow::Borrowed("me@a.example")),
                    label: Box::new(Cow::Borrowed("Me")),
                    details: EmailDescriptionDetails::empty(),
                }],
                MarkdownFlavor::GitHub
            ),
            "[Me](mailto:me@a.example)"
        );
    }

    #[test]
    fn hidden_text_is_dropped_and_invisible_text_becomes_a_discord_spoiler() {
        let source = "a[[hidden]]secret[[/hidden]]b[[invisible]]faint[[/invisible]]c";
        assert_eq!(render(source, MarkdownFlavor::GitHub), "abfaintc");
        assert_eq!(render(source, MarkdownFlavor::Discord), "ab||faint||c");
    }

    #[test]
    fn line_counts_and_hidden_footnote_blocks() {
        assert_eq!(
            render_elements(
                vec![
                    text("a"),
                    Element::LineBreaks(NonZeroU32::new(3).unwrap()),
                    text("b")
                ],
                MarkdownFlavor::GitHub
            ),
            "a\n\n\nb"
        );
        let source = "x[[footnote]]note[[/footnote]]\n\n[[footnoteblock hide=\"true\"]]";
        assert_eq!(render(source, MarkdownFlavor::GitHub), "x[^1]");
    }

    #[test]
    fn implicit_attachments_use_their_file_name() {
        let source = ImageSource::ImplicitAttachment {
            file: Cow::Borrowed("a b.png"),
            page: None,
            alt: Cow::Borrowed("a b.png"),
            size: ImageSize::Medium,
        };
        let image = Element::Image(Box::new(ImageElement {
            source,
            link: None,
            alignment: None,
            attributes: AttributeMap::default(),
            target: None,
        }));
        assert_eq!(
            render_elements(vec![image], MarkdownFlavor::GitHub),
            "![](a b.png)"
        );
    }

    #[test]
    fn blank_lines_inside_a_list_item_stay_unindented() {
        let source = "[[ul]]\n[[li]]\n[[code]]\na\n\nb\n[[/code]]\n[[/li]]\n[[/ul]]";
        assert_eq!(
            render(source, MarkdownFlavor::GitHub),
            "- ```\n  a\n\n  b\n  ```"
        );
    }
}
