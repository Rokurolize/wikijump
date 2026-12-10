import { error } from "@sveltejs/kit"
import { pagePreviewHtmlView } from "$lib/server/deepwell/page"
import { loadSiteInfo } from "$lib/server/load/site-info"

import type { RequestHandler } from "./$types"

export const GET: RequestHandler = async ({ params, request, cookies }) => {
  const slug = params.slug?.trim()
  if (!slug) {
    throw error(400, "Invalid page slug")
  }

  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")

  try {
    const preview = await pagePreviewHtmlView(siteId, slug, {
      siteId,
      page: { slug },
      sessionToken
    })
    return new Response(preview.preview_html, {
      status: 200,
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": sessionToken ? "private, max-age=60" : "public, max-age=60",
        "X-Wikijump-Preview-Explicit": preview.has_explicit_preview ? "1" : "0"
      }
    })
  } catch (err) {
    const code = (err as { code?: number })?.code
    if (code === 403 || code === 2002) {
      throw error(403, "Forbidden")
    }
    throw error(404, "Page not found")
  }
}
