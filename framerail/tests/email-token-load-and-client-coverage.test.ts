import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, afterEach, beforeEach, describe, test } from "node:test"

import { safeParse } from "valibot"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

import type { GenericSchema } from "valibot"

type ClientCall = {
  method: string
  params: unknown
  context: unknown
}

type ClientHandler = (method: string, params: unknown, context: unknown) => unknown

type TestForm = {
  id: string
  valid: boolean
  posted: boolean
  data: Record<string, unknown>
  errors: Record<string, string[]>
}

type TestState = {
  calls: ClientCall[]
  handler: ClientHandler
  superValidate: (args: unknown[]) => Promise<TestForm>
}

type ActionForm = {
  id: string
  valid: boolean
  posted: boolean
  data: Record<string, unknown>
  errors: Record<string, string[]>
}

type ActionFailureData = {
  form: ActionForm
  message: string
  [key: string]: unknown
}

type ActionOutcome = {
  status: number
  data: ActionFailureData
  form: ActionForm
  sent: boolean
  verified: boolean
  recoverySent: boolean
  grant: string
  done: boolean
  sessions_revoked: number
}

type ActionHandler = (event: unknown) => Promise<ActionOutcome>

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

const superformsUrl = dataModule(`
export default class TestSvelteComponent {}
export const fail = (status, data) => ({ status, data })
export const withFiles = (value) => value
export const superValidate = (...args) =>
  globalThis.__emailTokenCoverageTest.superValidate(args)
`)

const adaptersUrl = dataModule("export const valibot = (schema) => schema")

const moduleHooks = registerNodeTestModuleHooks()
const overrideHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "sveltekit-superforms") {
      return { url: superformsUrl, shortCircuit: true }
    }
    if (specifier === "sveltekit-superforms/adapters") {
      return { url: adaptersUrl, shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})

const baseHandler: ClientHandler = (method, params) => {
  if (method === "translate") {
    const messages = (params as { messages: Record<string, unknown> }).messages
    return Object.fromEntries(Object.keys(messages).map((key) => [key, key]))
  }
  if (method === "session_get") {
    return { user_id: 7, session_token: "fixture-session" }
  }
  if (method === "password_reset_redeem") return { grant: "grant-token" }
  if (method === "password_reset_complete") return { sessions_revoked: 3 }
  if (method === "account_delete_redeem") return { grant: "delete-grant" }
  if (method === "account_delete_complete") return { sessions_revoked: 2 }
  return undefined
}

const superValidateForm = async (args: unknown[]): Promise<TestForm> => {
  const schema = args[args.length - 1] as GenericSchema
  let input: Record<string, unknown> = {}
  let posted = false
  const first = args[0]
  if (first instanceof Request) {
    posted = true
    const formData = await first.formData()
    for (const [key, value] of formData.entries()) {
      if (typeof value === "string") input[key] = value
    }
  } else if (typeof first === "object" && first !== null && args.length > 1) {
    input = { ...(first as Record<string, unknown>) }
  }
  const parsed = safeParse(schema, input)
  const errors: Record<string, string[]> = {}
  if (!parsed.success) {
    const issues = parsed.issues as {
      message: string
      path?: readonly { key?: unknown }[]
    }[]
    for (const issue of issues) {
      const key = typeof issue.path?.[0]?.key === "string" ? issue.path[0].key : "_errors"
      errors[key] = [...(errors[key] ?? []), issue.message]
    }
  }
  return {
    id: "fixture-form",
    valid: parsed.success,
    posted,
    data: parsed.success ? (parsed.output as Record<string, unknown>) : { ...input },
    errors
  }
}

const state: TestState = {
  calls: [],
  handler: baseHandler,
  superValidate: superValidateForm
}

const testGlobal = globalThis as typeof globalThis & {
  __emailTokenCoverageTest?: TestState
}
testGlobal.__emailTokenCoverageTest = state

