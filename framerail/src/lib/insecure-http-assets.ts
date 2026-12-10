export interface InsecureHttpAssetMatch {
  url: string
  kind: "image" | "media" | "style" | "iframe" | "embed"
  line: number
}

const WIKITEXT_HTTP_IMAGE = /\[\[(?:[=<>f]|f<|f>)*image\s+(http:\/\/[^\s\]|"']+)/giu
const WIKITEXT_HTTP_IFRAME =
  /\[\[(?:iframe|embedvideo|embedaudio)\s+(http:\/\/[^\s\]|"']+)/giu
const CSS_HTTP_URL = /(?:@import\s+(?:url\()?["']?|url\(["']?)(http:\/\/[^\s"')]+)/giu
const HTML_HTTP_ASSET =
  /<(img|iframe|video|audio|source|link|script|embed|object)\b[^>]*?\b(?:src|href)\s*=\s*["']?(http:\/\/[^\s"'>]+)/giu

function isLocalDevHttpUrl(url: string): boolean {
  const lower = url.toLowerCase()
  return (
    lower.startsWith("http://localhost") ||
    lower.startsWith("http://127.0.0.1") ||
    lower.startsWith("http://[::1]")
  )
}

export function findInsecureHttpAssetUrls(wikitext: string): InsecureHttpAssetMatch[] {
  const matches: InsecureHttpAssetMatch[] = []
  let inCodeBlock = false
  const lines = wikitext.split(/\r?\n/u)

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i]
    const trimmedLower = line.trim().toLowerCase()
    if (trimmedLower.startsWith("[[code")) {
      inCodeBlock = true
      continue
    }
    if (trimmedLower.startsWith("[[/code")) {
      inCodeBlock = false
      continue
    }
    if (inCodeBlock) continue

    const lineNo = i + 1
    for (const m of line.matchAll(WIKITEXT_HTTP_IMAGE)) {
      const url = m[1]
      if (url && !isLocalDevHttpUrl(url)) {
        matches.push({ url, kind: "image", line: lineNo })
      }
    }
    for (const m of line.matchAll(WIKITEXT_HTTP_IFRAME)) {
      const url = m[1]
      if (url && !isLocalDevHttpUrl(url)) {
        matches.push({ url, kind: "iframe", line: lineNo })
      }
    }
    for (const m of line.matchAll(CSS_HTTP_URL)) {
      const url = m[1]
      if (url && !isLocalDevHttpUrl(url)) {
        matches.push({ url, kind: "style", line: lineNo })
      }
    }
    for (const m of line.matchAll(HTML_HTTP_ASSET)) {
      const tag = m[1]?.toLowerCase()
      const url = m[2]
      if (!url || isLocalDevHttpUrl(url)) continue
      const kind =
        tag === "img"
          ? "image"
          : tag === "video" || tag === "audio" || tag === "source"
            ? "media"
            : tag === "link"
              ? "style"
              : tag === "iframe"
                ? "iframe"
                : "embed"
      matches.push({ url, kind, line: lineNo })
    }
  }

  return matches
}
