const tags = ["collapsible", "div", "tab", "include", "module", "span"] as const
type Tag = (typeof tags)[number]

function counts() {
  return { open: 0, close: 0, unclosed: [] as number[], extra: [] as number[] }
}

function inspect(text: string) {
  const totals = new Map(tags.map((tag) => [tag, counts()]))
  const normalized = text.replace(/\r\n?/gu, "\n")
  const lines = normalized ? normalized.split("\n") : []
  const structure = lines.map(() => [] as string[])
  const pattern = /(?<!\[)\[\[(\/?)([a-z]+)_?(?=\s|\]\])(?:(?!\[\[|\]\])[\s\S])*\]\]/giu
  let index = 0
  let lineEnd = lines[0]?.length
  for (const match of normalized.matchAll(pattern)) {
    while (match.index > lineEnd) {
      lineEnd += lines[++index].length + 1
    }
    const closing = match[1] === "/"
    const tag = match[2].toLowerCase() as Tag
    const count = totals.get(tag)
    if (!count || (tag === "include" && closing)) continue
    structure[index].push(closing ? `/${tag}` : tag)
    if (closing) {
      count.close++
      if (count.unclosed.pop() === undefined) count.extra.push(index + 1)
    } else {
      count.open++
      if (tag !== "include") count.unclosed.push(index + 1)
    }
  }
  totals.get("module")!.unclosed = []
  return { lines, structure, totals }
}

export function compareSourceLines(original: string, translation: string) {
  const source = inspect(original)
  const target = inspect(translation)
  const mismatches: number[] = []
  const rows = Array.from(
    { length: Math.max(source.lines.length, target.lines.length) },
    (_, index) => {
      const left = source.lines[index]
      const right = target.lines[index]
      const number = index + 1
      let reason = ""
      if (left === undefined) reason = "Target only"
      else if (right === undefined) reason = "Source only"
      else if (!left.trim() !== !right.trim()) reason = "Blank line"
      else if (source.structure[index].join(" ") !== target.structure[index].join(" ")) {
        reason = "Different tags"
      }
      if (reason) mismatches.push(number)
      return { number, left, right, reason }
    }
  )
  const comparison = tags.map((tag) => {
    const left = source.totals.get(tag)!
    const right = target.totals.get(tag)!
    return {
      tag,
      source: left,
      target: right,
      parity: left.open === right.open && left.close === right.close,
      balanced: [left, right].every(
        (count) => !count.unclosed.length && !count.extra.length
      )
    }
  })
  return {
    sourceLines: source.lines.length,
    targetLines: target.lines.length,
    delta: target.lines.length - source.lines.length,
    tags: comparison,
    rows,
    mismatches
  }
}
