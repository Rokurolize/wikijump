import type { FixtureRpcRequest } from "./context.ts"
import { randomUUID } from "node:crypto"
import type { IncomingMessage, ServerResponse } from "node:http"

import { handlePageWriteRpc } from "./page-write-handler.ts"
import { handleParentWriteRpc } from "./parent-write-handler.ts"
import { fixtureState, hasExactKeys } from "./context.ts"
import { sendRpcError } from "./response.ts"

const invalidRegistrationChallenge = (
  response: ServerResponse,
  rpcRequest: FixtureRpcRequest
) => {
  sendRpcError(response, rpcRequest.id, 4114, "invalid or expired registration challenge")
  return { responded: true }
}

const handleRegistrationChallengeIssue = ({
  rpcRequest
}: {
  rpcRequest: FixtureRpcRequest
}) => {
  const params = rpcRequest.params
  if (
    rpcRequest.method !== "registration_challenge_issue" ||
    !hasExactKeys(params, ["ip_address"]) ||
    typeof params.ip_address !== "string"
  ) {
    return undefined
  }

  const token = randomUUID()
  fixtureState.registrationChallenges[token] = {
    answer: "41",
    ipAddress: params.ip_address,
    consumed: false,
    expired: false
  }
  return {
    result: {
      token,
      operation: "add",
      left_operand: 14,
      right_operand: 27,
      expires_at: new Date(Date.now() + 600_000).toISOString()
    }
  }
}

const handleRegistrationChallengeVerify = ({
  rpcRequest,
  response
}: {
  rpcRequest: FixtureRpcRequest
  response: ServerResponse
}) => {
  const params = rpcRequest.params
  if (
    rpcRequest.method !== "registration_challenge_verify" ||
    !hasExactKeys(params, ["token", "response", "ip_address"]) ||
    typeof params.token !== "string" ||
    typeof params.response !== "string" ||
    typeof params.ip_address !== "string"
  ) {
    return undefined
  }

  const challenge = fixtureState.registrationChallenges[params.token]
  if (
    !challenge ||
    challenge.consumed ||
    challenge.expired ||
    challenge.ipAddress !== params.ip_address ||
    challenge.answer !== params.response.trim()
  ) {
    return invalidRegistrationChallenge(response, rpcRequest)
  }

  challenge.consumed = true
  const proofToken = randomUUID()
  fixtureState.registrationProofs[proofToken] = {
    ipAddress: params.ip_address,
    consumed: false
  }
  return {
    result: {
      proof_token: proofToken,
      expires_at: new Date(Date.now() + 120_000).toISOString()
    }
  }
}

const handleEmailVerifyIssue = ({
  rpcRequest
}: {
  rpcRequest: FixtureRpcRequest
  response: ServerResponse
}) => {
  const params = rpcRequest.params
  if (
    rpcRequest.method !== "email_verify_issue" ||
    !(
      hasExactKeys(params, ["email", "ip_address"]) ||
      hasExactKeys(params, ["email", "username", "ip_address"])
    ) ||
    typeof params.email !== "string" ||
    (params.username !== undefined && typeof params.username !== "string") ||
    typeof params.ip_address !== "string"
  ) {
    return undefined
  }

  fixtureState.emailVerifyIssueRequests.push({
    email: params.email,
    ...(params.username === undefined ? {} : { username: params.username }),
    ip_address: params.ip_address
  })
  return { result: null }
}

const handleUserCreate = ({
  rpcRequest,
  response
}: {
  rpcRequest: FixtureRpcRequest
  response: ServerResponse
}) => {
  const params = rpcRequest.params
  if (
    rpcRequest.method !== "user_create" ||
    !Object.keys(params).every((key) =>
      [
        "user_type",
        "name",
        "email",
        "locales",
        "password",
        "ip_address",
        "passcode",
        "registration_proof",
        "bypass_filter",
        "bypass_email_verification"
      ].includes(key)
    ) ||
    params.user_type !== "regular" ||
    typeof params.name !== "string" ||
    typeof params.email !== "string" ||
    !Array.isArray(params.locales) ||
    typeof params.password !== "string" ||
    typeof params.ip_address !== "string" ||
    typeof params.bypass_filter !== "boolean" ||
    typeof params.bypass_email_verification !== "boolean"
  ) {
    return undefined
  }

  if (fixtureState.registrationChallengeRequired) {
    const proofToken = params.registration_proof
    const proof =
      typeof proofToken === "string"
        ? fixtureState.registrationProofs[proofToken]
        : undefined
    if (!proof || proof.consumed || proof.ipAddress !== params.ip_address) {
      return invalidRegistrationChallenge(response, rpcRequest)
    }
    proof.consumed = true
  }

  if (fixtureState.nextUserCreateError) {
    const error = fixtureState.nextUserCreateError
    fixtureState.nextUserCreateError = null
    sendRpcError(response, rpcRequest.id, error.code, error.message)
    return { responded: true }
  }

  fixtureState.userCreateRequests.push({
    user_type: params.user_type,
    name: params.name,
    email: params.email,
    locales: params.locales,
    hasPassword: params.password.length > 0,
    ip_address: params.ip_address,
    bypass_filter: params.bypass_filter,
    bypass_email_verification: params.bypass_email_verification,
    ...(typeof params.registration_proof === "string"
      ? { has_registration_proof: true }
      : {})
  })
  if (params.name === "fixture-registration-failure") {
    sendRpcError(response, rpcRequest.id, -32000, "Fixture registration rejected")
    return { responded: true }
  }
  return { result: { user_id: 6000008, slug: "fixture-new-user" } }
}

export const handleWriteRpc = (input: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
  response: ServerResponse
}) => {
  return (
    handleRegistrationChallengeIssue(input) ??
    handleRegistrationChallengeVerify(input) ??
    handleEmailVerifyIssue(input) ??
    handleUserCreate(input) ??
    handlePageWriteRpc(input) ??
    handleParentWriteRpc(input)
  )
}
