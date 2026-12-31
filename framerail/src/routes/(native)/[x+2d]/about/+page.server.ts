import { client } from "$lib/server/deepwell"
import { loadInfo } from "$lib/server/load/info"

const ABOUT_INFO_CACHE_TTL_MS = 60_000
const ABOUT_INFO_CACHE_MAX_ENTRIES = 32

type AboutInfoData = Awaited<ReturnType<typeof loadInfo>>

const cache = new Map<string, { data: AboutInfoData; expiresAt: number }>()
let cacheRequest: unknown = Reflect.get(client, "request")

const syncCacheToTransport = () => {
  const request: unknown = Reflect.get(client, "request")
  if (request === cacheRequest) return
  cache.clear()
  cacheRequest = request
}

export async function load({ parent }) {
  syncCacheToTransport()
  const parentData = await parent()
  const key = parentData.locales.join(",")
  const now = Date.now()
  const cached = cache.get(key)
  if (cached && cached.expiresAt > now) {
    return cached.data
  }

  const data = await loadInfo(() => Promise.resolve(parentData))
  cache.delete(key)
  if (cache.size >= ABOUT_INFO_CACHE_MAX_ENTRIES) {
    const oldestKey = cache.keys().next().value
    if (oldestKey !== undefined) cache.delete(oldestKey)
  }
  cache.set(key, { data, expiresAt: now + ABOUT_INFO_CACHE_TTL_MS })
  return data
}
