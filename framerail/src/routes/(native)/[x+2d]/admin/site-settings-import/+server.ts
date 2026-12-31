import {
  isInvalidSessionTokenError,
  isNotAuthenticatedError,
  isPermissionDeniedError,
  isRateLimitedError
} from "$lib/server/deepwell/public-error"
import { siteSettingsImport } from "$lib/server/deepwell/site-settings-transfer"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { getRequestContext } from "$lib/server/request-context"

import type { RequestHandler } from "./$types"

const refusal = (status: 401 | 403 | 429, message: string) =>
  Response.json({ error: message }, { status, headers: { "cache-control": "no-store" } })

export const POST: RequestHandler = async ({ request, locals, getClientAddress }) => {
  const { siteId } = loadSiteInfo(request.headers)
  const storedContext = getRequestContext(locals)

  let formData: FormData
  try {
    formData = await request.formData()
  } catch {
    return Response.json(
      { error: "Invalid multipart form data" },
      { status: 400, headers: { "cache-control": "no-store" } }
    )
  }

  const documentEntry = formData.get("document")
  if (!(documentEntry instanceof File)) {
    return Response.json(
      { error: "Missing settings document" },
      { status: 400, headers: { "cache-control": "no-store" } }
    )
  }

  const categories: string[] = []
  for (const value of formData.getAll("category")) {
    if (typeof value === "string" && value.length > 0) categories.push(value)
  }

  try {
    const bytes = Buffer.from(await documentEntry.arrayBuffer())
    const result = await siteSettingsImport(
      siteId,
      bytes,
      categories.length > 0 ? categories : undefined,
      getClientAddress(),
      {
        ...(storedContext ?? {}),
        siteId
      }
    )

    return Response.json(
      {
        snapshot: result.snapshot.toString("base64"),
        applied_categories: result.applied_categories,
        failed_category: result.failed_category ?? null,
        failed_field: result.failed_field ?? null,
        error: result.error ?? null
      },
      { headers: { "cache-control": "no-store" } }
    )
  } catch (error) {
    if (isNotAuthenticatedError(error) || isInvalidSessionTokenError(error)) {
      return refusal(401, "Authentication required")
    }
    if (isPermissionDeniedError(error)) return refusal(403, "Permission denied")
    if (isRateLimitedError(error)) return refusal(429, "Too many requests")
    throw error
  }
}
