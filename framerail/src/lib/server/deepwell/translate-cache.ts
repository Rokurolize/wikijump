import type { TranslateKeys, TranslatedKeys } from "$lib/types"

export interface TranslationCacheOptions {
  maxEntries?: number
  maxBytes?: number
  ttlMs?: number
  now?: () => number
}

interface TranslationCacheEntry {
  value: TranslatedKeys
  bytes: number
  expiresAt: number
}

const DEFAULT_MAX_ENTRIES = 128
const DEFAULT_MAX_BYTES = 1024 * 1024
const DEFAULT_TTL_MS = 5 * 60 * 1000

const stableValue = (value: unknown): string => {
  if (value === null || typeof value !== "object") return JSON.stringify(value)
  if (Array.isArray(value)) return `[${value.map(stableValue).join(",")}]`
  const entries = Object.entries(value as Record<string, unknown>)
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([key, entry]) => `${JSON.stringify(key)}:${stableValue(entry)}`)
  return `{${entries.join(",")}}`
}

export const translationCacheKey = (
  locales: readonly string[],
  keys: TranslateKeys,
  stripKeys: readonly string[],
  group = "default"
): string =>
  stableValue({
    group,
    locales: [...locales],
    keys,
    stripKeys: [...stripKeys]
  })

export const staticTranslationKeys = (keys: TranslateKeys): TranslateKeys => {
  const staticKeys: TranslateKeys = {}
  for (const [key, value] of Object.entries(keys)) {
    if (value && Object.keys(value).length === 0) {
      staticKeys[key as keyof TranslateKeys] = value
    }
  }
  return staticKeys
}

export const dynamicTranslationKeys = (keys: TranslateKeys): TranslateKeys => {
  const dynamicKeys: TranslateKeys = {}
  for (const [key, value] of Object.entries(keys)) {
    if (value && Object.keys(value).length > 0) {
      dynamicKeys[key as keyof TranslateKeys] = value
    }
  }
  return dynamicKeys
}

export function createTranslationCache(options: TranslationCacheOptions = {}) {
  const maxEntries = Math.max(1, options.maxEntries ?? DEFAULT_MAX_ENTRIES)
  const maxBytes = Math.max(1, options.maxBytes ?? DEFAULT_MAX_BYTES)
  const ttlMs = Math.max(1, options.ttlMs ?? DEFAULT_TTL_MS)
  const now = options.now ?? Date.now
  const entries = new Map<string, TranslationCacheEntry>()
  let bytes = 0

  const remove = (key: string) => {
    const entry = entries.get(key)
    if (!entry) return
    bytes -= entry.bytes
    entries.delete(key)
  }

  const trim = () => {
    while (entries.size > maxEntries || bytes > maxBytes) {
      const oldest = entries.keys().next().value as string
      remove(oldest)
    }
  }

  return {
    get(key: string): TranslatedKeys | undefined {
      const entry = entries.get(key)
      if (!entry) return undefined
      if (entry.expiresAt <= now()) {
        remove(key)
        return undefined
      }
      entries.delete(key)
      entries.set(key, entry)
      return entry.value
    },
    set(key: string, value: TranslatedKeys): boolean {
      const encoded = new TextEncoder().encode(JSON.stringify(value)).byteLength
      if (encoded > maxBytes) return false
      remove(key)
      entries.set(key, { value, bytes: encoded, expiresAt: now() + ttlMs })
      bytes += encoded
      trim()
      return entries.has(key)
    },
    clear() {
      entries.clear()
      bytes = 0
    },
    stats() {
      return { entries: entries.size, bytes }
    }
  }
}
