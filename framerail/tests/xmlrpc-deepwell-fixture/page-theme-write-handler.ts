import type { FixtureRpcRequest } from "./context.ts"
import { fixtureState, hasExactKeys, pageById, requestContextHeaders } from "./context.ts"
import { sendRpcError } from "./response.ts"

export const handlePageThemeWriteRpc = ({
  rpcRequest,
  request,
  response
}: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
  response: import("node:http").ServerResponse
}) => {
  const page = pageById(rpcRequest.params?.page_id)
  if (
    rpcRequest.method !== "page_set_theme" ||
    !hasExactKeys(rpcRequest.params, [
      "ip_address",
      "page_id",
      "site_id",
      "theme",
      "user_id"
    ]) ||
    rpcRequest.params.site_id !== 6000005 ||
    !page ||
    typeof rpcRequest.params.user_id !== "number" ||
    typeof rpcRequest.params.ip_address !== "string" ||
    request.headers["x-deepwell-session-token"] !== "fixture-session-token" ||
    request.headers["x-deepwell-site-id"] !== "6000005" ||
    request.headers["x-deepwell-page"] !== page.slug
  ) {
    return undefined
  }

  fixtureState.pageWriteRequests.pageTheme.push({
    headers: requestContextHeaders(request),
    params: rpcRequest.params
  })
  if (fixtureState.propertiesFailure?.step === "theme") {
    const failure = fixtureState.propertiesFailure
    fixtureState.propertiesFailure = null
    sendRpcError(response, rpcRequest.id, failure.code, "Fixture page theme save failure")
    return { responded: true }
  }

  const theme = rpcRequest.params.theme
  if (
    theme?.type === "inherit" ||
    (theme?.type === "built_in" && typeof theme.id === "number" && theme.id > 0) ||
    (theme?.type === "external" &&
      typeof theme.url === "string" &&
      theme.url.startsWith("https://")) ||
    (theme?.type === "custom" && typeof theme.css === "string")
  ) {
    page.theme_kind = theme.type
    page.theme_builtin_id = theme.type === "built_in" ? theme.id : null
    page.theme_external_url = theme.type === "external" ? theme.url : null
    page.theme_custom_css = theme.type === "custom" ? theme.css : null
    return { result: null }
  }

  sendRpcError(response, rpcRequest.id, 4000, "Fixture invalid page theme")
  return { responded: true }
}
