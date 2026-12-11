import type { AutocompleteKind } from "$lib/autocomplete"
import { autocompleteQuery } from "$lib/server/deepwell/autocomplete"
import {
  isInvalidSessionTokenError,
  isNotAuthenticatedError,
  isPermissionDeniedError,
  isRateLimitedError
} from "$lib/server/deepwell/public-error"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { json } from "@sveltejs/kit"

import type { RequestHandler } from "./$types"

const VALID_KINDS = new Set<AutocompleteKind>([
  "pages",
  "users",
  "members",
  "tags",
  "categories"
])

const NO_STORE_HEADERS = { "cache-control": "no-store" }

export const GET: RequestHandler = async ({ request, cookies, url }) => {
  const rawKind = (url.searchParams.get("kind") ?? "pages").trim().toLowerCase()
  const kind: AutocompleteKind = VALID_KINDS.has(rawKind as AutocompleteKind)
    ? (rawKind as AutocompleteKind)
    : "pages"
  const query = (url.searchParams.get("q") ?? "").trim()
  const rawLimit = Number.parseInt(url.searchParams.get("limit") ?? "10", 10)
  const limit = Number.isFinite(rawLimit) ? Math.max(1, Math.min(50, rawLimit)) : 10

  if (!query) {
    return json({ query, kind, suggestions: [] }, { headers: NO_STORE_HEADERS })
  }

  const { siteId } = loadSiteInfo(request.headers)
  try {
    const result = await autocompleteQuery(
      {
        siteId,
        kind,
        query,
        limit
      },
      {
        siteId,
        sessionToken: cookies.get("wikijump_token")
      }
    )

    return json(result, { headers: NO_STORE_HEADERS })
  } catch (error) {
    if (isNotAuthenticatedError(error) || isInvalidSessionTokenError(error)) {
      return json(
        { error: "not_authenticated" },
        { status: 401, headers: NO_STORE_HEADERS }
      )
    }
    if (isPermissionDeniedError(error)) {
      return json(
        { error: "permission_denied" },
        { status: 403, headers: NO_STORE_HEADERS }
      )
    }
    if (isRateLimitedError(error)) {
      return json({ error: "rate_limited" }, { status: 429, headers: NO_STORE_HEADERS })
    }
    throw error
  }
}
