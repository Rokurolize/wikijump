export interface PageWikitextKey {
  siteId: number
  pageId: number
  revisionNumber: number
}

export type PageWikitextKeyString = `${number}:${number}:${number}`

export const pageWikitextKey = (key: PageWikitextKey): PageWikitextKeyString =>
  `${key.siteId}:${key.pageId}:${key.revisionNumber}`

export interface PageWikitextLoaderOptions {
  fetchRevision: (key: PageWikitextKey) => Promise<string>
  currentKey?: () => PageWikitextKeyString | undefined
}

export interface PageWikitextLoader {
  ensure(key: PageWikitextKey): Promise<string>
  cached(key: PageWikitextKey): string | undefined
  clear(): void
}

export const createPageWikitextLoader = ({
  fetchRevision,
  currentKey
}: PageWikitextLoaderOptions): PageWikitextLoader => {
  const cache = new Map<PageWikitextKeyString, string>()
  const inFlight = new Map<PageWikitextKeyString, Promise<string>>()

  const ensure = (key: PageWikitextKey): Promise<string> => {
    const cacheKey = pageWikitextKey(key)
    const cached = cache.get(cacheKey)
    if (cached !== undefined) return Promise.resolve(cached)
    const pending = inFlight.get(cacheKey)
    if (pending) return pending

    const request = fetchRevision(key).then(
      (source) => {
        inFlight.delete(cacheKey)
        if (currentKey?.() === undefined || currentKey() === cacheKey) {
          cache.set(cacheKey, source)
        }
        return source
      },
      (error: unknown) => {
        inFlight.delete(cacheKey)
        throw error
      }
    )
    inFlight.set(cacheKey, request)
    return request
  }

  return {
    ensure,
    cached: (key) => cache.get(pageWikitextKey(key)),
    clear: () => {
      cache.clear()
      inFlight.clear()
    }
  }
}
