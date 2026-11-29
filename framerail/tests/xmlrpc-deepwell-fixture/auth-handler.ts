import type { IncomingMessage, ServerResponse } from "node:http"

import { handleIdentityRpc } from "./identity-handler.ts"
import { handlePageLabelTranslationRpc } from "./page-label-translation-handler.ts"
import { handleSiteRpc } from "./site-handler.ts"
import { sendRpcError } from "./response.ts"

const memberManagementMethods = new Set([
  "member_list",
  "user_role_grant",
  "user_role_revoke",
  "member_remove"
])

export const handleAuthRpc = (input: {
  rpcRequest: any
  request: IncomingMessage
  response: ServerResponse
}): { result?: any; responded?: boolean } | undefined => {
  if (
    memberManagementMethods.has(input.rpcRequest.method) &&
    input.request.headers["x-deepwell-session-token"] !== "fixture-session-token"
  ) {
    sendRpcError(
      input.response,
      input.rpcRequest.id,
      3106,
      "Fixture member management permission denied"
    )
    return { responded: true }
  }

  return (
    handleIdentityRpc(input) ??
    handlePageLabelTranslationRpc(input) ??
    handleSiteRpc(input)
  )
}
