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

type Block = { name: string; from: number; to: number; optional: boolean }
type Head = { end: number; closed: boolean; quote?: number }

const directivePattern =
  /\[\[(\/?)(div|collapsible|tabview|tab|span|code|html|module|include)_?(?=[\s\]]|$)\s*(css\b)?/iuy
const tokenPattern =
  /\[!--|@@|@<|\[\[\[|\[\[|(?:https?|ftp):\/\/[^\s\]|]+|\*\*|\/\/|__|##|\r?\n(?:[ \t]*\r?\n)+/giu
const inlineNames: Readonly<Record<string, string>> = {
  "**": "**",
  "//": "//",
  "__": "__",
  "##": "color"
}

const lineEnd = (source: string, from: number): number => {
  const end = source.indexOf("\n", from)
  return end < 0 ? source.length : end
}

const skipOnLine = (
  source: string,
  from: number,
  open: string,
  close: string
): number => {
  const end = source.indexOf(close, from + open.length)
  return end < 0 || end > lineEnd(source, from) ? from + open.length : end + close.length
}

const includeStartsAfter = (source: string, to: number): boolean =>
  /^\s*\[\[include\s/iu.test(source.slice(to, to + 200))

const followsEquals = (source: string, from: number): boolean => {
  let i = from - 1
  while (/\s/u.test(source[i])) i -= 1
  return source[i] === "="
}

const directiveHead = (source: string, start: number): Head => {
  let depth = 0
  let quote: number | undefined
  let quoteDepth = 0
  for (let i = start + 2; i < source.length; i += 1) {
    const pair = source.slice(i, i + 2)
    if (pair === "[[") {
      depth += 1
      i += 1
    } else if (pair === "]]") {
      if (quote !== undefined && depth === quoteDepth) {
        return { end: i + 2, closed: true, quote }
      }
      if (depth === 0) return { end: i + 2, closed: true }
      depth -= 1
      i += 1
    } else if (source[i] !== '"') continue
    else if (quote !== undefined) quote = undefined
    else if (followsEquals(source, i)) {
      quote = i
      quoteDepth = depth
    }
  }
  const end = quote === undefined ? source.length : lineEnd(source, quote)
  return { end, closed: false, quote }
}

export function diagnoseWikitext(source: string): WikitextSyntaxDiagnostic[] {
  const issues: WikitextSyntaxDiagnostic[] = []
  const blocks: Block[] = []
  const pending: Block[] = []
  let inlines = new Map<string, number>()
  let previousInlines = new Map<string, number>()
  let includeEnd: number | undefined

  const report = (
    code: WikitextSyntaxDiagnostic["code"],
    from: number,
    to: number,
    message: string,
    relatedFrom?: number
  ) => {
    issues.push({
      code,
      severity: "error",
      from,
      to,
      message,
      ...(relatedFrom === undefined ? {} : { relatedFrom })
    })
  }

  const endParagraph = () => {
    previousInlines = inlines
    inlines = new Map()
  }

  const toggleInline = (marker: string, from: number) => {
    if (inlines.delete(marker)) return
    const opener = previousInlines.get(marker)
    const to = from + marker.length
    const closes = opener !== undefined && /\S/u.test(source[from - 1])
    if (!closes) {
      if (/\S/u.test(source[to] ?? " ")) inlines.set(marker, from)
      return
    }
    previousInlines.delete(marker)
    report(
      "inline-block-crossing",
      from,
      to,
      `Inline ${inlineNames[marker]} marker crosses a block boundary`,
      opener
    )
  }

  const closeBlock = (name: string, from: number, to: number) => {
    const match = blocks.findLastIndex((entry) => entry.name === name)
    if (match >= 0) {
      pending.push(...blocks.splice(match).slice(1))
      return
    }
    const crossed = pending.findLastIndex((entry) => entry.name === name)
    if (crossed < 0) {
      if (includeEnd !== undefined && !source.slice(includeEnd, from).trim()) return
      report("stray-closer", from, to, `Stray [[/${name}]] closer`)
      return
    }
    const [opener] = pending.splice(crossed, 1)
    if (opener.optional) return
    report("crossed-block", from, to, `Crossed [[/${name}]] closer`, opener.from)
  }

  const directive = (from: number): number => {
    directivePattern.lastIndex = from
    const match = directivePattern.exec(source)
    if (!match) return from + 2
    const name = match[2].toLowerCase()
    const head = directiveHead(source, from)
    if (name === "include") {
      if (!head.closed) return from + 2
      includeEnd = head.end
      return head.end
    }
    if (match[1]) {
      closeBlock(name, from, head.end)
      return head.end
    }
    if (head.quote !== undefined) {
      report(
        "unterminated-attribute-quote",
        head.quote,
        head.end,
        "Unterminated directive attribute quote"
      )
    }
    const css = name === "module" && !!match[3]
    const optional =
      head.quote !== undefined ||
      (name === "module" && (!css || includeStartsAfter(source, head.end)))
    blocks.push({ name, from, to: head.end, optional })
    if (name !== "code" && name !== "html" && !css) return head.end
    const closer = new RegExp(`\\[\\[/${name}\\s*\\]\\]`, "giu")
    closer.lastIndex = head.end
    const close = closer.exec(source)
    if (!close) return head.end
    blocks.pop()
    return closer.lastIndex
  }

  tokenPattern.lastIndex = 0
  for (let token = tokenPattern.exec(source); token; token = tokenPattern.exec(source)) {
    const from = token.index
    const text = token[0]
    if (text === "[!--") {
      const close = source.indexOf("--]", from + 4)
      if (close < 0) {
        report("unterminated-comment", from, source.length, "Unterminated comment")
      }
      tokenPattern.lastIndex = close < 0 ? source.length : close + 3
    } else if (text === "@@") {
      tokenPattern.lastIndex = skipOnLine(source, from, "@@", "@@")
    } else if (text === "@<")
      tokenPattern.lastIndex = skipOnLine(source, from, "@<", ">@")
    else if (text === "[[[") {
      tokenPattern.lastIndex = skipOnLine(source, from, "[[[", "]]]")
    } else if (text === "[[") tokenPattern.lastIndex = directive(from)
    else if (text in inlineNames) toggleInline(text, from)
    else if (text.includes("\n")) endParagraph()
  }

  for (const block of [...blocks, ...pending]) {
    if (block.optional) continue
    report("unclosed-block", block.from, block.to, `Unclosed [[${block.name}]] block`)
  }
  return issues.sort((left, right) => left.from - right.from)
}
