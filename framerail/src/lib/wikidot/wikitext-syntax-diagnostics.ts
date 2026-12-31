import { maskWikitextLiterals } from "./wikitext-syntax-literals.ts"
import {
  alignmentTags,
  attributeTags,
  closestModule,
  closestName,
  knownTags,
  moduleNamed,
  ownLineTags,
  pairedTags,
  requiredParents
} from "./wikitext-syntax-tags.ts"

export type WikitextSyntaxCode =
  | "unclosed-block"
  | "stray-closer"
  | "crossed-block"
  | "unterminated-attribute-quote"
  | "inline-block-crossing"
  | "unterminated-comment"
  | "missing-bracket"
  | "missing-slash"
  | "misspelled-tag"
  | "misspelled-module"
  | "malformed-closer"
  | "typographic-character"
  | "unquoted-attribute"
  | "text-after-opener"
  | "misplaced-block"
  | "unclosed-inline"
  | "unfinished-table-row"
  | "missing-space"

export type WikitextSyntaxFix = { from: number; to: number; insert: string }

export type WikitextSyntaxDiagnostic = {
  code: WikitextSyntaxCode
  severity: "error" | "warning"
  from: number
  to: number
  subject: string
  relatedFrom?: number
  fix?: WikitextSyntaxFix
}

type Tag = {
  name: string
  closing: boolean
  from: number
  nameEnd: number
  end: number
  unterminated?: boolean
}
type OpenBlock = Tag & { optional: boolean; aligned?: boolean }
type Report = (
  code: WikitextSyntaxCode,
  from: number,
  to: number,
  subject: string,
  extra?: { relatedFrom?: number; fix?: WikitextSyntaxFix }
) => void

