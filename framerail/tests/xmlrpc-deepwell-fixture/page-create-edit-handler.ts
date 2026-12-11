import type { FixtureRpcRequest } from "./context.ts"
import { handlePageCreateRpc } from "./page-create-handler.ts"
import { handlePageDraftRpc } from "./page-draft-handler.ts"
import { handlePageEditRpc } from "./page-edit-handler.ts"
import { handlePageEditLockRpc } from "./page-edit-lock-handler.ts"

export const handlePageCreateEditRpc = (input: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
  response: import("node:http").ServerResponse
}) => {
  return (
    handlePageCreateRpc(input) ??
    handlePageDraftRpc(input) ??
    handlePageEditLockRpc(input) ??
    handlePageEditRpc(input)
  )
}