const { client } = await import("../src/lib/server/deepwell/index.ts")
const { clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts")
const {
  accountDeleteComplete,
  accountDeleteIssue,
  accountDeleteRedeem,
  emailVerifyIssue,
  emailVerifyRecover,
  emailVerifyRedeem,
  passwordResetComplete,
  passwordResetIssue,
  passwordResetRedeem
} = await import("../src/lib/server/deepwell/email-token.ts")
const emailTokenLoadModuleUrl = new URL(
  "../src/lib/server/load/email-token.ts?email-token-coverage",
  import.meta.url
).href
const emailTokenLoadModule = (await import(
  emailTokenLoadModuleUrl
)) as typeof import("../src/lib/server/load/email-token.ts")
const {
  loadDeleteAccountPage,
  loadDeleteTokenPage,
  loadForgotPage,
  loadResetTokenPage,
  loadVerifyPage,
  loadVerifyTokenPage
} = emailTokenLoadModule
const deleteCompleteAction =
  emailTokenLoadModule.deleteCompleteAction as unknown as ActionHandler
const deleteIssueAction =
  emailTokenLoadModule.deleteIssueAction as unknown as ActionHandler
const deleteRedeemAction =
  emailTokenLoadModule.deleteRedeemAction as unknown as ActionHandler
const forgotAction = emailTokenLoadModule.forgotAction as unknown as ActionHandler
const resetCompleteAction =
  emailTokenLoadModule.resetCompleteAction as unknown as ActionHandler
const resetRedeemAction =
  emailTokenLoadModule.resetRedeemAction as unknown as ActionHandler
const verifyIssueAction =
  emailTokenLoadModule.verifyIssueAction as unknown as ActionHandler
const verifyRecoverAction =
  emailTokenLoadModule.verifyRecoverAction as unknown as ActionHandler
const verifyRedeemAction =
  emailTokenLoadModule.verifyRedeemAction as unknown as ActionHandler

const siteHeaders = {
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "test"
}

const WELL_FORMED_TOKEN = "a".repeat(48)
const WELL_FORMED_GRANT = "b".repeat(48)
const PASSWORD = "fixture-secret-password"
const CONFIRM_PASSWORD = "fixture-confirm-password"

const pageRequest = (path: string) =>
  new Request(`https://wikijump.test${path}`, { headers: siteHeaders })

const postRequest = (path: string, fields: Record<string, string>) => {
  const formData = new FormData()
  for (const [name, value] of Object.entries(fields)) formData.set(name, value)
  return new Request(`https://wikijump.test${path}`, {
    method: "POST",
    headers: siteHeaders,
    body: formData
  })
}

const actionEvent = (request: Request, overrides: Record<string, unknown> = {}) =>
  ({
    request,
    getClientAddress: () => "192.0.2.77",
    cookies: {
      get: (name: string) => (name === "wikijump_token" ? "fixture-session" : undefined)
    },
    locals: {
      requestContext: { sessionToken: "fixture-session", siteId: 17 }
    },
    ...overrides
  }) as never

const preload = (data: Record<string, unknown>) => (async () => data) as never

const signedInParent = {
  locales: ["en-US", "en"],
  user_session: { user: { user_id: 7 } }
}

const originalClientRequest = client.request.bind(client)
const mockRequest = (async (method: string, params: unknown, context: unknown) => {
  state.calls.push({ method, params, context })
  return await state.handler(method, params, context)
}) as typeof client.request

const backendError = (message: string, code = 5000) =>
  Object.assign(new Error(message), { code })

describe("email-token load and Deepwell client coverage", () => {
  beforeEach(() => {
    state.calls = []
    state.handler = baseHandler
    clearTranslationCache()
    client.request = mockRequest
  })

  afterEach(() => {
    client.request = originalClientRequest
    clearTranslationCache()
  })

  after(() => {
    client.request = originalClientRequest
    clearTranslationCache()
    delete testGlobal.__emailTokenCoverageTest
    overrideHooks.deregister()
    moduleHooks.deregister()
  })

  describe("Deepwell email-token client wrappers", () => {
    const context = { sessionToken: "explicit-session", siteId: 17 }

    test("verify issue forwards email, optional username, IP address, and default context", async () => {
      await emailVerifyIssue({
        email: "first@example.test",
        ipAddress: "192.0.2.1"
      })
      await emailVerifyIssue(
        {
          email: "second@example.test",
          username: "Named User",
          ipAddress: "192.0.2.2"
        },
        context
      )

      assert.deepEqual(state.calls, [
        {
          method: "email_verify_issue",
          params: {
            email: "first@example.test",
            ip_address: "192.0.2.1"
          },
          context: {}
        },
        {
          method: "email_verify_issue",
          params: {
            email: "second@example.test",
            username: "Named User",
            ip_address: "192.0.2.2"
          },
          context
        }
      ])
    })

    test("verify redeem and recover forward tokens, credentials, IP addresses, and context", async () => {
      await emailVerifyRedeem({
        token: WELL_FORMED_TOKEN,
        ipAddress: "192.0.2.3"
      })
      await emailVerifyRedeem({ token: "second-token", ipAddress: "192.0.2.4" }, context)
      await emailVerifyRecover({
        username: "Recovery User",
        password: PASSWORD,
        email: "recovery@example.test",
        ipAddress: "192.0.2.5"
      })
      await emailVerifyRecover(
        {
          username: "Second User",
          password: "second-password",
          email: "second@example.test",
          ipAddress: "192.0.2.6"
        },
        context
      )

      assert.deepEqual(state.calls, [
        {
          method: "email_verify_redeem",
          params: {
            token: WELL_FORMED_TOKEN,
            ip_address: "192.0.2.3"
          },
          context: {}
        },
        {
          method: "email_verify_redeem",
          params: {
            token: "second-token",
            ip_address: "192.0.2.4"
          },
          context
        },
        {
          method: "email_verify_recover",
          params: {
            username: "Recovery User",
            password: PASSWORD,
            email: "recovery@example.test",
            ip_address: "192.0.2.5"
          },
          context: {}
        },
        {
          method: "email_verify_recover",
          params: {
            username: "Second User",
            password: "second-password",
            email: "second@example.test",
            ip_address: "192.0.2.6"
          },
          context
        }
      ])
    })

    test("password reset wrappers map issue, redeem, and complete payloads and return values", async () => {
      await passwordResetIssue({
        email: "issue@example.test",
        ipAddress: "192.0.2.7"
      })
      await passwordResetIssue(
        { email: "second@example.test", ipAddress: "192.0.2.8" },
        context
      )
      const grant = await passwordResetRedeem({
        token: WELL_FORMED_TOKEN,
        ipAddress: "192.0.2.9"
      })
      const explicitGrant = await passwordResetRedeem(
        { token: "second-token", ipAddress: "192.0.2.10" },
        context
      )
      const completed = await passwordResetComplete({
        grant: WELL_FORMED_GRANT,
        newPassword: PASSWORD,
        ipAddress: "192.0.2.11"
      })
      const explicitCompleted = await passwordResetComplete(
        {
          grant: "second-grant",
          newPassword: CONFIRM_PASSWORD,
          ipAddress: "192.0.2.12"
        },
        context
      )

      assert.deepEqual(grant, { grant: "grant-token" })
      assert.deepEqual(explicitGrant, { grant: "grant-token" })
      assert.deepEqual(completed, { sessions_revoked: 3 })
      assert.deepEqual(explicitCompleted, { sessions_revoked: 3 })
      assert.deepEqual(state.calls, [
        {
          method: "password_reset_issue",
          params: {
            email: "issue@example.test",
            ip_address: "192.0.2.7"
          },
          context: {}
        },
        {
          method: "password_reset_issue",
          params: {
            email: "second@example.test",
            ip_address: "192.0.2.8"
          },
          context
        },
        {
          method: "password_reset_redeem",
          params: {
            token: WELL_FORMED_TOKEN,
            ip_address: "192.0.2.9"
          },
          context: {}
        },
        {
          method: "password_reset_redeem",
          params: {
            token: "second-token",
            ip_address: "192.0.2.10"
          },
          context
        },
        {
          method: "password_reset_complete",
          params: {
            grant: WELL_FORMED_GRANT,
            new_password: PASSWORD,
            ip_address: "192.0.2.11"
          },
          context: {}
        },
        {
          method: "password_reset_complete",
          params: {
            grant: "second-grant",
            new_password: CONFIRM_PASSWORD,
            ip_address: "192.0.2.12"
          },
          context
        }
      ])
    })

    test("account delete wrappers map issue, redeem, and complete payloads and return values", async () => {
      await accountDeleteIssue({ ipAddress: "192.0.2.13" })
      await accountDeleteIssue({ ipAddress: "192.0.2.14" }, context)
      const grant = await accountDeleteRedeem({
        token: WELL_FORMED_TOKEN,
        ipAddress: "192.0.2.15"
      })
      const explicitGrant = await accountDeleteRedeem(
        { token: "second-token", ipAddress: "192.0.2.16" },
        context
      )
      const completed = await accountDeleteComplete({
        grant: WELL_FORMED_GRANT,
        password: PASSWORD,
        ipAddress: "192.0.2.17"
      })
      const explicitCompleted = await accountDeleteComplete(
        { grant: "second-grant", password: CONFIRM_PASSWORD, ipAddress: "192.0.2.18" },
        context
      )

      assert.deepEqual(grant, { grant: "delete-grant" })
      assert.deepEqual(explicitGrant, { grant: "delete-grant" })
      assert.deepEqual(completed, { sessions_revoked: 2 })
      assert.deepEqual(explicitCompleted, { sessions_revoked: 2 })
      assert.deepEqual(state.calls, [
        {
          method: "account_delete_issue",
          params: { ip_address: "192.0.2.13" },
          context: {}
        },
        {
          method: "account_delete_issue",
          params: { ip_address: "192.0.2.14" },
          context
        },
        {
          method: "account_delete_redeem",
          params: {
            token: WELL_FORMED_TOKEN,
            ip_address: "192.0.2.15"
          },
          context: {}
        },
        {
          method: "account_delete_redeem",
          params: {
            token: "second-token",
            ip_address: "192.0.2.16"
          },
          context
        },
        {
          method: "account_delete_complete",
          params: {
            grant: WELL_FORMED_GRANT,
            password: PASSWORD,
            ip_address: "192.0.2.17"
          },
          context: {}
        },
        {
          method: "account_delete_complete",
          params: {
            grant: "second-grant",
            password: CONFIRM_PASSWORD,
            ip_address: "192.0.2.18"
          },
          context
        }
      ])
    })
  })

  describe("email-token page loads", () => {
    test("all token and recovery pages load translated copy and prefilled forms", async () => {
      const forgot = await loadForgotPage(
        pageRequest("/-/forgot"),
        preload(signedInParent)
      )
      assert.equal(forgot.sent, false)
      assert.equal(forgot.forgotForm.valid, false)
      assert.equal(forgot.internationalization.error, "error")
      assert.equal(forgot.internationalization["password-recovery"], "password-recovery")

      const verify = await loadVerifyPage(
        pageRequest("/-/verify-email"),
        preload(signedInParent)
      )
      assert.equal(verify.sent, false)
      assert.equal(verify.recoverySent, false)
      assert.equal(verify.verifyForm.valid, false)
      assert.equal(verify.recoveryForm.valid, false)
      assert.equal(verify.internationalization.username, "username")

      const verifyToken = await loadVerifyTokenPage(
        pageRequest(`/-/verify-email/${WELL_FORMED_TOKEN}`),
        preload(signedInParent),
        WELL_FORMED_TOKEN
      )
      assert.equal(verifyToken.verified, false)
      assert.equal(verifyToken.verifyTokenForm.valid, true)
      assert.equal(verifyToken.verifyTokenForm.data.token, WELL_FORMED_TOKEN)
      assert.equal(
        verifyToken.internationalization["wiki-auth-verify-email-link.waiting"],
        "wiki-auth-verify-email-link.waiting"
      )

      const reset = await loadResetTokenPage(
        pageRequest(`/-/reset/${WELL_FORMED_TOKEN}`),
        preload(signedInParent),
        WELL_FORMED_TOKEN
      )
      assert.equal(reset.grant, null)
      assert.equal(reset.tokenForm.valid, true)
      assert.equal(reset.tokenForm.data.token, WELL_FORMED_TOKEN)
      assert.equal(reset.resetForm.valid, false)
      assert.equal(reset.internationalization["reset-password"], "reset-password")

      const deleteToken = await loadDeleteTokenPage(
        pageRequest(`/-/delete-account/${WELL_FORMED_TOKEN}`),
        preload(signedInParent),
        WELL_FORMED_TOKEN
      )
      assert.equal(deleteToken.grant, null)
      assert.equal(deleteToken.done, false)
      assert.equal(deleteToken.tokenForm.valid, true)
      assert.equal(deleteToken.tokenForm.data.token, WELL_FORMED_TOKEN)
      assert.equal(deleteToken.deleteForm.valid, false)
      assert.equal(deleteToken.internationalization.login, "login")

      const deleteAccount = await loadDeleteAccountPage(
        pageRequest("/-/delete-account"),
        preload(signedInParent)
      )
      assert.equal(deleteAccount.sent, false)
      assert.equal(deleteAccount.deleteForm.valid, true)
      assert.equal(deleteAccount.internationalization.email, "email")
    })

    test("delete-account load redirects anonymous and partially populated sessions", async () => {
      for (const parentData of [
        { locales: ["en"], user_session: null },
        { locales: ["en"], user_session: { user: {} } },
        { locales: ["en"] }
      ]) {
        await assert.rejects(
          loadDeleteAccountPage(pageRequest("/-/delete-account"), preload(parentData)),
          (error: { status?: number; location?: string }) =>
            error?.status === 303 && error?.location === "/-/login"
        )
        assert.equal(state.calls.length, 0)
      }
    })

    test("page loads require trusted site headers", async () => {
      await assert.rejects(
        loadForgotPage(
          new Request("https://wikijump.test/-/forgot"),
          preload(signedInParent)
        ),
        /Missing wws internal header 'X-Wikijump-Site-Slug'/
      )
      assert.equal(state.calls.length, 0)
    })
  })

  describe("forgot and verify email actions", () => {
    test("forgot action rejects invalid email and trims valid emails on issue", async () => {
      const invalid = await forgotAction(
        actionEvent(postRequest("/-/forgot", { email: "not an address" }))
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form.valid, false)
      assert.equal(state.calls.length, 0)

      const email = "  valid@example.test  "
      const valid = await forgotAction(actionEvent(postRequest("/-/forgot", { email })))
      assert.equal(valid.sent, true)
      assert.equal(valid.form.valid, true)
      assert.equal(valid.form.data.email, "valid@example.test")
      assert.deepEqual(state.calls, [
        {
          method: "password_reset_issue",
          params: {
            email: "valid@example.test",
            ip_address: "192.0.2.77"
          },
          context: {}
        }
      ])
    })

    test("forgot action maps password reset issue failures", async () => {
      state.handler = () => {
        throw backendError("reset issue unavailable")
      }
      const result = await forgotAction(
        actionEvent(postRequest("/-/forgot", { email: "valid@example.test" }))
      )
      assert.equal(result.status, 500)
      assert.equal(result.data.message, "reset issue unavailable")
      assert.equal(result.data.form.valid, true)
    })

    test("verify issue action validates email and maps failures", async () => {
      const invalid = await verifyIssueAction(
        actionEvent(postRequest("/-/verify-email?/issue", { email: "missing-at" }))
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form.valid, false)
      assert.equal(state.calls.length, 0)

      const valid = await verifyIssueAction(
        actionEvent(
          postRequest("/-/verify-email?/issue", { email: "  verify@example.test " })
        )
      )
      assert.equal(valid.sent, true)
      assert.deepEqual(state.calls, [
        {
          method: "email_verify_issue",
          params: {
            email: "verify@example.test",
            ip_address: "192.0.2.77"
          },
          context: {}
        }
      ])

      state.handler = () => {
        throw backendError("verify issue unavailable")
      }
      const failed = await verifyIssueAction(
        actionEvent(
          postRequest("/-/verify-email?/issue", { email: "verify@example.test" })
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.message, "verify issue unavailable")
    })

    test("verify recover action clears passwords on invalid, success, and failure paths", async () => {
      const invalid = await verifyRecoverAction(
        actionEvent(
          postRequest("/-/verify-email?/recover", {
            username: "Recovery User",
            password: PASSWORD,
            email: "invalid-email"
          })
        )
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form.valid, false)
      assert.equal(invalid.data.form.data.password, "")
      assert.doesNotMatch(JSON.stringify(invalid.data), new RegExp(PASSWORD))
      assert.equal(state.calls.length, 0)

      const valid = await verifyRecoverAction(
        actionEvent(
          postRequest("/-/verify-email?/recover", {
            username: "  Recovery User  ",
            password: PASSWORD,
            email: "  corrected@example.test "
          })
        )
      )
      assert.equal(valid.recoverySent, true)
      assert.equal(valid.form.data.password, "")
      assert.doesNotMatch(JSON.stringify(valid), new RegExp(PASSWORD))
      assert.deepEqual(state.calls, [
        {
          method: "email_verify_recover",
          params: {
            username: "Recovery User",
            password: PASSWORD,
            email: "corrected@example.test",
            ip_address: "192.0.2.77"
          },
          context: {}
        }
      ])

      state.handler = () => {
        throw backendError(`backend echoed ${PASSWORD}`)
      }
      const failed = await verifyRecoverAction(
        actionEvent(
          postRequest("/-/verify-email?/recover", {
            username: "Recovery User",
            password: PASSWORD,
            email: "corrected@example.test"
          })
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.form.data.password, "")
      assert.doesNotMatch(JSON.stringify(failed.data), new RegExp(PASSWORD))
      assert.match(failed.data.message, /backend echoed/)
    })

    test("verify redeem action validates form, rejects malformed tokens, succeeds, and maps failures", async () => {
      const invalid = await verifyRedeemAction(
        actionEvent(postRequest("/-/verify-email/nope", { token: "" }))
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form.valid, false)
      assert.equal(state.calls.length, 0)

      const malformed = await verifyRedeemAction(
        actionEvent(postRequest("/-/verify-email/nope", { token: "nope" }))
      )
      assert.equal(malformed.status, 400)
      assert.equal(malformed.data.message, "The email token is invalid or expired")
      assert.equal(malformed.data.form.data.token, "nope")
      assert.equal(state.calls.length, 0)

      const valid = await verifyRedeemAction(
        actionEvent(
          postRequest(`/-/verify-email/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(valid.verified, true)
      assert.deepEqual(state.calls, [
        {
          method: "email_verify_redeem",
          params: {
            token: WELL_FORMED_TOKEN,
            ip_address: "192.0.2.77"
          },
          context: {}
        }
      ])

      state.handler = () => {
        throw backendError("verify redeem unavailable")
      }
      const failed = await verifyRedeemAction(
        actionEvent(
          postRequest(`/-/verify-email/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.message, "verify redeem unavailable")
    })
  })

  describe("password reset actions", () => {
    const validPasswordPayload = {
      grant: WELL_FORMED_GRANT,
      password: PASSWORD,
      confirmPassword: PASSWORD
    }

    test("reset redeem action validates form, rejects malformed tokens, succeeds, and maps failures", async () => {
      const invalid = await resetRedeemAction(
        actionEvent(postRequest(`/-/reset/${WELL_FORMED_TOKEN}`, { token: "" }))
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form.valid, false)
      assert.equal(state.calls.length, 0)

      const malformed = await resetRedeemAction(
        actionEvent(postRequest("/-/reset/nope", { token: "nope" }))
      )
      assert.equal(malformed.status, 400)
      assert.equal(malformed.data.message, "The email token is invalid or expired")
      assert.equal(malformed.data.form.data.token, "nope")
      assert.equal(state.calls.length, 0)

      const valid = await resetRedeemAction(
        actionEvent(
          postRequest(`/-/reset/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(valid.grant, "grant-token")
      assert.deepEqual(state.calls, [
        {
          method: "password_reset_redeem",
          params: {
            token: WELL_FORMED_TOKEN,
            ip_address: "192.0.2.77"
          },
          context: {}
        }
      ])

      state.handler = () => {
        throw backendError("reset redeem unavailable")
      }
      const failed = await resetRedeemAction(
        actionEvent(
          postRequest(`/-/reset/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.message, "reset redeem unavailable")
    })

    test("reset complete action enforces password match and rejects malformed grants", async () => {
      const mismatch = await resetCompleteAction(
        actionEvent(
          postRequest(`/-/reset/${WELL_FORMED_TOKEN}?/setPassword`, {
            grant: WELL_FORMED_GRANT,
            password: PASSWORD,
            confirmPassword: `${PASSWORD}-different`
          })
        )
      )
      assert.equal(mismatch.status, 400)
      assert.equal(mismatch.data.form.valid, false)
      assert.equal(mismatch.data.form.data.password, "")
      assert.equal(mismatch.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(mismatch.data), new RegExp(PASSWORD))
      assert.equal(state.calls.length, 0)

      const malformed = await resetCompleteAction(
        actionEvent(
          postRequest("/-/reset/nope?/setPassword", {
            grant: "too-short",
            password: PASSWORD,
            confirmPassword: PASSWORD
          })
        )
      )
      assert.equal(malformed.status, 400)
      assert.equal(malformed.data.message, "The email token is invalid or expired")
      assert.equal(malformed.data.form.data.password, "")
      assert.equal(malformed.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(malformed.data), new RegExp(PASSWORD))
      assert.equal(state.calls.length, 0)
    })

    test("reset complete action sets the password, clears secrets, and maps failures", async () => {
      const valid = await resetCompleteAction(
        actionEvent(
          postRequest(`/-/reset/${WELL_FORMED_TOKEN}?/setPassword`, validPasswordPayload)
        )
      )
      assert.equal(valid.done, true)
      assert.equal(valid.sessions_revoked, 3)
      assert.equal(valid.form.data.password, "")
      assert.equal(valid.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(valid), new RegExp(PASSWORD))
      assert.deepEqual(state.calls, [
        {
          method: "password_reset_complete",
          params: {
            grant: WELL_FORMED_GRANT,
            new_password: PASSWORD,
            ip_address: "192.0.2.77"
          },
          context: {}
        }
      ])

      state.handler = () => {
        throw backendError(`reset complete echoed ${PASSWORD}`)
      }
      const failed = await resetCompleteAction(
        actionEvent(
          postRequest(`/-/reset/${WELL_FORMED_TOKEN}?/setPassword`, validPasswordPayload)
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.form.data.password, "")
      assert.equal(failed.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(failed.data), new RegExp(PASSWORD))
      assert.match(failed.data.message, /reset complete echoed/)
    })
  })

  describe("account delete actions", () => {
    const validDeletePayload = {
      grant: WELL_FORMED_GRANT,
      password: PASSWORD,
      confirmPassword: PASSWORD
    }
    const locals = {
      requestContext: { sessionToken: "fixture-session", siteId: 17 }
    }
    const sessionEvent = (request: Request, overrides: Record<string, unknown> = {}) =>
      actionEvent(request, { locals, ...overrides })
    const noCookieEvent = (request: Request) =>
      sessionEvent(request, { cookies: { get: () => undefined } })

    test("delete issue requires a session, binds actor context, and maps failures", async () => {
      const noCookie = await deleteIssueAction(
        noCookieEvent(postRequest("/-/delete-account", {}))
      )
      assert.equal(noCookie.status, 401)
      assert.equal(noCookie.data.message, "Authentication required.")
      assert.equal(state.calls.length, 0)

      state.handler = (method) => {
        if (method === "session_get") return null
        return undefined
      }
      const missingSession = await deleteIssueAction(
        sessionEvent(postRequest("/-/delete-account", {}))
      )
      assert.equal(missingSession.status, 401)
      assert.deepEqual(
        state.calls.map(({ method }) => method),
        ["session_get"]
      )

      state.calls = []
      state.handler = (method) => {
        if (method === "session_get") {
          return { user_id: 7, session_token: "fixture-session" }
        }
        return undefined
      }
      const success = await deleteIssueAction(
        sessionEvent(postRequest("/-/delete-account", {}))
      )
      assert.equal(success.sent, true)
      assert.deepEqual(state.calls, [
        {
          method: "session_get",
          params: ["fixture-session"],
          context: undefined
        },
        {
          method: "account_delete_issue",
          params: { ip_address: "192.0.2.77" },
          context: locals.requestContext
        }
      ])

      state.calls = []
      state.handler = (method) => {
        if (method === "session_get") return { user_id: 7 }
        if (method === "account_delete_issue") {
          throw backendError("delete issue unavailable")
        }
        return undefined
      }
      const failed = await deleteIssueAction(
        sessionEvent(postRequest("/-/delete-account", {}))
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.message, "delete issue unavailable")
    })

    test("delete redeem action validates token, session, success, and failures", async () => {
      const invalid = await deleteRedeemAction(
        noCookieEvent(
          postRequest(`/-/delete-account/${WELL_FORMED_TOKEN}`, { token: "" })
        )
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form.valid, false)
      assert.equal(state.calls.length, 0)

      const malformed = await deleteRedeemAction(
        noCookieEvent(postRequest("/-/delete-account/nope", { token: "nope" }))
      )
      assert.equal(malformed.status, 400)
      assert.equal(malformed.data.message, "The email token is invalid or expired")
      assert.equal(malformed.data.form.data.token, "nope")
      assert.equal(state.calls.length, 0)

      const noCookie = await deleteRedeemAction(
        noCookieEvent(
          postRequest(`/-/delete-account/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(noCookie.status, 401)
      assert.equal(noCookie.data.form.data.token, WELL_FORMED_TOKEN)
      assert.equal(state.calls.length, 0)

      state.handler = (method) => {
        if (method === "session_get") return null
        return undefined
      }
      const missingSession = await deleteRedeemAction(
        sessionEvent(
          postRequest(`/-/delete-account/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(missingSession.status, 401)
      assert.deepEqual(
        state.calls.map(({ method }) => method),
        ["session_get"]
      )

      state.calls = []
      state.handler = baseHandler
      const success = await deleteRedeemAction(
        sessionEvent(
          postRequest(`/-/delete-account/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(success.grant, "delete-grant")
      assert.deepEqual(state.calls, [
        {
          method: "session_get",
          params: ["fixture-session"],
          context: undefined
        },
        {
          method: "account_delete_redeem",
          params: {
            token: WELL_FORMED_TOKEN,
            ip_address: "192.0.2.77"
          },
          context: locals.requestContext
        }
      ])

      state.calls = []
      state.handler = (method) => {
        if (method === "session_get") return { user_id: 7 }
        if (method === "account_delete_redeem") {
          throw backendError("delete redeem unavailable")
        }
        return undefined
      }
      const failed = await deleteRedeemAction(
        sessionEvent(
          postRequest(`/-/delete-account/${WELL_FORMED_TOKEN}`, {
            token: WELL_FORMED_TOKEN
          })
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.message, "delete redeem unavailable")
    })

    test("delete complete action validates password match, grant, and session", async () => {
      const mismatch = await deleteCompleteAction(
        noCookieEvent(
          postRequest(`/-/delete-account/${WELL_FORMED_TOKEN}?/confirm`, {
            grant: WELL_FORMED_GRANT,
            password: PASSWORD,
            confirmPassword: `${PASSWORD}-different`
          })
        )
      )
      assert.equal(mismatch.status, 400)
      assert.equal(mismatch.data.form.valid, false)
      assert.equal(mismatch.data.form.data.password, "")
      assert.equal(mismatch.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(mismatch.data), new RegExp(PASSWORD))
      assert.equal(state.calls.length, 0)

      const malformed = await deleteCompleteAction(
        noCookieEvent(
          postRequest("/-/delete-account/nope?/confirm", {
            grant: "too-short",
            password: PASSWORD,
            confirmPassword: PASSWORD
          })
        )
      )
      assert.equal(malformed.status, 400)
      assert.equal(malformed.data.message, "The email token is invalid or expired")
      assert.equal(malformed.data.form.data.password, "")
      assert.equal(malformed.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(malformed.data), new RegExp(PASSWORD))
      assert.equal(state.calls.length, 0)

      const noCookie = await deleteCompleteAction(
        noCookieEvent(
          postRequest(
            `/-/delete-account/${WELL_FORMED_TOKEN}?/confirm`,
            validDeletePayload
          )
        )
      )
      assert.equal(noCookie.status, 401)
      assert.equal(noCookie.data.form.data.password, "")
      assert.equal(noCookie.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(noCookie.data), new RegExp(PASSWORD))
      assert.equal(state.calls.length, 0)
    })

    test("delete complete action deletes with session context and redacts failures", async () => {
      const success = await deleteCompleteAction(
        sessionEvent(
          postRequest(
            `/-/delete-account/${WELL_FORMED_TOKEN}?/confirm`,
            validDeletePayload
          )
        )
      )
      assert.equal(success.done, true)
      assert.equal(success.sessions_revoked, 2)
      assert.equal(success.form.data.password, "")
      assert.equal(success.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(success), new RegExp(PASSWORD))
      assert.deepEqual(state.calls, [
        {
          method: "session_get",
          params: ["fixture-session"],
          context: undefined
        },
        {
          method: "account_delete_complete",
          params: {
            grant: WELL_FORMED_GRANT,
            password: PASSWORD,
            ip_address: "192.0.2.77"
          },
          context: locals.requestContext
        }
      ])

      state.calls = []
      state.handler = (method) => {
        if (method === "session_get") return { user_id: 7 }
        if (method === "account_delete_complete") {
          throw backendError(`delete complete echoed ${PASSWORD}`)
        }
        return undefined
      }
      const failed = await deleteCompleteAction(
        sessionEvent(
          postRequest(
            `/-/delete-account/${WELL_FORMED_TOKEN}?/confirm`,
            validDeletePayload
          )
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data.form.data.password, "")
      assert.equal(failed.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(failed.data), new RegExp(PASSWORD))
      assert.match(failed.data.message, /delete complete echoed/)

      state.calls = []
      state.handler = (method) => {
        if (method === "session_get") return null
        return undefined
      }
      const missingSession = await deleteCompleteAction(
        sessionEvent(
          postRequest(
            `/-/delete-account/${WELL_FORMED_TOKEN}?/confirm`,
            validDeletePayload
          )
        )
      )
      assert.equal(missingSession.status, 401)
      assert.equal(missingSession.data.form.data.password, "")
      assert.equal(missingSession.data.form.data.confirmPassword, "")
      assert.doesNotMatch(JSON.stringify(missingSession.data), new RegExp(PASSWORD))
    })
  })
})
