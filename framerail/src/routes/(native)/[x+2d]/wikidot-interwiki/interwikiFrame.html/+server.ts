import {
  buildWikidotInterwikiFrameHtml,
  buildWikidotInterwikiSourceUrl,
  fetchCromInterwikiPage
} from "$lib/wikidot/wikidot-interwiki"
import {
  WIKIDOT_FRAME_CACHE_CONTROL,
  wikidotFrameCache,
  wikidotInterwikiFrameCacheKey
} from "$lib/server/wikidot-frame-cache"
import type { RequestHandler } from "./$types"

const FRAME_HEADERS = {
  "content-type": "text/html; charset=utf-8",
  "cache-control": WIKIDOT_FRAME_CACHE_CONTROL
}

const inFlightFrameRenders = new Map<string, Promise<string>>()

export const GET: RequestHandler = async ({ url, fetch }) => {
  const lang = url.searchParams.get("lang") ?? ""
  const community = url.searchParams.get("community") ?? ""
  const pagename = url.searchParams.get("pagename") ?? ""
  const preventWikidotBaseStyle =
    url.searchParams.getAll("preventWikidotBaseStyle").at(-1) === "true"
  const cacheKey = wikidotInterwikiFrameCacheKey({
    community,
    lang,
    pagename,
    preventWikidotBaseStyle
  })
  const cached = wikidotFrameCache.get(cacheKey)
  if (cached !== null) return new Response(cached, { headers: FRAME_HEADERS })

  let pending = inFlightFrameRenders.get(cacheKey)
  if (!pending) {
    pending = (async () => {
      const sourceUrl = buildWikidotInterwikiSourceUrl({
        community,
        lang,
        sourcePath: pagename
      })
      const page = sourceUrl ? await fetchCromInterwikiPage(fetch, sourceUrl) : null
      const body = buildWikidotInterwikiFrameHtml({
        community,
        lang,
        pagename,
        page,
        preventWikidotBaseStyle
      })
      if (page !== null || sourceUrl === null) wikidotFrameCache.set(cacheKey, body)
      return body
    })().finally(() => {
      inFlightFrameRenders.delete(cacheKey)
    })
    inFlightFrameRenders.set(cacheKey, pending)
  }

  return new Response(await pending, { headers: FRAME_HEADERS })
}

export const HEAD: RequestHandler = () => new Response(null, { headers: FRAME_HEADERS })
