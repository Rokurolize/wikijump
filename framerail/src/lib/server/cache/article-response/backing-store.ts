import { promisify } from "node:util"
import zlib from "node:zlib"

import type { ArticleResponseCacheStore } from "./storage.ts"

const BROTLI_ENVELOPE_PREFIX = "wj-br1:"
const BACKING_INDEX_KEY = "framerail:article-response-backing-index:v1"
const BACKING_MAX_ENTRIES = 128
const BACKING_MAX_ENTRY_BYTES = 256 * 1024
const NO_EXPIRY_SCORE_OFFSET_MS = 10 * 365 * 24 * 60 * 60 * 1000
const brotliCompress = promisify(zlib.brotliCompress)
const brotliDecompress = promisify(zlib.brotliDecompress)

const CAPPED_SET_SCRIPT = `
local now = tonumber(ARGV[3])
local ttl = tonumber(ARGV[1])
local max_entries = tonumber(ARGV[4])
redis.call('ZREMRANGEBYSCORE', KEYS[2], '-inf', now)
if ttl > 0 then
  redis.call('SETEX', KEYS[1], ttl, ARGV[2])
else
  redis.call('SET', KEYS[1], ARGV[2])
end
local expiry = now + ttl * 1000
if ttl <= 0 then
  expiry = now + ${NO_EXPIRY_SCORE_OFFSET_MS}
end
redis.call('ZADD', KEYS[2], expiry, KEYS[1])
local excess = redis.call('ZCARD', KEYS[2]) - max_entries
if excess > 0 then
  local victims = redis.call('ZRANGE', KEYS[2], 0, excess - 1)
  for _, victim in ipairs(victims) do
    redis.call('DEL', victim)
    redis.call('ZREM', KEYS[2], victim)
  end
end
return 1
`

export interface ArticleResponseBackingStore extends ArticleResponseCacheStore {
  pttl?: (key: string) => Promise<unknown>
  command?: (parts: (string | number)[]) => Promise<unknown>
  connect?: () => Promise<unknown>
}

const remainingTtlSeconds = async (store: ArticleResponseBackingStore, key: string) => {
  if (!store.pttl) return undefined
  try {
    const ttlMs = Number(await store.pttl(key))
    if (!Number.isFinite(ttlMs) || ttlMs < 0) return undefined
    return Math.max(ttlMs / 1000, 0.001)
  } catch {
    return undefined
  }
}

export const createCompressedArticleResponseBackingStore = (
  store: ArticleResponseBackingStore,
  {
    keyPrefix = "",
    maxEntries = BACKING_MAX_ENTRIES,
    maxEntryBytes = BACKING_MAX_ENTRY_BYTES,
    indexKey = BACKING_INDEX_KEY,
    now = () => Date.now()
  }: {
    keyPrefix?: string
    maxEntries?: number
    maxEntryBytes?: number
    indexKey?: string
    now?: () => number
  } = {}
): ArticleResponseBackingStore => ({
  async get(key: string) {
    const value = await store.get(`${keyPrefix}${key}`)
    if (typeof value !== "string") return value
    if (!value.startsWith(BROTLI_ENVELOPE_PREFIX)) return value

    try {
      const compressed = Buffer.from(
        value.slice(BROTLI_ENVELOPE_PREFIX.length),
        "base64url"
      )
      return (await brotliDecompress(compressed)).toString("utf8")
    } catch {
      return null
    }
  },

  async set(key: string, value: string, ttlSeconds?: number) {
    try {
      const compressed = await brotliCompress(Buffer.from(value, "utf8"), {
        params: {
          [zlib.constants.BROTLI_PARAM_MODE]: zlib.constants.BROTLI_MODE_TEXT,
          [zlib.constants.BROTLI_PARAM_QUALITY]: 1,
          [zlib.constants.BROTLI_PARAM_SIZE_HINT]: Buffer.byteLength(value, "utf8")
        }
      })
      const envelope = `${BROTLI_ENVELOPE_PREFIX}${compressed.toString("base64url")}`
      if (Buffer.byteLength(envelope, "utf8") > maxEntryBytes) return false
      const backingKey = `${keyPrefix}${key}`
      const backingTtlSeconds =
        Number.isInteger(ttlSeconds) && Number(ttlSeconds) > 0 ? Number(ttlSeconds) : 0
      if (store.command && Number.isInteger(maxEntries) && maxEntries > 0) {
        await store.command([
          "EVAL",
          CAPPED_SET_SCRIPT,
          2,
          backingKey,
          indexKey,
          backingTtlSeconds,
          envelope,
          now(),
          maxEntries
        ])
        return true
      }
      return await store.set(backingKey, envelope, ttlSeconds)
    } catch {
      return false
    }
  },

  pttl: store.pttl ? (key: string) => store.pttl!(`${keyPrefix}${key}`) : undefined,

  reset: store.reset ? () => store.reset!() : undefined
})

export const createLayeredArticleResponseCacheStore = ({
  memoryStore,
  backingStore
}: {
  memoryStore: ArticleResponseCacheStore
  backingStore: ArticleResponseBackingStore | null
}): ArticleResponseCacheStore => ({
  async get(key: string) {
    const memoryValue = await memoryStore.get(key)
    if (memoryValue !== null && memoryValue !== undefined) return memoryValue
    if (!backingStore) return null

    let backingValue
    try {
      backingValue = await backingStore.get(key)
    } catch {
      return null
    }
    if (backingValue === null || backingValue === undefined) return null
    if (typeof backingValue !== "string") return backingValue

    const ttlSeconds = await remainingTtlSeconds(backingStore, key)
    try {
      await memoryStore.set(key, backingValue, ttlSeconds)
    } catch {}
    return backingValue
  },

  async set(key: string, value: string, ttlSeconds?: number) {
    const writes = await Promise.allSettled([
      memoryStore.set(key, value, ttlSeconds),
      backingStore?.set(key, value, ttlSeconds) ?? Promise.resolve(false)
    ])
    return writes.some((write) => write.status === "fulfilled" && write.value !== false)
  },

  reset() {
    memoryStore.reset?.()
    backingStore?.reset?.()
  }
})
