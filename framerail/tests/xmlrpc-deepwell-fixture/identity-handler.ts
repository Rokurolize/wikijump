import type { FixtureRpcRequest } from "./context.ts"
import type { IncomingMessage } from "node:http"

import { fixtureState, hasExactKeys, requestContextHeaders } from "./context.ts"

export const handleIdentityRpc = ({
  rpcRequest,
  request
}: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
}) => {
  const { pageWriteRequests } = fixtureState
  let result

  if (
    rpcRequest.method === "login" &&
    hasExactKeys(rpcRequest.params, [
      "ip_address",
      "name_or_email",
      "password",
      "user_agent"
    ]) &&
    rpcRequest.params.name_or_email === "fixture-mfa-member" &&
    rpcRequest.params.password === "fixture-mfa-password" &&
    typeof rpcRequest.params.ip_address === "string" &&
    typeof rpcRequest.params.user_agent === "string"
  ) {
    result = { needs_mfa: true, session_token: "fixture-pending-mfa-session-token" }
  } else if (
    rpcRequest.method === "login" &&
    hasExactKeys(rpcRequest.params, [
      "ip_address",
      "name_or_email",
      "password",
      "user_agent"
    ]) &&
    rpcRequest.params.name_or_email === "fixture-member" &&
    rpcRequest.params.password === "fixture-member-password" &&
    typeof rpcRequest.params.ip_address === "string" &&
    typeof rpcRequest.params.user_agent === "string"
  ) {
    result = { needs_mfa: false, session_token: "fixture-authenticated-session-token" }
  } else if (
    rpcRequest.method === "login" &&
    hasExactKeys(rpcRequest.params, [
      "ip_address",
      "name_or_email",
      "password",
      "user_agent"
    ]) &&
    rpcRequest.params.name_or_email === "fixture-member-other" &&
    rpcRequest.params.password === "fixture-member-other-password" &&
    typeof rpcRequest.params.ip_address === "string" &&
    typeof rpcRequest.params.user_agent === "string"
  ) {
    result = { needs_mfa: false, session_token: "fixture-other-session-token" }
  } else if (
    rpcRequest.method === "login" &&
    hasExactKeys(rpcRequest.params, [
      "ip_address",
      "name_or_email",
      "password",
      "user_agent"
    ]) &&
    rpcRequest.params.name_or_email === process.env.XML_RPC_WRITE_USERNAME &&
    rpcRequest.params.password === process.env.XML_RPC_WRITE_PASSWORD &&
    typeof rpcRequest.params.ip_address === "string" &&
    rpcRequest.params.user_agent === "wikijump-xmlrpc-api/0.1"
  ) {
    pageWriteRequests.login.push({
      headers: requestContextHeaders(request),
      params: rpcRequest.params
    })
    result = { needs_mfa: false, session_token: "fixture-session-token" }
  } else if (
    rpcRequest.method === "session_get" &&
    Array.isArray(rpcRequest.params) &&
    rpcRequest.params.length === 1 &&
    [
      "fixture-session-token",
      "fixture-platform-session-token",
      "fixture-authenticated-session-token",
      "fixture-other-session-token",
      "fixture-owner-session-token",
      "fixture-contact-target-session-token",
      "fixture-contact-alpha-session-token",
      "fixture-contact-beta-session-token"
    ].includes(rpcRequest.params[0])
  ) {
    pageWriteRequests.sessionGet.push({
      headers: requestContextHeaders(request),
      params: rpcRequest.params
    })
    const sessionFixture =
      rpcRequest.params[0] === "fixture-other-session-token"
        ? { session_token: rpcRequest.params[0], user_id: 6000010 }
        : rpcRequest.params[0] === "fixture-authenticated-session-token"
          ? { session_token: rpcRequest.params[0], user_id: 6000008 }
          : [
                "fixture-contact-target-session-token",
                "fixture-contact-alpha-session-token",
                "fixture-contact-beta-session-token"
              ].includes(rpcRequest.params[0])
            ? {
                session_token: rpcRequest.params[0],
                user_id:
                  rpcRequest.params[0] === "fixture-contact-target-session-token"
                    ? 987658
                    : rpcRequest.params[0] === "fixture-contact-alpha-session-token"
                      ? 987660
                      : 987661
              }
            : { user_id: 123 }
    result = {
      created_at: "2026-01-01T00:00:00Z",
      expires_at: "2099-01-01T00:00:00Z",
      ip_address: "127.0.0.1",
      user_agent: "fixture-browser",
      restricted: false,
      ...sessionFixture
    }
  } else if (
    rpcRequest.method === "user_get" &&
    hasExactKeys(rpcRequest.params, ["user"]) &&
    ((rpcRequest.params.user === 123 &&
      ["fixture-session-token", "fixture-platform-session-token"].includes(
        request.headers["x-deepwell-session-token"] as string
      )) ||
      rpcRequest.params.user === "rokurokubi")
  ) {
    pageWriteRequests.userGet.push({
      headers: requestContextHeaders(request),
      params: rpcRequest.params
    })
    result = {
      aliases: [],
      user_id: 123,
      name: "Rokurokubi",
      slug: "rokurokubi"
    }
  } else if (
    rpcRequest.method === "user_get" &&
    hasExactKeys(rpcRequest.params, ["user"]) &&
    rpcRequest.params.user === 987658 &&
    typeof request.headers["x-deepwell-session-token"] === "string"
  ) {
    result = {
      user_id: 987658,
      user_type: "regular",
      name: "Profile Action Probe",
      slug: "profile-action-probe",
      deleted_at: null,
      is_deleted: false
    }
  } else if (
    rpcRequest.method === "user_get" &&
    hasExactKeys(rpcRequest.params, ["user"]) &&
    ((rpcRequest.params.user === 6000008 &&
      request.headers["x-deepwell-session-token"] ===
        "fixture-authenticated-session-token") ||
      (rpcRequest.params.user === 6000010 &&
        request.headers["x-deepwell-session-token"] === "fixture-other-session-token"))
  ) {
    result =
      rpcRequest.params.user === 6000008
        ? fixtureState.authenticatedUser
        : fixtureState.otherAuthenticatedUser
  } else {
    return undefined
  }

  return { result }
}
