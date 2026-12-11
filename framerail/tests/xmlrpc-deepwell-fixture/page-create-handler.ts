import type { FixtureRpcRequest } from "./context.ts"
import { fixtureState, hasExactKeys, requestContextHeaders } from "./context.ts"
import { pages } from "./data.ts"
import {
  canBypassFilters,
  pageFilterMatches,
  recordContentFlagReview,
  recordFilterAudit
} from "./filter-match.ts"
import { sendRpcError } from "./response.ts"

const PAGE_CREATE_SESSION_TOKENS = [
  "fixture-session-token",
  "fixture-platform-session-token",
  "fixture-authenticated-session-token"
]

export const handlePageCreateRpc = ({
  rpcRequest,
  request,
  response
}: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
  response: import("node:http").ServerResponse
}) => {
  const pageEditKeys = [
    "alt_title",
    "bypass_filter",
    "ip_address",
    "layout",
    "revision_comments",
    "site_id",
    "slug",
    "tags",
    "title",
    "user_id",
    "wikitext"
  ]
  const xmlRpcKeys = pageEditKeys.filter((key) => key !== "tags")
  if (
    rpcRequest.method !== "page_create" ||
    (!hasExactKeys(rpcRequest.params, pageEditKeys) &&
      !hasExactKeys(rpcRequest.params, xmlRpcKeys)) ||
    rpcRequest.params.site_id !== 6000005 ||
    !PAGE_CREATE_SESSION_TOKENS.includes(
      request.headers["x-deepwell-session-token"] as string
    ) ||
    request.headers["x-deepwell-site-id"] !== "6000005" ||
    typeof rpcRequest.params.slug !== "string" ||
    (rpcRequest.params.tags !== undefined && !Array.isArray(rpcRequest.params.tags))
  ) {
    return undefined
  }

  const sessionToken = request.headers["x-deepwell-session-token"]
  if (rpcRequest.params.bypass_filter === true && !canBypassFilters(sessionToken)) {
    sendRpcError(response, rpcRequest.id, 3106, "Permission denied")
    return { responded: true }
  }
  const filterMatches = pageFilterMatches([
    rpcRequest.params.title,
    rpcRequest.params.alt_title,
    rpcRequest.params.wikitext
  ])
  const blockMatches = filterMatches.filter(
    (filter) => (filter.severity ?? "block") === "block"
  )
  const flagMatches = filterMatches.filter((filter) => filter.severity === "flag")
  if (blockMatches.length > 0 && rpcRequest.params.bypass_filter !== true) {
    recordFilterAudit("filter.violation", sessionToken, blockMatches, "title")
    sendRpcError(
      response,
      rpcRequest.id,
      5100,
      "The request violates a configured content filter"
    )
    return { responded: true }
  }
  if (blockMatches.length > 0) {
    recordFilterAudit("filter.override", sessionToken, blockMatches, "title")
  }

  const { counters, pageWriteRequests } = fixtureState
  pageWriteRequests.pageCreate.push({
    headers: requestContextHeaders(request),
    params: rpcRequest.params
  })
  const requestedSlug = rpcRequest.params.slug
  const slug =
    requestedSlug === "autonumber-requested"
      ? "104"
      : requestedSlug === "data-form-create-flow:example"
        ? "data-form-create-flow:104"
        : requestedSlug
  const revisionId = counters.nextRevisionId++
  pages[slug] = {
    page_id: counters.nextPageId++,
    revision_id: revisionId,
    page_created_at: "2026-06-29T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-06-29T00:00:00Z",
    revision_user_id: rpcRequest.params.user_id,
    creator_user_id: rpcRequest.params.user_id,
    title: rpcRequest.params.title,
    slug,
    tags: rpcRequest.params.tags ?? [],
    rating: 0,
    wikitext: rpcRequest.params.wikitext,
    compiled_body_html: `<p>${rpcRequest.params.wikitext}</p>`
  }
  const contentFlags =
    rpcRequest.params.bypass_filter === true
      ? []
      : recordContentFlagReview(
          flagMatches,
          "page",
          String(pages[slug].page_id),
          String(rpcRequest.params.wikitext ?? "")
        )
  if (flagMatches.length > 0) {
    recordFilterAudit("filter.flag", sessionToken, flagMatches, "wikitext")
  }
  return {
    result: {
      page_id: pages[slug].page_id,
      revision_id: revisionId,
      slug,
      content_flags: contentFlags
    }
  }
}
