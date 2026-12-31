/**
 * In-editor FTML pseudo-language-server (completions, diagnostics, hover
 * docs, outline).
 */

import type {
  Completion,
  CompletionContext,
  CompletionResult
} from "@codemirror/autocomplete"
import type { Diagnostic } from "@codemirror/lint"
import type { EditorView } from "@codemirror/view"

import {
  diagnoseWikitext,
  type WikitextSyntaxDiagnostic
} from "../../wikidot/wikitext-syntax-diagnostics.ts"
import {
  describeWikitextIssue,
  wikitextInterfaceText,
  type WikitextMessageLocale,
  type WikitextSyntaxMessage
} from "../../wikidot/wikitext-syntax-messages.ts"

/** Structured diagnostic produced by the FTML pseudo-language-server. */
export interface FtmlDiagnostic {
  from: number
  to: number
  severity: "error" | "warning" | "info"
  message: string
  code: string
}

/** Heading entry extracted for document outline navigation. */
export interface FtmlOutlineItem {
  level: number
  title: string
  from: number
}

/** Hover documentation payload for an FTML block or module. */
export interface FtmlHoverInfo {
  symbol: string
  summary: string
  syntax: string
}

const BLOCK_DOCS: Readonly<Record<string, FtmlHoverInfo>> = {
  div: {
    symbol: "div",
    summary:
      "Block-level container element supporting class, style, and paragraphs attributes.",
    syntax: '[[div class="..."]]...[[/div]]'
  },
  span: {
    symbol: "span",
    summary: "Inline container element supporting class and style attributes.",
    syntax: '[[span class="..."]]...[[/span]]'
  },
  collapsible: {
    symbol: "collapsible",
    summary: "Expandable/collapsible section with configurable show and hide labels.",
    syntax: '[[collapsible show="+ Show" hide="- Hide"]]...[[/collapsible]]'
  },
  code: {
    symbol: "code",
    summary: "Literal syntax-highlighted code block.",
    syntax: '[[code type="rust"]]...[[/code]]'
  },
  tabview: {
    symbol: "tabview",
    summary: "Tabbed content container wrapping one or more [[tab]] blocks.",
    syntax: "[[tabview]][[tab Title]]...[[/tab]][[/tabview]]"
  },
  include: {
    symbol: "include",
    summary: "Transcludes another wiki page or component with optional variables.",
    syntax: "[[include :site:component:name var=value]]"
  },
  module: {
    symbol: "module",
    summary:
      "Invokes a built-in wiki module such as ListPages, Rate, CSS, or DynamicFont.",
    syntax: "[[module ListPages ...]]"
  }
}

const PAIRED_BLOCKS = new Set([
  "div",
  "span",
  "collapsible",
  "code",
  "tabview",
  "tab",
  "table",
  "row",
  "cell",
  "html",
  "iftags",
  "a",
  "ul",
  "ol",
  "li",
  "footnote"
])

const COMPLETION_ITEMS: readonly Completion[] = [
  {
    label: "[[div]]",
    detail: "Block container",
    type: "keyword",
    apply: '[[div class=""]]\n\n[[/div]]'
  },
  {
    label: "[[span]]",
    detail: "Inline container",
    type: "keyword",
    apply: '[[span class=""]][[/span]]'
  },
  {
    label: "[[collapsible]]",
    detail: "Collapsible block",
    type: "keyword",
    apply: '[[collapsible show="+ Show" hide="- Hide"]]\n\n[[/collapsible]]'
  },
  {
    label: "[[code]]",
    detail: "Code block",
    type: "keyword",
    apply: '[[code type=""]]\n\n[[/code]]'
  },
  {
    label: "[[include]]",
    detail: "Include component",
    type: "keyword",
    apply: "[[include ]]"
  },
  {
    label: "[[module ListPages]]",
    detail: "Query pages",
    type: "function",
    apply: "[[module ListPages]]\n\n[[/module]]"
  },
  {
    label: "[[module Rate]]",
    detail: "Rating widget",
    type: "function",
    apply: "[[module Rate]]"
  },
  {
    label: "[[module DynamicFont]]",
    detail: "Load custom font dynamically",
    type: "function",
    apply: '[[module DynamicFont family="" src="" unicode-range=""]]'
  },
  {
    label: "[[module CSS]]",
    detail: "Scoped page stylesheet",
    type: "function",
    apply: "[[module CSS]]\n\n[[/module]]"
  },
  {
    label: "[[tabview]]",
    detail: "Tabbed view",
    type: "keyword",
    apply: "[[tabview]]\n[[tab Title]]\n\n[[/tab]]\n[[/tabview]]"
  }
]

