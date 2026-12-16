import { client } from "$lib/server/deepwell"
import { pageView } from "$lib/server/deepwell/views"
import {
  getPreloadBackendLocales,
  getPreloadRequestLocales
} from "$lib/server/load/preload"
import { parseParallelCompareParams } from "$lib/translate-compare"
import type { PageServerLoad } from "./$types"

export const load = (async ({ url, request, cookies }) => {
  const params = parseParallelCompareParams(url.searchParams)
  const locales = getPreloadBackendLocales(getPreloadRequestLocales(request))
  const token = cookies.get("wikijump_token")

  async function read(site: string, slug: string) {
    try {
      const info: { site_id: number } | null = await client.request("site_get", { site })
      if (!info) return { error: "Site not found." }
      const view = await pageView(
        info.site_id,
        locales,
        { slug, extra: undefined },
        token
      )
      if (view.type === "permissions") return { error: "Permission denied." }
      if (view.type !== "found") return { error: "Page not found." }
      return { text: view.data.wikitext }
    } catch {
      return { error: "Could not load wikitext. Try again." }
    }
  }

  const query = url.search
  if (
    !["source_slug", "slug", "target_slug"].some((key) =>
      url.searchParams.get(key)?.trim()
    )
  ) {
    return { params, query, source: null, target: null }
  }
  const [source, target] = await Promise.all([
    read(params.sourceSite, params.sourceSlug),
    read(params.targetSite, params.targetSlug)
  ])
  return { params, query, source, target }
}) satisfies PageServerLoad
