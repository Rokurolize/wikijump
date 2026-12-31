import {
  isInvalidSessionTokenError,
  isNotAuthenticatedError,
  isPermissionDeniedError,
  isRateLimitedError
} from "$lib/server/deepwell/public-error"
import { siteSettingsExport } from "$lib/server/deepwell/site-settings-transfer"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { getRequestContext } from "$lib/server/request-context"

import type { RequestHandler } from "./$types"

const exportFilename = (siteId: number, siteSlug: string) => {
  const slug = siteSlug
    .toLowerCase()
    .replace(/[^a-z0-9-]+/gu, "-")
    .replace(/^-+|-+$/gu, "")
  return `${slug || `site-${siteId}`}-settings.toml`
}

const refusal = (status: 401 | 403 | 429, message: string) =>
  new Response(`${message}\n`, {
    status,
    headers: { "cache-control": "no-store" }
  })

export const GET: RequestHandler = async ({ request, locals, getClientAddress, url }) => {
  const { siteId, siteSlug } = loadSiteInfo(request.headers)
  const storedContext = getRequestContext(locals)
  const categories: string[] = []
  for (const value of url.searchParams.getAll("category")) {
    if (value.length > 0) categories.push(value)
  }

  try {
    const result = await siteSettingsExport(
      siteId,
      categories.length > 0 ? categories : undefined,
      getClientAddress(),
      {
        ...(storedContext ?? {}),
        siteId
      }
    )
    const filename = exportFilename(siteId, siteSlug)
    return new Response(result.document, {
      headers: {
        "cache-control": "no-store",
        "content-disposition": `attachment; filename="${filename}"`,
        "content-length": result.document.length.toString(),
        "content-type": "application/toml; charset=utf-8"
      }
    })
  } catch (error) {
    if (isNotAuthenticatedError(error) || isInvalidSessionTokenError(error)) {
      return refusal(401, "Authentication required")
    }
    if (isPermissionDeniedError(error)) return refusal(403, "Permission denied")
    if (isRateLimitedError(error)) return refusal(429, "Too many requests")
    throw error
  }
}