/**
 * Computes FTML block/module completions at a character offset.
 *
 * @param source - Full FTML document text
 * @param offset - Cursor offset in `source`
 * @returns Matching completions and replacement start index, or `null`
 */
export function completeFtml(
  source: string,
  offset: number
): { from: number; options: Completion[] } | null {
  const prefixStart = source.lastIndexOf("[[", offset)
  if (prefixStart === -1) return null
  const slice = source.slice(prefixStart, offset)
  if (slice.includes("]]") || slice.includes("\n")) return null
  const lower = slice.toLowerCase()
  const options = COMPLETION_ITEMS.filter((item) =>
    item.label.toLowerCase().startsWith(lower)
  )
  if (options.length === 0) return null
  return { from: prefixStart, options }
}

/**
 * CodeMirror 6 autocomplete source backed by `completeFtml`.
 *
 * @param context - CodeMirror completion context
 * @returns Completion result or `null`
 */
export function ftmlCompletionSource(
  context: CompletionContext
): CompletionResult | null {
  const result = completeFtml(context.state.doc.toString(), context.pos)
  if (!result) return null
  return { from: result.from, options: result.options }
}

/**
 * Checks FTML source for unclosed or mismatched paired block tags.
 *
 * @param source - Full FTML document text
 * @returns Ordered list of diagnostics
 */
export function diagnoseFtml(source: string): FtmlDiagnostic[] {
  const diagnostics: FtmlDiagnostic[] = []
  const stack: { name: string; from: number; to: number }[] = []
  const tagRe = /\[\[(\/?)([a-zA-Z][a-zA-Z0-9_-]*)(?:_)?(?:\s+[^\]]*)?\]\]/g
  let inCode = false

  for (const match of source.matchAll(tagRe)) {
    const isClosing = match[1] === "/"
    const name = match[2].toLowerCase()
    const from = match.index ?? 0
    const to = from + match[0].length

    if (inCode) {
      if (isClosing && name === "code") {
        inCode = false
        stack.pop()
      }
      continue
    }

    if (!PAIRED_BLOCKS.has(name)) continue

    if (!isClosing) {
      stack.push({ name, from, to })
      if (name === "code") inCode = true
    } else {
      const top = stack[stack.length - 1]
      if (!top) {
        diagnostics.push({
          from,
          to,
          severity: "error",
          code: "ftml-unexpected-close",
          message: `Unexpected closing tag [[/${name}]] with no matching opening tag.`
        })
      } else if (top.name !== name) {
        diagnostics.push({
          from,
          to,
          severity: "error",
          code: "ftml-mismatched-close",
          message: `Expected [[/${top.name}]] before [[/${name}]].`
        })
      } else {
        stack.pop()
      }
    }
  }

  for (const unclosed of stack) {
    diagnostics.push({
      from: unclosed.from,
      to: unclosed.to,
      severity: "error",
      code: "ftml-unclosed-block",
      message: `Unclosed [[${unclosed.name}]] block.`
    })
  }

  return diagnostics
}

/** Diagnostic source label shown for structural wikitext syntax findings. */
export const WIKITEXT_SYNTAX_SOURCE = "wikitext-syntax"

const MAX_SHOWN_DIAGNOSTICS = 200

