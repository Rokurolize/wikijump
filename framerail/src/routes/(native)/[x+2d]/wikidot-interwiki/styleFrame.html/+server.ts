import type { RequestHandler } from "./$types"
import { buildWikidotStyleFrameHtml } from "$lib/wikidot/wikidot-styleframe"
import {
  WIKIDOT_FRAME_CACHE_CONTROL,
  WIKIDOT_STYLE_FRAME_CACHE_KEY,
  wikidotFrameCache
} from "$lib/server/wikidot-frame-cache"

const FRAME_HEADERS = {
  "content-type": "text/html; charset=utf-8",
  "cache-control": WIKIDOT_FRAME_CACHE_CONTROL
}

const styleFrameBody = () => {
  const cached = wikidotFrameCache.get(WIKIDOT_STYLE_FRAME_CACHE_KEY)
  if (cached !== null) return cached

  const body = buildWikidotStyleFrameHtml()
  wikidotFrameCache.set(WIKIDOT_STYLE_FRAME_CACHE_KEY, body)
  return body
}

export const GET: RequestHandler = () =>
  new Response(styleFrameBody(), { headers: FRAME_HEADERS })

export const HEAD: RequestHandler = () => new Response(null, { headers: FRAME_HEADERS })