const structuralCodes = new Set<WikitextSyntaxCode>([
  "unclosed-block",
  "stray-closer",
  "unterminated-attribute-quote",
  "unterminated-comment",
  "missing-bracket",
  "missing-slash",
  "malformed-closer"
])
const bracketPattern =
  /［［[^\]］\n]{0,80}(?:］］|\]\])|(?<!\[)\[\[(?!\[)|(?<!\[)\[\/?(?:div|span|collapsible|size|tabview|tab|table|row|cell|hcell|module|include|image|iftags|footnote)(?=[\s\]])[^[\]\n]*\]\](?!\])/giu
const widePattern = /［［[^\]］\n]*(?:］］|\]\])|\[\[[^\]］\n]*］］/uy
const tagPattern =
  /(［［|\[\[?)([/\\]?)(\s*)(\*?[a-z][a-z0-9-]*|f?[<>=]image|f?[<>]toc|==?|[<>])(\/?)(_?)(?=[\s\]］]|$)/iuy

const lineEnd = (text: string, from: number): number => {
  const end = text.indexOf("\n", from)
  return end < 0 ? text.length : end
}

const startsLine = (text: string, from: number): boolean =>
  !text.slice(text.lastIndexOf("\n", from - 1) + 1, from).trim()

type Head =
  | { kind: "closed"; end: number }
  | { kind: "quote"; end: number; quote: number }
  | { kind: "open"; end: number }

const scanHead = (text: string, from: number, strict: boolean): Head => {
  let depth = 0
  let quote: number | undefined
  let quoteDepth = 0
  let beforeValue = false
  for (let i = from; i < text.length; i += 1) {
    const character = text[i]
    const pair = character === text[i + 1] ? character : ""
    if (pair === "[") {
      const nestedIftags =
        (text.slice(i, i + 8).toLowerCase() === "[[iftags" &&
          /[\s\]]/u.test(text[i + 8] ?? "")) ||
        text.slice(i, i + 11).toLowerCase() === "[[/iftags]]"
      if (
        strict &&
        quote === undefined &&
        !nestedIftags &&
        !/[#$*]/u.test(text[i + 2] ?? "")
      ) {
        return { kind: "open", end: Math.min(i, lineEnd(text, from)) }
      }
      depth += 1
      i += 1
    } else if (pair === "]") {
      if (quote !== undefined && depth === quoteDepth) {
        return { kind: "quote", end: i + 2, quote }
      }
      if (depth === 0) return { kind: "closed", end: i + 2 }
      depth -= 1
      i += 1
    } else if (character === "]" && strict && quote === undefined) {
      return { kind: "open", end: i + 1 }
    } else if (character === '"') {
      if (quote !== undefined) quote = undefined
      else if (beforeValue) {
        quote = i
        quoteDepth = depth
      }
    }
    if (!/\s/u.test(character)) beforeValue = character === "="
  }
  return quote === undefined
    ? { kind: "open", end: Math.min(lineEnd(text, from), text.length) }
    : { kind: "quote", end: lineEnd(text, quote), quote }
}

const straighten = (head: string): string =>
  head
    .replace(/(=\s*)[“”„‟＂]([^“”„‟＂"\n\]]*)[“”„‟＂"]/gu, '$1"$2"')
    .replace(/\u3000/u, " ")

const checkAttributes = (source: string, tag: Tag, report: Report) => {
  const head = source.slice(tag.nameEnd, tag.end)
  const typographic = /=\s*[“”„‟＂]|^\u3000/u.exec(head)
  if (typographic) {
    report("typographic-character", tag.from, tag.end, typographic[0].slice(-1), {
      fix: { from: tag.nameEnd, to: tag.end, insert: straighten(head) }
    })
    return
  }
  if (!attributeTags.has(tag.name)) return
  const bare =
    /^(?:\s+[\w-]+\s*=\s*"[^"]*")*\s+([\w-]+)\s*=\s*([^\s"'[\]][^\s"[\]]*)/u.exec(head)
  if (!bare) return
  const to = tag.nameEnd + bare[0].length
  const from = to - bare[2].length
  const complete = /^\s*(?:\]\]|[\w-]+\s*=)/u.test(source.slice(to, tag.end))
  report("unquoted-attribute", from, to, bare[1], {
    ...(complete ? { fix: { from, to, insert: `"${bare[2]}"` } } : {})
  })
}

const scanBlocks = (source: string, text: string, report: Report): string => {
  const open: OpenBlock[] = []
  const interrupted: OpenBlock[] = []
  const parts: string[] = []
  let copied = 0
  let includeEnd: number | undefined

  const closeBlock = (tag: Tag, correctName: () => string | undefined) => {
    let match = open.findLastIndex((entry) => entry.name === tag.name)
    if (match < 0) {
      const name = correctName()
      if (name) match = open.findLastIndex((entry) => entry.name === name)
    }
    if (match >= 0) {
      const aligned = alignmentTags.includes(open[match].name)
      for (const entry of open.splice(match).slice(1)) {
        interrupted.push({ ...entry, aligned })
      }
      return
    }
    const crossed = interrupted.findLastIndex((entry) => entry.name === tag.name)
    if (crossed >= 0) {
      const [opener] = interrupted.splice(crossed, 1)
      if (!opener.optional && !opener.aligned && !alignmentTags.includes(tag.name)) {
        report("crossed-block", tag.from, tag.end, `[[/${tag.name}]]`, {
          relatedFrom: opener.from
        })
      }
      return
    }
    if (!knownTags.has(tag.name)) return
    if (includeEnd !== undefined && !text.slice(includeEnd, tag.from).trim()) return
    report("stray-closer", tag.from, tag.end, `[[/${tag.name}]]`)
  }

  const spelling = (tag: Tag): string | undefined => {
    const name = tag.name.replace(/^\*/u, "")
    if (knownTags.has(name)) return undefined
    if (tag.closing) {
      return (
        closestName(
          name,
          open.toReversed().map((entry) => entry.name)
        ) ?? closestName(name, pairedTags)
      )
    }
    const paired = closestName(name, pairedTags)
    const rest = text.slice(tag.nameEnd, tag.end)
    if (paired) {
      const closes = new RegExp(`\\[\\[/(?:${name}|${paired})\\]\\]`, "iu")
      if (/=/u.test(rest) || closes.test(text.slice(tag.end, tag.end + 20_000))) {
        return paired
      }
    }
    const single = closestName(name, knownTags)
    return single && !pairedTags.has(single) && /[=/.:]/u.test(rest) ? single : undefined
  }

  const visit = (from: number): number => {
    tagPattern.lastIndex = from
    const match = tagPattern.exec(text)
    if (!match) return from + 1
    const [whole, bracket, slash, gap, rawName, trailingSlash, underscore] = match
    const tag: Tag = {
      name: rawName.toLowerCase(),
      closing: slash !== "" || trailingSlash !== "",
      from,
      nameEnd: from + whole.length,
      end: from + whole.length
    }
    const known = knownTags.has(tag.name.replace(/^\*/u, ""))
    if (!known && moduleNamed(tag.name) && !tag.closing) {
      const end = scanHead(text, tag.nameEnd, true).end
      report("misspelled-module", from, end, rawName, {
        fix: {
          from: tag.nameEnd - rawName.length,
          to: tag.nameEnd,
          insert: `module ${moduleNamed(tag.name)}`
        }
      })
      return end
    }
    if (gap && (!tag.closing || !known)) return from + 1
    const strict = tag.closing || attributeTags.has(tag.name) || tag.name === "size"
    widePattern.lastIndex = from
    const wide = known ? widePattern.exec(text)?.[0] : undefined
    const head: Head = wide
      ? { kind: "closed", end: from + wide.length }
      : scanHead(text, tag.nameEnd, strict)
    tag.end = head.end

    if (wide) {
      const inner = straighten(source.slice(from + 2, tag.end - 2))
      report(
        "typographic-character",
        from,
        tag.end,
        wide.includes("［［") ? "［［" : "］］",
        {
          fix: { from, to: tag.end, insert: `[[${inner}]]` }
        }
      )
    }
    if (!known && head.kind !== "closed") return from + 2

    if (tag.name === "include") {
      if (head.kind === "open") {
        report("missing-bracket", from, lineEnd(text, from), "")
        return lineEnd(text, from)
      }
      includeEnd = tag.end
      return tag.end
    }
    if (bracket === "[") {
      report("missing-bracket", from, tag.end, "", {
        fix: { from, to: from, insert: "[" }
      })
    } else if (head.kind === "open" && tag.name !== "module") {
      const end = from + text.slice(from, tag.end).trimEnd().length
      const insert = text[end - 1] === "]" ? "]" : "]]"
      report("missing-bracket", from, end, "", { fix: { from: end, to: end, insert } })
    } else if (head.kind === "open") return tag.nameEnd

    if (tag.closing) {
      const expected = `[[/${rawName}]]`
      const written = text.slice(from, tag.end)
      if (
        known &&
        !wide &&
        bracket === "[[" &&
        head.kind === "closed" &&
        written !== expected
      ) {
        report("malformed-closer", from, tag.end, expected, {
          fix: { from, to: tag.end, insert: expected }
        })
      }
      closeBlock(tag, () => {
        const name = spelling(tag)
        if (name) {
          report("misspelled-tag", from, tag.end, `[[/${name}]]`, {
            fix: { from, to: tag.end, insert: `[[/${name}]]` }
          })
        }
        return name
      })
      return tag.end
    }

    if (!known) {
      const name = spelling(tag)
      if (!name) return tag.end
      report("misspelled-tag", from, tag.end, `[[${name}]]`, {
        fix: {
          from: tag.nameEnd - whole.length + 2,
          to: tag.nameEnd,
          insert: name + underscore
        }
      })
      tag.name = name
    }
    if (head.kind === "quote") {
      const closed = text.startsWith("]]", head.end - 2)
      const valueEnd = head.quote + text.slice(head.quote, head.end - 2).trimEnd().length
      report(
        "unterminated-attribute-quote",
        head.quote,
        Math.min(head.end, lineEnd(text, head.quote)),
        `[[${rawName}]]`,
        closed ? { fix: { from: valueEnd, to: valueEnd, insert: '"' } } : {}
      )
    } else if (!wide) checkAttributes(source, tag, report)

    if (tag.name === "module") return openModule(tag, head.kind !== "closed")
    if (!pairedTags.has(tag.name)) return tag.end

    const parents = requiredParents[tag.name]
    if (
      parents &&
      includeEnd === undefined &&
      !open.some((entry) => entry.name === "module" || parents.includes(entry.name))
    ) {
      report("misplaced-block", from, tag.end, `[[${tag.name}]]`)
    }
    if (head.kind === "closed") checkOwnLine(tag)
    open.push({ ...tag, optional: tag.name === "gallery" || head.kind !== "closed" })
    return tag.end
  }

  const checkOwnLine = (tag: Tag) => {
    if (!ownLineTags.has(tag.name)) return
    const rest = text.slice(tag.end, lineEnd(text, tag.end))
    if (!rest.trim()) return
    report("text-after-opener", tag.from, tag.end, `[[${tag.name}]]`, {
      fix: { from: tag.end, to: tag.end, insert: "\n" }
    })
  }

  const openModule = (tag: Tag, unfinished: boolean): number => {
    const argument = /^\s+([^\s\]]+)/u.exec(text.slice(tag.nameEnd, tag.end))
    const name = argument?.[1] ?? ""
    if (argument && !moduleNamed(name)) {
      const suggestion = closestModule(name)
      const to = tag.nameEnd + argument[0].length
      if (suggestion) {
        report("misspelled-module", tag.from, tag.end, suggestion, {
          fix: { from: to - name.length, to, insert: suggestion }
        })
      }
    }
    const css = name.toLowerCase() === "css"
    const include = /^\s*\[\[include\s/iu.test(text.slice(tag.end, tag.end + 200))
    open.push({ ...tag, optional: !css || include || unfinished })
    return tag.end
  }

  const pattern = new RegExp(bracketPattern)
  for (let token = pattern.exec(text); token; token = pattern.exec(text)) {
    const end = visit(token.index)
    if (end > token.index + 2) {
      const gap = text.slice(token.index, end).replace(/[^\n]/gu, "\ue000")
      parts.push(text.slice(copied, token.index), gap)
      copied = end
    }
    pattern.lastIndex = Math.max(end, token.index + 1)
  }
  parts.push(text.slice(copied))

  const unclosed = new Map<string, OpenBlock>()
  const reportUnclosed = (block: OpenBlock) =>
    report("unclosed-block", block.from, block.end, `[[/${block.name}]]`)
  const candidates = [...open, ...interrupted].filter((entry) => !entry.optional)
  for (const block of candidates.sort((left, right) => left.from - right.from)) {
    const outer = unclosed.get(block.name)
    const bare = block.end - block.from === block.name.length + 4
    if (outer && bare && startsLine(text, block.from)) {
      const at = block.from + 2
      report("missing-slash", block.from, block.end, `[[/${block.name}]]`, {
        relatedFrom: outer.from,
        fix: { from: at, to: at, insert: "/" }
      })
      unclosed.delete(block.name)
      continue
    }
    if (outer) reportUnclosed(outer)
    unclosed.set(block.name, block)
  }
  for (const block of unclosed.values()) reportUnclosed(block)
  return parts.join("")
}

const scanLinks = (source: string, text: string, report: Report) => {
  for (const match of text.matchAll(/\[\[\[([^[\]\n]*)(\]*)/gu)) {
    const end = match.index + match[0].length
    if (!match[1].trim() || match[2].length >= 3) continue
    if (match[2] === "" && text[end] !== undefined && text[end] !== "\n") continue
    if (match[2] === "" && /^[^[]*\]\]\]/u.test(text.slice(end, end + 500))) continue
    report("missing-bracket", match.index, end, "", {
      ...(match[2]
        ? { fix: { from: end, to: end, insert: "]".repeat(3 - match[2].length) } }
        : {})
    })
  }
  for (const match of text.matchAll(
    /(?<!\[)\[\[(?!#if(?:expr)?(?=\s|$))([^[\]\n|]+\|[^[\]\n|]*)\]\](\]?)(?!\])/giu
  )) {
    const end = match.index + match[0].length
    const insert = `[[[${source.slice(match.index + 2, match.index + 2 + match[1].length)}]]]`
    report("missing-bracket", match.index, end, "", {
      fix: { from: match.index, to: end, insert }
    })
  }
  for (const match of text.matchAll(
    /(?<!\[)\[\*?(?:https?|ftp):\ue000[^[\]\n]*(?=\n|$)/gu
  )) {
    report("missing-bracket", match.index, match.index + match[0].length, "")
  }
}

const scanLines = (text: string, report: Report) => {
  for (const match of text.matchAll(
    /^(\+{1,6}\*?|[*#]|>+)(?=[^\s\d+*#>\ue000]|(?<=>)\d)[^\n]*/gmu
  )) {
    const [line, marker] = match
    if (line.includes(marker, marker.length)) continue
    const end = match.index + marker.length
    report("missing-space", match.index, end, marker, {
      fix: { from: end, to: end, insert: " " }
    })
  }
  for (const match of text.matchAll(/^\|\|[^\n]*/gmu)) {
    const line = match[0].trimEnd()
    if (/(?:\|\|| _|\ue000)$/u.test(line)) continue
    const end = match.index + line.length
    report("unfinished-table-row", match.index + line.lastIndexOf("||"), end, "||", {
      fix: { from: end, to: end, insert: line.endsWith("|") ? "|" : " ||" }
    })
  }
}

const inlinePattern =
  /\n[ \t\r>]*\n|(?<!\*)\*\*(?!\*)|(?<!\/)\/\/(?!\/)|(?<!_)__(?!_)|(?<!\^)\^\^(?!\^)|(?<!,),,(?!,)|\{\{|\}\}|##/gu
const opensColor = /^ *[a-z0-9#]+ *\|/iu
const opensText = /^[\p{L}\p{N}\p{Ps}\p{Pi}"'*_/{#^\ue000-]/u

const scanInline = (text: string, report: Report) => {
  const prose = text.replace(/\[\[\[[^[\]|\n]*/gu, (target) =>
    "\ue000".repeat(target.length)
  )
  const reportUnclosed = (marker: string, from: number) => {
    const rest = prose.slice(from + 2, from + 40)
    const opens = (marker === "##" ? opensColor : opensText).test(rest)
    const insideWord = /[a-z\d]/iu.test(prose[from - 1] ?? "") && /^[a-z\d]/iu.test(rest)
    if (opens && !insideWord && prose[from - 1] !== "[") {
      report("unclosed-inline", from, from + 2, marker)
    }
  }
  let previous = new Map<string, number>()
  let current = new Map<string, number[]>()
  const endParagraph = () => {
    const unpaired = new Map<string, number>()
    for (const [marker, positions] of current) {
      if (positions.length % 2 === 0) continue
      const opener = previous.get(marker)
      const [first] = positions
      if (opener !== undefined && marker !== "{{" && /\S/u.test(prose[first - 1])) {
        previous.delete(marker)
        report("inline-block-crossing", first, first + 2, marker, { relatedFrom: opener })
      } else unpaired.set(marker, positions[positions.length - 1])
    }
    for (const [marker, from] of previous) reportUnclosed(marker, from)
    previous = unpaired
    current = new Map()
  }
  for (const match of prose.matchAll(inlinePattern)) {
    const token = match[0]
    if (token.includes("\n")) endParagraph()
    else if (token === "}}") current.get("{{")?.pop()
    else {
      const positions = current.get(token)
      if (positions) positions.push(match.index)
      else current.set(token, [match.index])
    }
  }
  endParagraph()
  endParagraph()
}

export function diagnoseWikitext(source: string): WikitextSyntaxDiagnostic[] {
  const issues: WikitextSyntaxDiagnostic[] = []
  const report: Report = (code, from, to, subject, extra) => {
    issues.push({
      code,
      severity: structuralCodes.has(code) ? "error" : "warning",
      from,
      to,
      subject: code === "missing-bracket" ? source.slice(from, to) : subject,
      ...extra
    })
  }
  const masked = maskWikitextLiterals(source)
  if (masked.openComment !== undefined) {
    report("unterminated-comment", masked.openComment, masked.openComment + 4, "[!--")
  }
  const prose = scanBlocks(source, masked.text, report)
  scanLinks(source, prose, report)
  scanLines(prose, report)
  scanInline(prose, report)
  return issues.sort((left, right) => left.from - right.from)
}
