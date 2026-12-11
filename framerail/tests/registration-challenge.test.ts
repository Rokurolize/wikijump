import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const siteHeaders = {
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "test"
}
const parentData = {
  locales: ["en-US", "en"],
  license_name: "CC BY-SA 4.0",
  license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
  user_session: null
}

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let registerRoute: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  registerRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/register/+page.server.ts"
  )
  originalClientRequest = client.request.bind(client)
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

function installChallengeMock({ enabled = true } = {}) {
  const state = {
    enabled,
    challengeCounter: 0,
    proofCounter: 0,
    challenges: new Map<string, { answer: string; consumed: boolean }>(),
    proofs: new Map<string, { consumed: boolean }>(),
    calls: [] as { method: string; params: SsrModuleExport }[],
    userCreateError: null as null | { code: number; message: string }
  }

  client.request = async (method, params) => {
    state.calls.push({ method, params })
    if (method === "translate") return {}
    if (method === "info") {
      return {
        registration_open: true,
        registration_mode: "open",
        registration_challenge_required: state.enabled
      }
    }
    if (method === "registration_challenge_issue") {
      if (!state.enabled) throw Object.assign(new Error("disabled"), { code: 1100 })
      const token = `challenge-${++state.challengeCounter}`
      state.challenges.set(token, { answer: "41", consumed: false })
      return {
        token,
        operation: "add",
        left_operand: 14,
        right_operand: 27,
        expires_at: new Date(Date.now() + 600_000).toISOString()
      }
    }
    if (method === "registration_challenge_verify") {
      const challenge = state.challenges.get(params.token)
      if (!challenge || challenge.consumed || challenge.answer !== params.response) {
        throw Object.assign(new Error("invalid or expired registration challenge"), {
          code: 4114
        })
      }
      challenge.consumed = true
      const proofToken = `proof-${++state.proofCounter}`
      state.proofs.set(proofToken, { consumed: false })
      return {
        proof_token: proofToken,
        expires_at: new Date(Date.now() + 120_000).toISOString()
      }
    }
    if (method === "user_create") {
      if (state.enabled) {
        const proof = state.proofs.get(params.registration_proof)
        if (!proof || proof.consumed) {
          throw Object.assign(new Error("invalid or expired registration challenge"), {
            code: 4114
          })
        }
        proof.consumed = true
      }
      if (state.userCreateError) {
        const error = state.userCreateError
        state.userCreateError = null
        throw Object.assign(new Error(error.message), { code: error.code })
      }
      return { user_id: 99, slug: "challenge-user" }
    }
    if (method === "email_verify_issue") return undefined
    throw new Error(`Unexpected RPC method: ${method}`)
  }

  return state
}

function registrationRequest(fields: Record<string, string> = {}) {
  const password = "very-secure-password-123"
  const body = new URLSearchParams({
    username: "Challenge User",
    email: "challenge-user@example.com",
    password,
    confirmPassword: password,
    locale: "en",
    ...fields
  })
  return new Request("https://wikijump.test/-/register", {
    method: "POST",
    headers: {
      ...siteHeaders,
      "content-type": "application/x-www-form-urlencoded"
    },
    body
  })
}

async function postRegistration(fields: Record<string, string> = {}) {
  return registerRoute.actions.register({
    request: registrationRequest(fields),
    getClientAddress: () => "127.0.0.99"
  })
}

function failureFacts(result: SsrModuleExport) {
  assert.equal(result.status, 400)
  const data = result.data
  return {
    registrationFailed: data.registrationFailed,
    hasReplacementChallenge:
      typeof data.registrationChallenge?.token === "string" &&
      data.registrationChallenge.token.length > 0,
    message: data.message,
    errorData: data.data,
    password: data.form.data.password,
    confirmPassword: data.form.data.confirmPassword
  }
}

test("register load issues a fresh arithmetic challenge when policy requires one", async () => {
  const state = installChallengeMock()
  const data = await registerRoute.load({
    request: new Request("https://wikijump.test/-/register", { headers: siteHeaders }),
    parent: async () => parentData,
    getClientAddress: () => "192.0.2.77"
  })

  assert.equal(data.registrationChallengeRequired, true)
  assert.equal(data.registrationChallenge.operation, "add")
  assert.equal(data.registrationChallenge.left_operand, 14)
  assert.equal(data.registrationChallenge.right_operand, 27)
  assert.equal(typeof data.registrationChallenge.token, "string")
  assert.deepEqual(
    state.calls.find(
      ({ method }: { method: string }) => method === "registration_challenge_issue"
    )?.params,
    { ip_address: "192.0.2.77" }
  )
})

