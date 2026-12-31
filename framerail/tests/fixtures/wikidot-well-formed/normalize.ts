export type WellFormedFamily =
  | "blocks-typography"
  | "lists"
  | "tables"
  | "structural-blocks"
  | "includes"
  | "core-modules"
  | "media"
  | "technical-utility"

export interface WellFormedCase {
  id: string
  family: WellFormedFamily
  kind: "well-formed"
  source: string
  reference_html: string
  reference_text: string[]
  reference_attributes: Record<string, unknown>
  provenance: string
  browser_assertions: string[]
}

export interface WellFormedManifest {
  schema_version: number
  suite: string
  scope: "well-formed-only"
  malformed_policy: string
  provenance_note: string
  cases: WellFormedCase[]
}

const NON_SEMANTIC_TABVIEW_ID = /wiki-tabview-[0-9a-f]{32}/gu
const NON_SEMANTIC_HTML_IFRAME_ID = /wj-html-iframe-(\d+)-[0-9a-f]{8}/gu

export function normalizeWellFormedHtml(
  html: string,
  options: { collapseDeclaredWhitespace?: boolean } = {}
): string {
  let normalized = html
    .replace(NON_SEMANTIC_TABVIEW_ID, "wiki-tabview-<id>")
    .replace(NON_SEMANTIC_HTML_IFRAME_ID, "wj-html-iframe-$1-<hash>")
  if (options.collapseDeclaredWhitespace) {
    normalized = normalized.replace(/>\s+</gu, "><").trim()
  }
  return normalized
}

export function extractWellFormedCaseMap(
  manifest: WellFormedManifest
): Map<string, WellFormedCase> {
  return new Map(manifest.cases.map((entry) => [entry.id, entry]))
}

export function hasBalancedDoubleBracketBlocks(source: string): boolean {
  const withoutLiterals = source.replace(/\[!--[\s\S]*?--\]/gu, "")
  const stack: string[] = []
  const tagPattern =
    /\[\[(\/?)(collapsible|tabview|tab|gallery|footnote|html)\b[^\]]*\]\]/giu
  let match: RegExpExecArray | null
  while ((match = tagPattern.exec(withoutLiterals)) !== null) {
    const isClose = match[1] === "/"
    const name = match[2].toLowerCase()
    if (!isClose) {
      stack.push(name)
      continue
    }
    if (stack.pop() !== name) {
      return false
    }
  }
  return stack.length === 0
}

function extractOpeningIframeTags(html: string): string[] {
  const tags: string[] = []
  const startPattern = /<iframe(?=[\s>/])/giu
  let match: RegExpExecArray | null
  while ((match = startPattern.exec(html)) !== null) {
    const start = match.index
    let quote: string | null = null
    let end = start + match[0].length
    while (end < html.length) {
      const ch = html[end]
      if (quote) {
        if (ch === quote) quote = null
      } else if (ch === '"' || ch === "'") {
        quote = ch
      } else if (ch === ">") {
        tags.push(html.slice(start, end + 1))
        break
      }
      end += 1
    }
    startPattern.lastIndex = end + 1
  }
  return tags
}

export function findSandboxViolations(html: string): string[] {
  const violations: string[] = []
  for (const tag of extractOpeningIframeTags(html)) {
    if (!/\bsrcdoc\s*=/iu.test(tag)) continue
    const sandboxMatch = /\bsandbox\s*=\s*"([^"]*)"/iu.exec(tag)
    if (!sandboxMatch) {
      violations.push("srcdoc iframe is missing sandbox attribute")
      continue
    }
    const tokens = sandboxMatch[1].trim().split(/\s+/u).filter(Boolean)
    if (tokens.includes("allow-same-origin")) {
      violations.push("srcdoc iframe sandbox must not include allow-same-origin")
    }
  }
  return violations
}
