/** Side-by-side MediaWiki wikitext to Wikijump / FTML syntax Rosetta guide. */

export interface RosettaEntry {
  category: string
  feature: string
  mediawiki: string
  wikijump: string
  notes: string
}

/**
 * Comprehensive comparison table modeled after the Arch Linux Pacman
 * Rosetta.
 */
export const MEDIAWIKI_ROSETTA_ENTRIES: readonly RosettaEntry[] = [
  {
    category: "Headings & Structure",
    feature: "Level 1–3 headings",
    mediawiki: "= H1 =\n== H2 ==\n=== H3 ===",
    wikijump: "+ H1\n++ H2\n+++ H3",
    notes: "FTML uses leading plus signs (`+` through `++++++`) at the start of a line."
  },
  {
    category: "Headings & Structure",
    feature: "Horizontal rule",
    mediawiki: "----",
    wikijump: "----",
    notes: "Identical four-or-more hyphens on their own line."
  },
  {
    category: "Headings & Structure",
    feature: "Table of contents",
    mediawiki: "__TOC__ / __NOTOC__",
    wikijump: "[[toc]]",
    notes:
      "FTML inserts a TOC explicitly with `[[toc]]` (no automatic TOC unless requested)."
  },
  {
    category: "Inline Formatting",
    feature: "Bold & italic",
    mediawiki: "'''bold''' and ''italic''",
    wikijump: "**bold** and //italic//",
    notes: "Combine as `**//bold italic//**`."
  },
  {
    category: "Inline Formatting",
    feature: "Strikethrough & underline",
    mediawiki: "<s>strike</s> / <u>underline</u>",
    wikijump: "--strike-- / __underline__",
    notes: "Native FTML tokens without raw HTML tags."
  },
  {
    category: "Inline Formatting",
    feature: "Monospace / inline code",
    mediawiki: "<code>foo()</code>",
    wikijump: "{{foo()}}",
    notes: "Double curly braces render inline teletype text."
  },
  {
    category: "Inline Formatting",
    feature: "Escape / nowiki literal",
    mediawiki: "<nowiki>[[not a link]]</nowiki>",
    wikijump: "@@[[not a link]]@@",
    notes: "Double at-signs suppress wikitext parsing inline."
  },
  {
    category: "Links & Interwiki",
    feature: "Internal wiki link",
    mediawiki: "[[Page Name]] or [[Page Name|Label]]",
    wikijump: "[[[page-name]]] or [[[page-name | Label]]]",
    notes: "Triple brackets link by normalized page slug."
  },
  {
    category: "Links & Interwiki",
    feature: "External link",
    mediawiki: "[https://example.com Example]",
    wikijump: "[https://example.com Example]",
    notes: "Prefix URL with `*` (`[*https://example.com Example]`) to open in a new tab."
  },
  {
    category: "Links & Interwiki",
    feature: "Interwiki link",
    mediawiki: "[[w:Rust (programming language)|Rust]]",
    wikijump: "[[[wikipedia:Rust_(programming_language) | Rust]]]",
    notes: "Uses site-configured interwiki prefix mappings."
  },
  {
    category: "Lists & Quotes",
    feature: "Unordered & ordered lists",
    mediawiki: "* item\n** nested\n# numbered",
    wikijump: "* item\n * nested\n# numbered",
    notes: "FTML indents nested list items with leading spaces before `*` or `#`."
  },
  {
    category: "Lists & Quotes",
    feature: "Blockquote",
    mediawiki: "<blockquote>Quoted text</blockquote>",
    wikijump: "> Quoted text",
    notes: "Prefix each quoted line with `> ` (stack `>>` for nested quotes)."
  },
  {
    category: "Tables & Media",
    feature: "Simple table",
    mediawiki: '{| class="wikitable"\n! Header\n|-\n| Cell\n|}',
    wikijump: "||~ Header ||\n|| Cell ||",
    notes: "For complex layouts use `[[table]]`, `[[row]]`, `[[hcell]]`, and `[[cell]]`."
  },
  {
    category: "Tables & Media",
    feature: "Embedded image",
    mediawiki: "[[File:Example.png|thumb|Caption]]",
    wikijump: '[[image Example.png width="300px" alt="Caption"]]',
    notes:
      "Use `[[include component:image-block name=Example.png|caption=Caption]]` for captioned frames."
  },
  {
    category: "Templates, Modules & Conditionals",
    feature: "Transclude template with parameters",
    mediawiki: "{{Infobox|title=SCP-173|class=Euclid}}",
    wikijump: "[[include component:infobox\n|title=SCP-173\n|class=Euclid\n]]",
    notes: "Template variables are referenced as `{$title}` inside the included page."
  },
  {
    category: "Templates, Modules & Conditionals",
    feature: "Conditional on tags / categories",
    mediawiki: "{{#ifeq:{{NAMESPACE}}|Help|...}}",
    wikijump: "[[iftags +scp -archived]]\n...\n[[/iftags]]",
    notes:
      "Wikijump also supports unified `[[if ...]]` conditionals over page context variables."
  },
  {
    category: "Templates, Modules & Conditionals",
    feature: "Dynamic page listing",
    mediawiki: "Special:PrefixIndex / DynamicPageList",
    wikijump:
      '[[module ListPages category="_default" tags="+scp" order="created_at desc"]]\n%%title_linked%%\n[[/module]]',
    notes: "Built-in module supporting pagination, sorting, and custom output templates."
  },
  {
    category: "Code, Math & Footnotes",
    feature: "Syntax-highlighted code block",
    mediawiki: '<syntaxhighlight lang="rust">fn main() {}</syntaxhighlight>',
    wikijump: '[[code type="rust"]]\nfn main() {}\n[[/code]]',
    notes: "Supports language highlighting via Prism/FTML."
  },
  {
    category: "Code, Math & Footnotes",
    feature: "LaTeX math",
    mediawiki: "<math>E = mc^2</math>",
    wikijump: "[[$ E = mc^2 $]] or [[math]]\nE = mc^2\n[[/math]]",
    notes: "Inline math uses `[[$ ... $]]`; display equations use `[[math]]`."
  },
  {
    category: "Code, Math & Footnotes",
    feature: "Footnotes / references",
    mediawiki: "Text<ref>Citation</ref> ... <references />",
    wikijump: "Text[[footnote]]Citation[[/footnote]] ... [[footnoteblock]]",
    notes:
      'Named footnote reuse is supported via `[[footnote name="a"]]` and `[[footnoteref name="a"]]`.'
  },
  {
    category: "Page Metadata & Comments",
    feature: "Hidden source comment",
    mediawiki: "<!-- internal note -->",
    wikijump: "[!-- internal note --]",
    notes: "Stripped during FTML parsing and never emitted to HTML."
  },
  {
    category: "Page Metadata & Comments",
    feature: "Page redirect",
    mediawiki: "#REDIRECT [[Target Page]]",
    wikijump: '[[module Redirect destination="target-page"]]',
    notes: "Supports both internal slugs and external destinations."
  },
  {
    category: "Page Metadata & Comments",
    feature: "Categories vs. Tags",
    mediawiki: "[[Category:Euclid]]",
    wikijump: "Page tags (`euclid`) + single URL category prefix (`scp:173`)",
    notes:
      "MediaWiki categories map most closely to Wikijump page tags; Wikijump categories behave like MediaWiki namespaces."
  }
]

/**
 * Filters Rosetta entries by free-text query across category, feature,
 * syntax, and notes.
 *
 * @param query - Search query string
 * @returns Matching `RosettaEntry` items
 */
export function filterRosettaEntries(query: string): RosettaEntry[] {
  const needle = query.trim().toLowerCase()
  if (!needle) return [...MEDIAWIKI_ROSETTA_ENTRIES]
  return MEDIAWIKI_ROSETTA_ENTRIES.filter(
    (entry) =>
      entry.category.toLowerCase().includes(needle) ||
      entry.feature.toLowerCase().includes(needle) ||
      entry.mediawiki.toLowerCase().includes(needle) ||
      entry.wikijump.toLowerCase().includes(needle) ||
      entry.notes.toLowerCase().includes(needle)
  )
}
