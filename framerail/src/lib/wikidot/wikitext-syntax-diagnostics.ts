export type WikitextSyntaxDiagnostic = {
  code:
    | "unclosed-block"
    | "stray-closer"
    | "crossed-block"
    | "unterminated-attribute-quote"
    | "inline-block-crossing"
    | "unterminated-comment"
  severity: "error" | "warning"
  from: number
  to: number
  message: string
  relatedFrom?: number
}

type Block = { name: string; from: number; to: number }
type Inline = { marker: string; from: number; boundary: boolean }

const blockNames = new Set([
  "div",
  "collapsible",
  "tabview",
  "tab",
  "span",
  "code",
  "html"
])
const closers = new Set([...blockNames, "module"])
const inlineMarkers = ["**", "//", "__", "--", "##"]

const diagnostic = (
  code: WikitextSyntaxDiagnostic["code"],
  from: number,
  to: number,
  message: string,
  relatedFrom?: number
): WikitextSyntaxDiagnostic => ({
  code,
  severity: "error",
  from,
  to,
  message,
  ...(relatedFrom === undefined ? {} : { relatedFrom })
})

const directiveEnd = (source: string, start: number): { end: number; quote?: number } => {
  let quote = ""
  let quoteFrom
  for (let i = start + 2; i < source.length; i += 1) {
    const character = source[i]
    if (quote) {
      if (character === quote) quote = ""
      else if (character === "\n" || character === "\r")
        return { end: i, quote: quoteFrom }
    } else if (character === "'" || character === '"') {
      quote = character
      quoteFrom = i
    } else if (character === "]" && source[i + 1] === "]") {
      return { end: i + 2, quote: undefined }
    }
  }
  return { end: source.length, quote: quote ? quoteFrom : undefined }
}

const markerName = (marker: string): string => (marker === "##" ? "color" : marker)

export function diagnoseWikitext(source: string): WikitextSyntaxDiagnostic[] {
  const issues: WikitextSyntaxDiagnostic[] = []
  const blocks: Block[] = []
  const inlines: Inline[] = []
  let i = 0
  let literal = false
  let literalBlock: "code" | "html" | undefined

  const addBoundary = () => {
    for (const inline of inlines) inline.boundary = true
  }

  while (i < source.length) {
    if (literalBlock) {
      const close = source.indexOf(`[[/${literalBlock}]]`, i)
      if (close < 0) break
      i = close + literalBlock.length + 5
      blocks.pop()
      literalBlock = undefined
      continue
    }
    if (source.startsWith("[!--", i)) {
      const close = source.indexOf("--]", i + 4)
      if (close < 0) {
        issues.push(
          diagnostic("unterminated-comment", i, source.length, "Unterminated comment")
        )
        break
      }
      i = close + 3
      continue
    }
    if (source.startsWith("@@", i)) {
      literal = !literal
      i += 2
      continue
    }
    if (literal) {
      i += 1
      continue
    }
    if (source.startsWith("\n\n", i) || source.startsWith("\r\n\r\n", i)) {
      addBoundary()
      i += source.startsWith("\r\n", i) ? 4 : 2
      continue
    }
    if (!source.startsWith("[[", i)) {
      const marker = inlineMarkers.find((candidate) => source.startsWith(candidate, i))
      if (marker) {
        const open = inlines.findIndex((entry) => entry.marker === marker)
        if (open < 0) inlines.push({ marker, from: i, boundary: false })
        else {
          const entry = inlines[open]
          if (entry.boundary) {
            issues.push(
              diagnostic(
                "inline-block-crossing",
                i,
                i + marker.length,
                `Inline ${markerName(marker)} marker crosses a block boundary`,
                entry.from
              )
            )
          }
          inlines.splice(open, 1)
        }
        i += marker.length
      } else i += 1
      continue
    }

    const head = directiveEnd(source, i)
    if (head.quote !== undefined) {
      issues.push(
        diagnostic(
          "unterminated-attribute-quote",
          head.quote,
          head.end,
          "Unterminated directive attribute quote"
        )
      )
      i = head.end
      continue
    }
    const raw = source.slice(i + 2, Math.max(i + 2, head.end - 2)).trim()
    const closing = raw.startsWith("/")
    const body = (closing ? raw.slice(1) : raw).trim()
    const nameMatch = /^([^\s]+)(?:\s|$)/.exec(body)
    const name = nameMatch?.[1]?.toLowerCase()
    const moduleBody = name === "module" && /^module\s+css(?:\s|$)/i.test(body)
    const isOpener = !closing && !!name && (blockNames.has(name) || moduleBody)
    const isCloser = closing && !!name && closers.has(name)
    if (isOpener) {
      addBoundary()
      const blockName = name === "module" ? "module" : name
      blocks.push({ name: blockName, from: i, to: head.end })
      if (blockName === "code" || blockName === "html") {
        literalBlock = blockName
      }
    } else if (isCloser) {
      addBoundary()
      const target = name === "module" ? "module" : name
      const match = blocks.findLastIndex((entry) => entry.name === target)
      if (match < 0) {
        issues.push(
          diagnostic("stray-closer", i, head.end, `Stray [[/${target}]] closer`)
        )
      } else if (match !== blocks.length - 1) {
        const opener = blocks[blocks.length - 1]
        issues.push(
          diagnostic(
            "crossed-block",
            i,
            head.end,
            `Crossed [[/${target}]] closer`,
            opener.from
          )
        )
        blocks.splice(match, 1)
      } else blocks.pop()
    }
    i = head.end
  }

  for (const block of blocks) {
    issues.push(
      diagnostic(
        "unclosed-block",
        block.from,
        block.to,
        `Unclosed [[${block.name}]] block`
      )
    )
  }
  issues.sort((left, right) => left.code.localeCompare(right.code))
  issues.sort((left, right) => left.to - right.to)
  issues.sort((left, right) => left.from - right.from)
  return issues
}
