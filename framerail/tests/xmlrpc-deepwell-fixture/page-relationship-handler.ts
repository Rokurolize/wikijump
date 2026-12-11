import type { FixtureRpcRequest } from "./context.ts"
import { fixtureState, hasExactKeys, isFixtureSiteId } from "./context.ts"
import {
  backlinksByPage,
  forumPostsByPage,
  pages,
  parentBySlug,
  privateChildSlugs,
  watchersByPageId
} from "./data.ts"

export const handlePageRelationshipRpc = ({
  rpcRequest,
  request
}: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
}) => {
  const { pageReadRequests } = fixtureState
  let result: unknown

  if (
    rpcRequest.method === "parent_get_direct_metadata" &&
    hasExactKeys(rpcRequest.params, ["page", "site_id"]) &&
    rpcRequest.params.site_id === 6000005 &&
    typeof rpcRequest.params.page === "string" &&
    request.headers["x-deepwell-session-token"] === "fixture-session-token"
  ) {
    pageReadRequests.parentDirectMetadata.push({
      headers: {
        sessionToken: request.headers["x-deepwell-session-token"]
      },
      params: rpcRequest.params
    })
    const parentReference = parentBySlug[rpcRequest.params.page]
    if (typeof parentReference !== "string" || parentReference === "private-page") {
      result = null
    } else {
      const parent = pages[parentReference]
      result = parent ? { slug: parent.slug, title: parent.title } : null
    }
  } else if (
    rpcRequest.method === "parent_relationships_get" &&
    hasExactKeys(rpcRequest.params, ["page", "relationship_type", "site_id"]) &&
    rpcRequest.params.site_id === 6000005 &&
    typeof rpcRequest.params.page === "string" &&
    rpcRequest.params.relationship_type === "parents"
  ) {
    pageReadRequests.parentRelationshipsGet.push(rpcRequest.params)
    const parentReference = parentBySlug[rpcRequest.params.page]
    const parentSlugs = Array.isArray(parentReference)
      ? parentReference
      : parentReference
        ? [parentReference]
        : []
    const child = pages[rpcRequest.params.page]
    result = child
      ? parentSlugs.flatMap((parentSlug) => {
          const parent = pages[parentSlug]
          return parent
            ? [{ child_page_id: child.page_id, parent_page_id: parent.page_id }]
            : []
        })
      : []
  } else if (
    rpcRequest.method === "child_get_all" &&
    hasExactKeys(rpcRequest.params, ["page", "site_id"]) &&
    rpcRequest.params.site_id === 6000005 &&
    (typeof rpcRequest.params.page === "string" ||
      Number.isSafeInteger(rpcRequest.params.page))
  ) {
    const parentPage =
      typeof rpcRequest.params.page === "number"
        ? Object.values(pages).find((page) => page.page_id === rpcRequest.params.page)
        : pages[rpcRequest.params.page]
    const authenticated =
      request.headers["x-deepwell-session-token"] === "fixture-session-token"
    pageReadRequests.childGetAll.push({
      params: rpcRequest.params,
      authenticated
    })
    result =
      parentPage && (authenticated || parentPage.slug !== "private-page")
        ? Object.entries(parentBySlug)
            .filter(([, parent]) =>
              Array.isArray(parent)
                ? parent.includes(parentPage.slug)
                : parent === parentPage.slug
            )
            .filter(([slug]) => authenticated || !privateChildSlugs.has(slug))
            .map(([slug]) => pages[slug])
            .filter((page) => page !== undefined)
            .map((page) => ({
              slug: page.slug,
              title: page.title,
              page_id: page.page_id
            }))
        : []
  } else if (
    rpcRequest.method === "parent_trace" &&
    hasExactKeys(rpcRequest.params, ["page", "site_id"]) &&
    rpcRequest.params.site_id === 6000005
  ) {
    result = {
      children_map: [],
      details: [],
      parent_map: [],
      root_parents: []
    }
  } else if (
    rpcRequest.method === "page_backlinks_view" &&
    hasExactKeys(rpcRequest.params, ["page", "site_id"]) &&
    isFixtureSiteId(rpcRequest.params.site_id) &&
    typeof rpcRequest.params.page === "string"
  ) {
    pageReadRequests.backlinksView.push(rpcRequest.params)
    result = (backlinksByPage[rpcRequest.params.page] ?? []).map((backlink) => ({
      ...backlink
    }))
  } else if (
    rpcRequest.method === "page_watchers" &&
    hasExactKeys(rpcRequest.params, ["page_id", "site_id"]) &&
    isFixtureSiteId(rpcRequest.params.site_id) &&
    Number.isSafeInteger(rpcRequest.params.page_id)
  ) {
    pageReadRequests.watchersView.push(rpcRequest.params)
    result = (watchersByPageId[rpcRequest.params.page_id] ?? []).map((watcher) => ({
      ...watcher
    }))
  } else if (
    rpcRequest.method === "forum_post_page_summary" &&
    hasExactKeys(rpcRequest.params, ["page", "site_id"]) &&
    rpcRequest.params.site_id === 6000005 &&
    typeof rpcRequest.params.page === "string"
  ) {
    pageReadRequests.forumPostPageSummary.push(rpcRequest.params)
    const posts = forumPostsByPage[rpcRequest.params.page] ?? []
    const latest = posts.at(-1)
    result = {
      comments: posts.length,
      commented_at: latest?.created_at ?? null,
      commented_by: latest?.created_by ?? null
    }
  } else {
    return undefined
  }

  return { result }
}
