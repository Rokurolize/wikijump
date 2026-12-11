import type { FixtureRpcRequest } from "./context.ts"
import { handlePageCreateEditRpc } from "./page-create-edit-handler.ts"
import { handlePageRevisionRpc } from "./page-revision-handler.ts"
import { handlePageThemeWriteRpc } from "./page-theme-write-handler.ts"

export const handlePageWriteRpc = (input: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
  response: import("node:http").ServerResponse
}) => {
  return (
    handlePageCreateEditRpc(input) ??
    handlePageRevisionRpc(input) ??
    handlePageThemeWriteRpc(input)
  )
}
