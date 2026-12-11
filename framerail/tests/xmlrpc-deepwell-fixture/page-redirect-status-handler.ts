import type { FixtureRpcRequest } from "./context.ts"
import { fixtureState, pageById, requestContextHeaders } from "./context.ts"
import { pages } from "./data.ts"

const redirectDestination = (source: string): string | null => {
  const destinations: string[] = []
  for (const line of source.split("\n")) {
    const trimmed = line.trim().replace(/\r$/u, "")
    const match = /^\[\[module[ \t]+redirect((?:"[^"]*"|'[^']*'|[^\]])*)\]\]$/iu.exec(
      trimmed
    )
    if (!match) continue
    const head = match[1]
    const argument = /^[ \t]*destination[ \t]*=[ \t]*"([^"]*)"[ \t]*$/iu.exec(head)
    if (!argument) return null
    destinations.push(argument[1])
  }
  if (destinations.length !== 1) return null
  const destination = destinations[0]
  return destination === "" || /\s|\\/u.test(destination) ? null : destination
}

export const fixtureRedirectEffective = (source: string, slug: string): boolean => {
  const destination = redirectDestination(source)
  if (!destination) return false
  const path = destination.split(/[?#]/u, 1)[0].replace(/^\//u, "")
  return (
    path !== "" &&
    path !== "." &&
    path !== ".." &&
    !path.split("/").includes("..") &&
    path.toLowerCase() !== slug.toLowerCase() &&
    !destination.startsWith("//") &&
    (!destination.includes("://") || /^https?:\/\/[^/]+/iu.test(destination))
  )
}

export const handlePageRedirectStatusRpc = ({
  rpcRequest,
  request
}: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
}) => {
  if (
    rpcRequest.method !== "page_redirect_status" ||
    rpcRequest.params.site_id !== 6000005 ||
    !(
      (typeof rpcRequest.params.page === "string" && pages[rpcRequest.params.page]) ||
      (typeof rpcRequest.params.page === "number" && pageById(rpcRequest.params.page))
    ) ||
    request.headers["x-deepwell-session-token"] !== "fixture-session-token" ||
    request.headers["x-deepwell-site-id"] !== "6000005"
  ) {
    return undefined
  }

  const page =
    typeof rpcRequest.params.page === "string"
      ? pages[rpcRequest.params.page]
      : pageById(rpcRequest.params.page)
  if (!page) return undefined
  fixtureState.pageReadRequests.pageRedirectStatus.push({
    headers: requestContextHeaders(request),
    params: rpcRequest.params
  })
  return {
    result: {
      effective: fixtureRedirectEffective(page.wikitext, page.slug)
    }
  }
}
