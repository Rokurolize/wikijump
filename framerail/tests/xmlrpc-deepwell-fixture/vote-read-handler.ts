import type { FixtureRpcRequest } from "./context.ts"
import type { IncomingMessage } from "node:http"

import { fixtureState, hasExactKeys, pageById, requestContextHeaders } from "./context.ts"

const FIXTURE_SESSION_USER_ID = 123

const storedVote = (pageId: number, value: number) => ({
  page_vote_id: 7000001,
  created_at: "2026-10-10T00:00:00Z",
  deleted_at: null,
  disabled_at: null,
  disabled_by: null,
  from_wikidot: false,
  page_id: pageId,
  user_id: FIXTURE_SESSION_USER_ID,
  rating_system: "points",
  value
})

const handleVoteGetRpc = ({
  rpcRequest,
  request
}: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
}) => {
  const pageId = rpcRequest.params?.page_id
  const page = typeof pageId === "number" ? pageById(pageId) : null
  if (
    rpcRequest.method !== "vote_get" ||
    !hasExactKeys(rpcRequest.params, ["page_id", "user_id"]) ||
    !page ||
    rpcRequest.params.user_id !== FIXTURE_SESSION_USER_ID ||
    request.headers["x-deepwell-site-id"] !== "6000005" ||
    request.headers["x-deepwell-session-token"] !== "fixture-session-token" ||
    request.headers["x-deepwell-page"] !== page.slug
  ) {
    return undefined
  }

  if (page.slug === "vote-pane-wikijump-probe") {
    return { result: storedVote(pageId, 1) }
  }

  const value = fixtureState.voteValues[pageId]
  return { result: value === undefined ? null : storedVote(pageId, value) }
}

export const handleVoteReadRpc = ({
  rpcRequest,
  request
}: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
}) => {
  const voteGet = handleVoteGetRpc({ rpcRequest, request })
  if (voteGet !== undefined) return voteGet

  if (
    rpcRequest.method !== "vote_list" ||
    !hasExactKeys(rpcRequest.params, [
      "deleted",
      "disabled",
      "id",
      "limit",
      "start_id",
      "type"
    ]) ||
    rpcRequest.params.type !== "Page" ||
    typeof rpcRequest.params.id !== "number" ||
    !pageById(rpcRequest.params.id) ||
    rpcRequest.params.deleted !== false ||
    rpcRequest.params.disabled !== false ||
    rpcRequest.params.start_id !== 0 ||
    rpcRequest.params.limit !== 100 ||
    request.headers["x-deepwell-site-id"] !== "6000005"
  ) {
    return undefined
  }

  fixtureState.pageReadRequests.voteList.push({
    headers: requestContextHeaders(request),
    params: rpcRequest.params
  })
  const page = pageById(rpcRequest.params.id)
  return {
    result:
      page?.slug === "vote-pane-wikijump-probe"
        ? [
            {
              page_vote_id: 7002178,
              created_at: "2026-10-10T00:00:00Z",
              deleted_at: null,
              disabled_at: null,
              disabled_by: null,
              from_wikidot: false,
              page_id: 30002178,
              user_id: 456,
              rating_system: "points",
              value: 1
            }
          ]
        : []
  }
}
