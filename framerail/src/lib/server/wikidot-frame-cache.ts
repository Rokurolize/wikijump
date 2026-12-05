import { createByteLimitedLru } from "./cache/article-response/local-lru.ts"

export const WIKIDOT_FRAME_CACHE_CONTROL =
  "public, max-age=300, stale-while-revalidate=600"

export const WIKIDOT_FRAME_CACHE_TTL_SECONDS = 300

const DEFAULT_MAX_ENTRIES = 512
const DEFAULT_MAX_BYTES = 8 * 1024 * 1024

export const wikidotInterwikiFrameCacheKey = ({
  community,
  lang,
  pagename,
  preventWikidotBaseStyle
}: {
  community: string
  lang: string
  pagename: string
  preventWikidotBaseStyle: boolean
}): string =>
  JSON.stringify([
    "interwiki",
    community,
    lang,
    pagename,
    preventWikidotBaseStyle ? "1" : "0"
  ])

export const WIKIDOT_STYLE_FRAME_CACHE_KEY = JSON.stringify(["style"])

export const createWikidotFrameCache = ({
  now = Date.now,
  ttlMs = WIKIDOT_FRAME_CACHE_TTL_SECONDS * 1000,
  maxEntries = DEFAULT_MAX_ENTRIES,
  maxBytes = DEFAULT_MAX_BYTES
}: {
  now?: () => number
  ttlMs?: number
  maxEntries?: number
  maxBytes?: number
} = {}) => {
  const entries = createByteLimitedLru<string>({ now, ttlMs, maxEntries, maxBytes })

  return {
    get(key: string) {
      return entries.get(key)
    },
    set(key: string, body: string) {
      entries.insert(key, body, Buffer.byteLength(body))
    },
    clear() {
      entries.clear()
    },
    size() {
      return entries.size()
    }
  }
}

export const wikidotFrameCache = createWikidotFrameCache()
