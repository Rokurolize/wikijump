import {
  parseWikidotForumFeed,
  wikidotForumFeedHeaders,
  buildWikidotForumFeedXml
} from "$lib/server/forum-feed"
import { wikidotForumFeed } from "$lib/server/deepwell/forum"
import { isForumDisabledError } from "$lib/server/deepwell/public-error"
import { loadSiteInfo } from "$lib/server/load/site-info"

import type { RequestHandler } from "./$types"

export const GET: RequestHandler = async ({ request, params, cookies }) => {
  const target = parseWikidotForumFeed(params.feed)
  if (!target) return new Response("Not found", { status: 404 })

  const { siteId } = loadSiteInfo(request.headers)
  let output: Awaited<ReturnType<typeof wikidotForumFeed>>
  try {
    output = await wikidotForumFeed(
      siteId,
      target.kind,
      {
        siteId,
        sessionToken: cookies.get("wikijump_token")
      },
      {
        categoryId: target.categoryId,
        threadId: target.threadId
      }
    )
  } catch (error) {
    if (isForumDisabledError(error)) {
      return new Response("Forums are disabled on this site.", { status: 403 })
    }
    throw error
  }
  if (!output) return new Response("Not found", { status: 404 })

  return new Response(buildWikidotForumFeedXml(request.url, target.kind, output), {
    headers: wikidotForumFeedHeaders()
  })
}
