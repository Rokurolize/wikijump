import { createHash } from "node:crypto"

export type HeaderPair = [string, string]

export interface CachedArticleResponseEntry {
  status: number
  headers: HeaderPair[]
  body: string
  bodyBuffer?: Buffer
}

export const isHeaderPair = (value: unknown): value is HeaderPair => {
  return (
    Array.isArray(value) &&
    value.length === 2 &&
    typeof value[0] === "string" &&
    typeof value[1] === "string"
  )
}

const isCachedArticleResponse = (value: unknown): value is CachedArticleResponseEntry => {
  if (value === null || typeof value !== "object") return false
  const candidate = value as Partial<CachedArticleResponseEntry>
  return (
    Number.isInteger(candidate.status) &&
    Number(candidate.status) >= 200 &&
    Number(candidate.status) <= 599 &&
    Array.isArray(candidate.headers) &&
    candidate.headers.every(isHeaderPair) &&
    typeof candidate.body === "string"
  )
}

export const normalizeCachedArticleResponseEntry = (
  value: unknown
): CachedArticleResponseEntry | null => {
  if (!isCachedArticleResponse(value)) return null

  return {
    status: value.status,
    headers: value.headers.map(([name, headerValue]): HeaderPair => [name, headerValue]),
    body: value.body
  }
}

export const copyCachedArticleResponseEntry = (
  entry: CachedArticleResponseEntry
): CachedArticleResponseEntry => {
  const copy: CachedArticleResponseEntry = {
    status: entry.status,
    headers: entry.headers.map(([name, value]): HeaderPair => [name, value]),
    body: entry.body
  }
  if (Buffer.isBuffer(entry.bodyBuffer)) {
    copy.bodyBuffer = Buffer.from(entry.bodyBuffer)
  }
  return copy
}

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/gu, "\\$&")

const extractSingleCspScriptNonce = (headers: HeaderPair[]) => {
  const cspHeaders = headers.filter(
    ([name]) => name.toLowerCase() === "content-security-policy"
  )
  if (cspHeaders.length !== 1) return null
  const policy = cspHeaders[0][1]
  const nonceMatches = [...policy.matchAll(/'nonce-([A-Za-z0-9+/_=-]+)'/gu)]
  if (nonceMatches.length !== 1) return null

  const directives = policy.split(";").map((directive) => directive.trim())
  const directiveName = (directive: string) => directive.split(/\s+/u)[0]
  if (
    directives.some((directive) =>
      ["script-src-elem", "script-src-attr"].includes(directiveName(directive))
    )
  ) {
    return null
  }
  const scriptDirectives = directives.filter(
    (directive) => directiveName(directive) === "script-src"
  )
  if (scriptDirectives.length !== 1) return null

  const scriptSources = scriptDirectives[0].split(/\s+/u)
  if (scriptSources.includes("'strict-dynamic'")) return null
  const nonce = nonceMatches[0][1]
  const nonceSource = `'nonce-${nonce}'`
  if (scriptSources.filter((token) => token === nonceSource).length !== 1) {
    return null
  }
  return nonce
}

// CSP hashes authorize exact script text after HTML input normalization. Hashing
// the cached inline scripts makes the response immutable; entries whose markup
// does not match the generated script shape keep nonce renewal instead.
export const replaceCspNonceWithScriptHashes = <
  T extends { headers: HeaderPair[]; body: string }
>(
  entry: T
): T | null => {
  const nonce = extractSingleCspScriptNonce(entry.headers)
  if (!nonce) return null

  const escapedNonce = escapeRegExp(nonce)
  const openingPattern = new RegExp(
    `<script(?:\\s+data-wikidot-request-info)?\\s+nonce="${escapedNonce}"\\s*>`,
    "gu"
  )
  const openings: { end: number }[] = []
  for (const match of entry.body.matchAll(openingPattern)) {
    openings.push({ end: match.index + match[0].length })
  }
  if (openings.length === 0) return null

  const hashes: string[] = []
  for (const opening of openings) {
    const closePattern = /<\/script\s*>/gu
    closePattern.lastIndex = opening.end
    const close = closePattern.exec(entry.body)
    if (!close) return null
    const scriptText = entry.body
      .slice(opening.end, close.index)
      .replace(/\r\n?/gu, "\n")
      .replace(/\0/gu, "\uFFFD")
    const hash = createHash("sha256").update(scriptText, "utf8").digest("base64")
    if (!hashes.includes(hash)) hashes.push(hash)
  }

  const replacement = hashes.map((hash) => `'sha256-${hash}'`).join(" ")
  const nonceSourcePattern = new RegExp(`'nonce-${escapedNonce}'`, "gu")
  let replacements = 0
  const headers = entry.headers.map(([name, value]): HeaderPair => {
    if (name.toLowerCase() !== "content-security-policy") return [name, value]
    return [
      name,
      value.replace(nonceSourcePattern, () => {
        replacements += 1
        return replacement
      })
    ]
  })
  if (replacements !== 1) return null
  return { ...entry, headers }
}

// SvelteKit writes a fresh base64 nonce into the CSP header and into each inline
// `nonce="..."` attribute of a dynamic response. A cached response must not replay
// its first nonce, so the nonce is renewed in both places when hash conversion
// cannot make the replay immutable.
const CSP_NONCE_DETECT = /'nonce-[A-Za-z0-9+/_=-]+'/u
const HTML_NONCE_DETECT = /\bnonce="[A-Za-z0-9+/_=-]+"/u
const CSP_NONCE_REPLACE = /'nonce-[A-Za-z0-9+/_=-]+'/gu
const HTML_NONCE_REPLACE = /\bnonce="[A-Za-z0-9+/_=-]+"/gu

export const containsCspNonceSource = (headers: HeaderPair[]): boolean => {
  return headers.some(
    ([name, value]) =>
      name.toLowerCase() === "content-security-policy" && CSP_NONCE_DETECT.test(value)
  )
}

export const containsCspNonce = (entry: {
  headers: HeaderPair[]
  body: string
}): boolean => {
  return (
    entry.headers.some(([, value]) => CSP_NONCE_DETECT.test(value)) ||
    HTML_NONCE_DETECT.test(entry.body)
  )
}

export const renewCspNonce = <T extends { headers: HeaderPair[]; body: string }>(
  entry: T,
  nonce: string
): T => {
  if (!containsCspNonce(entry)) return entry
  return {
    ...entry,
    headers: entry.headers.map(([name, value]): HeaderPair => [
      name,
      value.replace(CSP_NONCE_REPLACE, `'nonce-${nonce}'`)
    ]),
    body: entry.body.replace(HTML_NONCE_REPLACE, `nonce="${nonce}"`),
    bodyBuffer: undefined
  } as T
}
