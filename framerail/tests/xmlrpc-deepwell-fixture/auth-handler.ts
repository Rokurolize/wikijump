import type { FixtureRpcRequest } from "./context.ts"
import type { IncomingMessage, ServerResponse } from "node:http"

import { handleIdentityRpc } from "./identity-handler.ts"
import { handlePageLabelTranslationRpc } from "./page-label-translation-handler.ts"
import { handleSiteRpc } from "./site-handler.ts"
import { sendRpcError } from "./response.ts"

const memberManagementMethods = new Set([
  "member_list",
  "user_role_grant",
  "user_role_revoke",
  "member_remove",
  "site_ban_get",
  "site_ban_set",
  "site_ban_set_batch",
  "site_ban_remove",
  "audit_log_list",
  "audit_monitor_create",
  "audit_monitor_list",
  "audit_monitor_delete",
  "audit_log_get"
])

export const handleAuthRpc = (input: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
  response: ServerResponse
}): { result?: unknown; responded?: boolean } | undefined => {
  if (
    memberManagementMethods.has(input.rpcRequest.method) &&
    !["fixture-session-token", "fixture-platform-session-token"].includes(
      input.request.headers["x-deepwell-session-token"] as string
    )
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
