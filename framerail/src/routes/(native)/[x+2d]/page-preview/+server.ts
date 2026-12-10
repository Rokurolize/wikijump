import { json } from "@sveltejs/kit"
import { extractPagePreviewSummary, normalizePreviewSlugParam } from "$lib/page-preview"
import { pageView } from "$lib/server/deepwell/views"
import {
  getPreloadBackendLocales,
  getPreloadRequestLocales
} from "$lib/server/load/preload"
import { loadSiteInfo } from "$lib/server/load/site-info"

import type { RequestHandler } from "./$types"

export const GET: RequestHandler = async ({ url, request, cookies }) => {
  const slug = normalizePreviewSlugParam(url.searchParams.get("slug"))
  if (!slug) {
    return json({ error: "Invalid page slug" }, { status: 400 })
  }

  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  const locales = getPreloadBackendLocales(getPreloadRequestLocales(request))

  const result = await pageView(siteId, locales, { slug, extra: undefined }, sessionToken)

  if (result.type === "permissions") {
    return json({ error: "Forbidden" }, { status: 403 })
  }
  if (result.type !== "found") {
    return json({ error: "Not found" }, { status: 404 })
  }

  const summary = extractPagePreviewSummary({
    slug: result.data.page.slug,
    title: result.data.page_revision.title ?? result.data.page.slug,
    compiledBodyHtml: result.data.compiled_body_html
  })

  return json(summary, {
    headers: {
      "Cache-Control": sessionToken ? "private, max-age=60" : "public, max-age=60"
    }
  })
}
