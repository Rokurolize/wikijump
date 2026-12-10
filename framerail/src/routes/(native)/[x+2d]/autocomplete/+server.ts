import type { AutocompleteKind } from "$lib/autocomplete"
import { autocompleteQuery } from "$lib/server/deepwell/autocomplete"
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

export const GET: RequestHandler = async ({ request, cookies, url }) => {
  const rawKind = (url.searchParams.get("kind") ?? "pages").trim().toLowerCase()
  const kind: AutocompleteKind = VALID_KINDS.has(rawKind as AutocompleteKind)
    ? (rawKind as AutocompleteKind)
    : "pages"
  const query = (url.searchParams.get("q") ?? "").trim()
  const rawLimit = Number.parseInt(url.searchParams.get("limit") ?? "10", 10)
  const limit = Number.isFinite(rawLimit) ? Math.max(1, Math.min(50, rawLimit)) : 10

  if (!query) {
    return json({ query, kind, suggestions: [] })
  }

  const { siteId } = loadSiteInfo(request.headers)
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

  return json(result)
}
