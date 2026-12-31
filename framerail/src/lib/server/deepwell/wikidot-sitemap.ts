import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export interface WikidotSitemapEntry {
  slug: string
  last_modified: string
}

export interface WikidotSitemapOutput {
  entries: WikidotSitemapEntry[]
  shard_count: number | null
}

export async function wikidotSitemap(
  siteId: number,
  shard: number,
  requestContext: RequestContext = {}
): Promise<WikidotSitemapOutput | null> {
  return client.request(
    "wikidot_sitemap",
    {
      site_id: siteId,
      shard
    },
    requestContext
  )
}
