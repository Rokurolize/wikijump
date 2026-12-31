const literalPattern =
  /\[!--|@@|@<|\[\[\$|\{\{[^}\n]*\}\}|(?:https?|ftp):\/\/[^\s\]|]+|\[\[(code|html|embed|embedaudio|embedvideo|form|gallery|math|module(?=\s+css\b))(?=[\s\]])[^\]]*\]\]/giu
const trailingMarkup = /(?:\*\*|\/\/|__|##|\}\}|,,|\^\^|--|["'])+$/u

const blank = (text: string, filler: string): string => text.replace(/[^\n]/gu, filler)

export type MaskedWikitext = { text: string; openComment?: number }

const closeOnLine = (source: string, from: number, close: string): number => {
  const end = source.indexOf(close, from)
  const line = source.indexOf("\n", from)
  return end < 0 || (line >= 0 && line < end) ? -1 : end + close.length
}

export function maskWikitextLiterals(source: string): MaskedWikitext {
  const parts: string[] = []
  let copied = 0
  let openComment: number | undefined
  const mask = (from: number, to: number, filler: string) => {
    parts.push(source.slice(copied, from), blank(source.slice(from, to), filler))
    copied = to
  }

  const pattern = new RegExp(literalPattern)
  const exhausted = new Set<string>()
  for (let token = pattern.exec(source); token; token = pattern.exec(source)) {
    const from = token.index
    const text = token[0]
    const body = from + text.length
    if (text === "[!--") {
      const close = source.indexOf("--]", body)
      if (close < 0) {
        openComment = from
        mask(from, source.length, " ")
        break
      }
      mask(from, close + 3, " ")
    } else if (text === "@@" || text === "@<" || text === "[[$") {
      const close = closeOnLine(
        source,
        body,
        { "@@": "@@", "@<": ">@", "[[$": "$]]" }[text]
      )
      if (close >= 0) mask(from, close, "\ue000")
    } else if (token[1]) {
      const name = token[1].toLowerCase()
      if (exhausted.has(name)) continue
      const closer = new RegExp(`\\[\\[/${name}\\]\\]`, "giu")
      closer.lastIndex = body
      const close = closer.exec(source)
      if (close) mask(body, close.index, "\ue000")
      else exhausted.add(name)
    } else if (text.startsWith("{{")) {
      mask(from, body, "\ue000")
    } else {
      const scheme = text.indexOf(":") + 1
      mask(from + scheme, body - (trailingMarkup.exec(text)?.[0].length ?? 0), "\ue000")
    }
    pattern.lastIndex = Math.max(copied, body)
  }
  parts.push(source.slice(copied))
  return { text: parts.join(""), ...(openComment === undefined ? {} : { openComment }) }
}
