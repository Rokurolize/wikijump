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
        ftml::parse(&tokens, page_info, settings).into();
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
                let text = match label {
                    LinkLabel::Text(t) | LinkLabel::TextPreservingNul(t) => t.to_string(),
                    LinkLabel::Slug(s) => s.to_string(),
                    LinkLabel::Url | LinkLabel::Page => href.clone(),
                    _ => href.clone(),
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
                if *hide || self.tree.footnotes.is_empty() {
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

    fn render_list(&mut self, ltype: ListType, items: &[ListItem<'a>]) {
        if self.list_depth == 0 {
            self.ensure_blank_line();
        }
        let indent = "  ".repeat(self.list_depth);
        let mut ordinal = 1usize;
        for item in items {
            match item {
                ListItem::Elements { elements, .. } => {
                    let body = self.render_elements_to_string(elements);
                    let prefix = match ltype {
                        ListType::Numbered => {
                            let p = format!("{ordinal}. ");
                            ordinal += 1;
                            p
                        }
                        ListType::Bullet | ListType::Generic => "- ".to_owned(),
                    };
                    self.out.push_str(&indent);
                    self.out.push_str(&prefix);
                    self.out.push_str(body.trim());
                    self.out.push('\n');
                }
                ListItem::SubList { element } => {
                    self.list_depth += 1;
                    self.render_element(element);
                    self.list_depth -= 1;
                }
            }
        }
        if self.list_depth == 0 {
            self.out.push('\n');
        }
    }

    fn render_table(&mut self, table: &Table<'a>) {
        if table.rows.is_empty() {
            return;
        }
        self.ensure_blank_line();
        let col_count = table
            .rows
            .iter()
            .map(|row| row.cells.len())
            .max()
            .unwrap_or(0);
        if col_count == 0 {
            return;
        }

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
    use ftml::data::ScoreValue;
    use ftml::layout::Layout;
    use ftml::settings::WikitextMode;
    use std::borrow::Cow;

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
}
