import { client } from "$lib/server/deepwell"
import { pageView } from "$lib/server/deepwell/views"
import {
  getPreloadBackendLocales,
  getPreloadRequestLocales
} from "$lib/server/load/preload"
import { parseParallelCompareParams } from "$lib/translate-compare"
import type { PageServerLoad } from "./$types"

const SLUG_QUERY_KEYS = ["source_slug", "slug", "target_slug"] as const

type DiffPaneResult =
  { text: string; error?: undefined } | { error: string; text?: undefined }

export const load = (async ({ url, request, cookies }) => {
  const { sourceSite, sourceSlug, targetSite, targetSlug } = parseParallelCompareParams(
    url.searchParams
  )
  const params = { sourceSite, sourceSlug, targetSite, targetSlug }
  const query = url.search
  if (!SLUG_QUERY_KEYS.some((key) => url.searchParams.get(key)?.trim())) {
    return { params, query, source: null, target: null }
  }

  const locales = getPreloadBackendLocales(getPreloadRequestLocales(request))
  const token = cookies.get("wikijump_token")
  const siteLookups = new Map<string, Promise<{ site_id: number } | null>>()
  const paneReads = new Map<string, Promise<DiffPaneResult>>()

  function getSite(site: string): Promise<{ site_id: number } | null> {
    let pending = siteLookups.get(site)
    if (!pending) {
      pending = client.request("site_get", { site }) as Promise<{
        site_id: number
      } | null>
      siteLookups.set(site, pending)
    }
    return pending
  }

  function read(site: string, slug: string): Promise<DiffPaneResult> {
    const key = `${site}\0${slug}`
    let pending = paneReads.get(key)
    if (!pending) {
      pending = (async () => {
        try {
          const info = await getSite(site)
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
      })()
      paneReads.set(key, pending)
    }
    return pending
  }

  const [source, target] = await Promise.all([
    read(sourceSite, sourceSlug),
    read(targetSite, targetSlug)
  ])
  return { params, query, source, target }
}) satisfies PageServerLoad
