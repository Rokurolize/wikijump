import { createByteLimitedLru } from "./cache/article-response/local-lru.ts"

export const PREVIEW_IMAGE_CACHE_TTL_MS = 300_000
export const PREVIEW_IMAGE_CACHE_MAX_ENTRIES = 256
export const PREVIEW_IMAGE_CACHE_MAX_BYTES = 2 * 1024 * 1024

export interface PreviewImageCacheKeyInput {
  slug: string
  title: string
  siteName: string
  author: string | null
  rating: number | null
  tags: readonly string[]
  backgroundColor: string | null
  accentColor: string | null
  badgeLabel: string | null
}

export const previewImageCacheKey = (input: PreviewImageCacheKeyInput): string =>
  JSON.stringify([
    input.slug,
    input.title,
    input.siteName,
    input.author,
    input.rating,
    input.tags,
    input.backgroundColor,
    input.accentColor,
    input.badgeLabel
  ])

export const createPreviewImageCache = ({
  now = Date.now,
  ttlMs = PREVIEW_IMAGE_CACHE_TTL_MS,
  maxEntries = PREVIEW_IMAGE_CACHE_MAX_ENTRIES,
  maxBytes = PREVIEW_IMAGE_CACHE_MAX_BYTES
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
      entries.insert(key, body, Buffer.byteLength(key) + Buffer.byteLength(body))
    }
  }
}

export const previewImageCache = createPreviewImageCache()