const renderSyntaxMessage = ({ title, help }: WikitextSyntaxMessage) => {
  const dom = document.createElement("div")
  const heading = document.createElement("div")
  heading.className = "wikitext-lint-title"
  heading.textContent = title
  const detail = document.createElement("div")
  detail.textContent = help
  dom.append(heading, detail)
  return dom
}

/**
 * Converts one syntax finding to CodeMirror's shape.
 *
 * @param issue - Finding produced by `diagnoseWikitext`
 * @param source - Full wikitext document the finding refers to
 * @param locale - Language of the explanation
 * @returns CodeMirror diagnostic with the same UTF-16 range
 */
export function wikitextSyntaxDiagnosticToCodeMirror(
  issue: WikitextSyntaxDiagnostic,
  source: string,
  locale: WikitextMessageLocale = "en"
): Diagnostic {
  const message = describeWikitextIssue(issue, source, locale)
  const { fix } = issue
  return {
    from: issue.from,
    to: issue.to,
    severity: issue.severity,
    source: WIKITEXT_SYNTAX_SOURCE,
    message: `${message.title}\n${message.help}`,
    renderMessage: () => renderSyntaxMessage(message),
    ...(fix
      ? {
          actions: [
            {
              name: wikitextInterfaceText(locale).fix,
              apply: (view: EditorView, from: number) => {
                const moved = from - issue.from
                view.dispatch({
                  changes: {
                    from: fix.from + moved,
                    to: fix.to + moved,
                    insert: fix.insert
                  }
                })
              }
            }
          ]
        }
      : {})
  }
}

/**
 * Runs the wikitext syntax scanner for CodeMirror.
 *
 * @param source - Full wikitext document
 * @param locale - Language of the explanations
 * @returns Syntax diagnostics in document order
 */
export function diagnoseWikitextForCodeMirror(
  source: string,
  locale: WikitextMessageLocale = "en"
): Diagnostic[] {
  return diagnoseWikitext(source)
    .slice(0, MAX_SHOWN_DIAGNOSTICS)
    .map((issue) => wikitextSyntaxDiagnosticToCodeMirror(issue, source, locale))
}

/**
 * Creates a CodeMirror 6 linter source backed by the wikitext syntax
 * scanner.
 *
 * @param locale - Language of the explanations
 * @returns Function that lints the current document of an EditorView
 */
export const wikitextLinterSource =
  (locale: WikitextMessageLocale = "en") =>
  (view: EditorView): Diagnostic[] =>
    diagnoseWikitextForCodeMirror(view.state.doc.toString(), locale)

/** CodeMirror 6 linter source for Sheaf's pseudo-FTML language support. */
export const ftmlLinterSource = wikitextLinterSource()

/**
 * Looks up hover documentation for the FTML block tag at `offset`.
 *
 * @param source - Full FTML document text
 * @param offset - Character offset under cursor
 * @returns Hover info or `null`
 */
export function hoverFtml(source: string, offset: number): FtmlHoverInfo | null {
  const start = source.lastIndexOf("[[", offset)
  if (start === -1) return null
  const end = source.indexOf("]]", start)
  if (end === -1 || offset > end + 2) return null
  const inner = source
    .slice(start + 2, end)
    .trim()
    .replace(/^\/+/, "")
  const name = inner.split(/[\s_]/)[0]?.toLowerCase() ?? ""
  return BLOCK_DOCS[name] ?? null
}

/**
 * Extracts heading outline entries (`+ Heading`, `++ Subheading`, etc.).
 *
 * @param source - Full FTML document text
 * @returns List of outline items in document order
 */
export function extractFtmlOutline(source: string): FtmlOutlineItem[] {
  const items: FtmlOutlineItem[] = []
  let offset = 0
  for (const line of source.split("\n")) {
    const match = /^(\+{1,6})\s+(.+)$/.exec(line)
    if (match) {
      items.push({
        level: match[1].length,
        title: match[2].trim(),
        from: offset
      })
    }
    offset += line.length + 1
  }
  return items
}
