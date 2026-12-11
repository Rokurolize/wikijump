export interface MissingAltItem {
  kind: "wikidot-image" | "html-img" | "video"
  line: number
  from: number
  to: number
  sourceRef: string
  snippet: string
}

export interface MissingAltTextReport {
  totalMediaCount: number
  withAltCount: number
  missingAltItems: MissingAltItem[]
  allHaveAlt: boolean
}

const WIKIDOT_IMAGE_RE = /\[\[(?:[=<>]|f[<>])?image\s+([^\]]+)\]\]/gi
const HTML_IMG_RE = /<img\b([^>]*)>/gi
const ALT_ATTR_RE = /\balt\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s\]>]+))/i

function lineNumberAt(source: string, index: number): number {
  let line = 1
  for (let i = 0; i < index && i < source.length; i++) {
    if (source.charCodeAt(i) === 10) line += 1
  }
  return line
}

function hasNonEmptyAlt(body: string): boolean {
  const match = ALT_ATTR_RE.exec(body)
  if (!match) return false
  const value = (match[1] ?? match[2] ?? match[3] ?? "").trim()
  return value.length > 0
}

export function scanMissingAltText(source: string): MissingAltTextReport {
  const missingAltItems: MissingAltItem[] = []
  let totalMediaCount = 0

  WIKIDOT_IMAGE_RE.lastIndex = 0
  let match: RegExpExecArray | null
  while ((match = WIKIDOT_IMAGE_RE.exec(source)) !== null) {
    totalMediaCount += 1
    const inner = match[1] ?? ""
    if (!hasNonEmptyAlt(inner)) {
      const sourceRef = inner.trim().split(/\s+/)[0] ?? ""
      missingAltItems.push({
        kind: "wikidot-image",
        line: lineNumberAt(source, match.index),
        from: match.index,
        to: match.index + match[0].length,
        sourceRef,
        snippet: match[0]
      })
    }
  }

  HTML_IMG_RE.lastIndex = 0
  while ((match = HTML_IMG_RE.exec(source)) !== null) {
    totalMediaCount += 1
    const attrs = match[1] ?? ""
    if (!hasNonEmptyAlt(attrs)) {
      const srcMatch = /\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(attrs)
      missingAltItems.push({
        kind: "html-img",
        line: lineNumberAt(source, match.index),
        from: match.index,
        to: match.index + match[0].length,
        sourceRef: srcMatch?.[1] ?? srcMatch?.[2] ?? "",
        snippet: match[0]
      })
    }
  }

  missingAltItems.sort((a, b) => a.from - b.from)
  const withAltCount = totalMediaCount - missingAltItems.length
  return {
    totalMediaCount,
    withAltCount,
    missingAltItems,
    allHaveAlt: totalMediaCount > 0 && missingAltItems.length === 0
  }
}

export function insertAltTextIntoWikitext(
  source: string,
  item: MissingAltItem,
  altText: string
): string {
  const cleaned = altText.trim().replaceAll('"', "'")
  if (!cleaned) return source
  const segment = source.slice(item.from, item.to)
  if (segment !== item.snippet) return source

  let updated: string
  if (item.kind === "wikidot-image" && segment.endsWith("]]")) {
    const withoutClosing = segment.slice(0, -2).replace(/\s+alt\s*=\s*(?:""|'')/i, "")
    updated = `${withoutClosing} alt="${cleaned}"]]`
  } else if (item.kind === "html-img" && segment.endsWith(">")) {
    const selfClosing = segment.endsWith("/>")
    const base = segment
      .slice(0, selfClosing ? -2 : -1)
      .replace(/\s+alt\s*=\s*(?:""|'')/i, "")
    updated = `${base} alt="${cleaned}"${selfClosing ? " />" : ">"}`
  } else {
    return source
  }

  return source.slice(0, item.from) + updated + source.slice(item.to)
}
