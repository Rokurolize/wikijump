import type { AutocompleteKind, AutocompleteResponse } from "$lib/autocomplete"
import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export async function autocompleteQuery(
  input: {
    siteId: number
    kind: AutocompleteKind
    query: string
    limit?: number
  },
  requestContext: RequestContext = {}
): Promise<AutocompleteResponse> {
  return client.request(
    "autocomplete_query",
    {
      site_id: input.siteId,
      kind: input.kind,
      query: input.query,
      limit: input.limit ?? 10
    },
    requestContext
  )
}
