import type { FixtureRpcRequest, FixtureState } from "./context.ts"
import type { IncomingMessage, ServerResponse } from "node:http"

import { handleArticleRpc } from "./article-handler.ts"
import { handleAuthRpc } from "./auth-handler.ts"
import { handleForumRpc } from "./forum-handler.ts"
import { handlePageReadRpc } from "./page-read-handler.ts"
import { handlePageRedirectStatusRpc } from "./page-redirect-status-handler.ts"
import { handleVoteReadRpc } from "./vote-read-handler.ts"
import { handleWikidotPagePreviewRpc } from "./render-preview-handler.ts"

export const handleReadRpc = (input: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
  response: ServerResponse
  fixtureState: FixtureState
}) => {
  return (
    handleAuthRpc(input) ??
    handleArticleRpc(input) ??
    handlePageReadRpc(input) ??
    handlePageRedirectStatusRpc(input) ??
    handleVoteReadRpc(input) ??
    handleWikidotPagePreviewRpc(input) ??
    handleForumRpc(input)
  )
}