test("correct challenge creates one account with a single-use proof", async () => {
  const state = installChallengeMock()
  const first = await postRegistration({
    challengeToken: "missing",
    challengeResponse: "41"
  })
  assert.equal(first.status, 400)

  const replacement = first.data.registrationChallenge.token
  const result = await postRegistration({
    challengeToken: replacement,
    challengeResponse: "41"
  })

  assert.equal(result.isRegistered, true)
  const create = state.calls.find(
    ({ method }: { method: string }) => method === "user_create"
  )
  assert.ok(create)
  assert.equal(typeof create.params.registration_proof, "string")
  assert.equal(create.params.ip_address, "127.0.0.99")
  assert.equal(result.form.data.password, "")

  const replay = await postRegistration({
    challengeToken: replacement,
    challengeResponse: "41"
  })
  assert.equal(replay.status, 400)
  assert.equal(replay.data.registrationFailed, true)
  assert.equal(
    state.calls.filter(({ method }: { method: string }) => method === "user_create")
      .length,
    1
  )
})

test("reload action replaces the challenge and preserves non-secret fields", async () => {
  const state = installChallengeMock()
  const result = await registerRoute.actions.reloadChallenge({
    request: registrationRequest({
      challengeToken: "challenge-stale",
      challengeResponse: "41",
      passcode: "SECRET-CODE-123"
    }),
    getClientAddress: () => "127.0.0.99"
  })

  assert.equal(result.registrationChallengeReloaded, true)
  assert.equal(typeof result.registrationChallenge?.token, "string")
  assert.notEqual(result.registrationChallenge.token, "challenge-stale")
  assert.equal(result.form.data.username, "Challenge User")
  assert.equal(result.form.data.email, "challenge-user@example.com")
  assert.deepEqual(result.form.data.locale, ["en"])
  assert.equal(result.form.data.passcode, "SECRET-CODE-123")
  assert.equal(result.form.data.password, "")
  assert.equal(result.form.data.confirmPassword, "")
  assert.equal(result.form.data.challengeToken, "")
  assert.equal(result.form.data.challengeResponse, "")
  assert.equal(JSON.stringify(result).includes("very-secure-password-123"), false)

  const methods = state.calls.map(({ method }: { method: string }) => method)
  assert.equal(
    methods.filter((method: string) => method === "registration_challenge_issue").length,
    1
  )
  assert.equal(methods.includes("registration_challenge_verify"), false)
  assert.equal(methods.includes("user_create"), false)
  assert.deepEqual(
    state.calls.find(
      ({ method }: { method: string }) => method === "registration_challenge_issue"
    )?.params,
    { ip_address: "127.0.0.99" }
  )
})

test("challenge honeypot and rate-limit failures expose the same retry-shaped response", async () => {
  const state = installChallengeMock()

  const challengeFailure = await postRegistration({
    challengeToken: "challenge-unknown",
    challengeResponse: "41"
  })
  const honeypotFailure = await postRegistration({
    challengeToken: "challenge-unknown",
    challengeResponse: "41",
    leaveBlank: "on"
  })
  state.userCreateError = { code: 1203, message: "too many account registrations" }
  const rateLimitFailure = await postRegistration({
    challengeToken: honeypotFailure.data.registrationChallenge.token,
    challengeResponse: "41"
  })

  const facts = [challengeFailure, honeypotFailure, rateLimitFailure].map(failureFacts)
  assert.deepEqual(facts[1], facts[0])
  assert.deepEqual(facts[2], facts[0])
  assert.equal(facts[0].registrationFailed, true)
  assert.equal(facts[0].hasReplacementChallenge, true)
  assert.equal(facts[0].message, undefined)
  assert.equal(facts[0].errorData, undefined)
  assert.equal(facts[0].password, "")
  assert.equal(facts[0].confirmPassword, "")

  const tokens = [challengeFailure, honeypotFailure, rateLimitFailure].map(
    (result) => result.data.registrationChallenge.token
  )
  assert.equal(new Set(tokens).size, tokens.length)
})

test("disabled policy preserves the pre-challenge registration path", async () => {
  const state = installChallengeMock({ enabled: false })
  const load = await registerRoute.load({
    request: new Request("https://wikijump.test/-/register", { headers: siteHeaders }),
    parent: async () => parentData,
    getClientAddress: () => "127.0.0.99"
  })
  assert.equal(load.registrationChallenge, null)

  const result = await postRegistration()
  assert.equal(result.isRegistered, true)
  const methods = state.calls.map(({ method }: { method: string }) => method)
  assert.equal(methods.includes("registration_challenge_issue"), false)
  assert.equal(methods.includes("registration_challenge_verify"), false)
  const create = state.calls.find(
    ({ method }: { method: string }) => method === "user_create"
  )
  assert.ok(create)
  assert.equal("registration_proof" in create.params, false)
})
