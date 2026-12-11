import { pagePreviewHtmlView } from "$lib/server/deepwell/page"
import {
  isInvalidSessionTokenError,
  isNotAuthenticatedError,
  isPageNotFoundError,
  isPermissionDeniedError,
  isRateLimitedError,
  isSiteNotFoundError
} from "$lib/server/deepwell/public-error"
import { loadSiteInfo } from "$lib/server/load/site-info"

import type { RequestHandler } from "./$types"

const errorResponse = (status: number, message: string) =>
  new Response(`${message}\n`, {
    status,
    headers: { "cache-control": "no-store" }
  })

export const GET: RequestHandler = async ({ params, request, cookies }) => {
  const slug = params.slug?.trim()
  if (!slug) {
    return errorResponse(400, "Invalid page slug")
  }

  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")

  try {
    const preview = await pagePreviewHtmlView(siteId, slug, {
      siteId,
      page: slug,
      sessionToken
    })
    return new Response(preview.preview_html, {
      status: 200,
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": sessionToken ? "private, max-age=60" : "public, max-age=60",
        "Vary": "Cookie",
        "X-Wikijump-Preview-Explicit": preview.has_explicit_preview ? "1" : "0"
      }
    })
  } catch (err) {
    if (isNotAuthenticatedError(err) || isInvalidSessionTokenError(err)) {
      return errorResponse(401, "Authentication required")
    }
    if (isPermissionDeniedError(err)) {
      return errorResponse(403, "Forbidden")
    }
    if (isRateLimitedError(err)) {
      return errorResponse(429, "Too many requests")
    }
    if (isPageNotFoundError(err) || isSiteNotFoundError(err)) {
      return errorResponse(404, "Page not found")
    }
    throw err
  }
}
