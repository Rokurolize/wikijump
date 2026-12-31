import type { JSONRPCParams, JSONRPCRequest } from "json-rpc-2.0"
import type { SsrModuleExport } from "./test-types.ts"
import type { UserType } from "../src/lib/types/user.ts"
import assert from "node:assert/strict"
import { after, before, describe, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

describe("Deepwell user and index coverage", () => {
  let previousWorkingDirectory: string
  let previousRpcToken: string | undefined
  let moduleHooks: ReturnType<typeof registerNodeTestModuleHooks>
  let client: typeof import("../src/lib/server/deepwell/index.ts").client
  let sendJsonRpcRequest: typeof import("../src/lib/server/deepwell/index.ts").sendJsonRpcRequest
  let deepwellRequestHeaders: typeof import("../src/lib/server/deepwell/index.ts").deepwellRequestHeaders
  let ping: typeof import("../src/lib/server/deepwell/index.ts").ping
  let status: typeof import("../src/lib/server/deepwell/index.ts").status
  let info: typeof import("../src/lib/server/deepwell/index.ts").info
  let userEdit: typeof import("../src/lib/server/deepwell/user/profile.ts").userEdit
  let userPasswordChange: typeof import("../src/lib/server/deepwell/user/profile.ts").userPasswordChange
  let userCreate: typeof import("../src/lib/server/deepwell/user/registration.ts").userCreate
  let wikidotClaimChallengeStart: typeof import("../src/lib/server/deepwell/user/registration.ts").wikidotClaimChallengeStart
  let wikidotClaimChallengeVerify: typeof import("../src/lib/server/deepwell/user/registration.ts").wikidotClaimChallengeVerify
  let userSelfActivateFromWikidot: typeof import("../src/lib/server/deepwell/user/registration.ts").userSelfActivateFromWikidot

  before(async () => {
    previousWorkingDirectory = process.cwd()
    previousRpcToken = process.env.DEEPWELL_RPC_TOKEN
    process.env.DEEPWELL_RPC_TOKEN = "0".repeat(64)
    moduleHooks = registerNodeTestModuleHooks()

    ;({ client, sendJsonRpcRequest, deepwellRequestHeaders, ping, status, info } =
      await import("../src/lib/server/deepwell/index.ts"))
    ;({ userEdit, userPasswordChange } =
      await import("../src/lib/server/deepwell/user/profile.ts"))
    ;({
      userCreate,
      wikidotClaimChallengeStart,
      wikidotClaimChallengeVerify,
      userSelfActivateFromWikidot
    } = await import("../src/lib/server/deepwell/user/registration.ts"))
  })

  after(async () => {
    if (moduleHooks) moduleHooks.deregister()
    if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
    if (previousRpcToken === undefined) delete process.env.DEEPWELL_RPC_TOKEN
    else process.env.DEEPWELL_RPC_TOKEN = previousRpcToken
  })

  test("serializes every user edit field and uploads an image avatar", async (t) => {
    const calls: JSONRPCParams[] = []
    const expected = { user_id: 42, name: "edited" }
    const originalRequest = client.request.bind(client)
    const originalFetch = globalThis.fetch
    t.after(() => {
      client.request = originalRequest
      globalThis.fetch = originalFetch
    })

    ;(client as SsrModuleExport).request = async (
      method: string,
      params: SsrModuleExport,
      context: SsrModuleExport
    ) => {
      calls.push({ method, params, context })
      if (method === "blob_upload") {
        return {
          pending_blob_id: "pending-avatar",
          presign_url: "https://upload.example.test/avatar"
        }
      }
      if (method === "user_edit") return expected
      throw new Error(`Unexpected Deepwell method ${method}`)
    }
    globalThis.fetch = async () => new Response(null, { status: 200 })

    const requestContext = { sessionToken: "edit-session", siteId: 17, page: "user" }
    const actual = await userEdit(
      42,
      "192.0.2.42",
      {
        expectedUserRevision: 8,
        name: "edited",
        email: "edited@example.test",
        currentPassword: "old-password",
        emailVerified: true,
        password: "new-password",
        locales: [" ja ", "en", "ja"],
        colorScheme: "dark",
        fontPreference: "default",
        noRedirect: true,
        desktopNotificationsEnabled: false,
        notifyForumReplies: true,
        messageEmailForwarding: "all",
        notificationDisplayMode: "standard",
        avatar: new File(["avatar"], "avatar.png", { type: "image/png" }),
        forumSignature: "signature",
        realName: "",
        pronouns: null,
        birthday: "2000-01-02",
        location: "Tokyo",
        biography: "Biography",
        website: "https://example.test",
        userPage: "user:edited",
        bypassFilter: true
      },
      requestContext
    )

    assert.deepEqual(actual, expected)
    assert.deepEqual(calls, [
      {
        method: "blob_upload",
        params: { user_id: 42, blob_size: 6, scope: "unscoped" },
        context: requestContext
      },
      {
        method: "user_edit",
        params: {
          user: 42,
          ip_address: "192.0.2.42",
          bypass_filter: true,
          name: "edited",
          email: "edited@example.test",
          email_verified: true,
          password: "new-password",
          color_scheme: "dark",
          font_preference: "default",
          no_redirect: true,
          desktop_notifications_enabled: false,
          notify_forum_replies: true,
          message_email_forwarding: "all",
          notification_display_mode: "standard",
          expected_user_revision: 8,
          current_password: "old-password",
          forum_signature: "signature",
          real_name: null,
          pronouns: null,
          location: "Tokyo",
          biography: "Biography",
          website: "https://example.test",
          user_page: "user:edited",
          birthday: "2000-01-02",
          locales: ["ja", "en"],
          avatar_uploaded_blob_id: "pending-avatar"
        },
        context: requestContext
      }
    ])
  })

  test("handles invalid optional edits and explicit avatar removal", async (t) => {
    const calls: JSONRPCParams[] = []
    const originalRequest = client.request.bind(client)
    t.after(() => {
      client.request = originalRequest
    })
    ;(client as SsrModuleExport).request = async (
      method: string,
      params: SsrModuleExport,
      context: SsrModuleExport
    ) => {
      calls.push({ method, params, context })
      return { user_id: 43 }
    }

    const invalidLocales = ["en", 7] as unknown as string[]
    const actual = await userEdit(
      43,
      "192.0.2.43",
      {
        birthday: "not-a-date",
        locales: invalidLocales,
        avatar: new File(["text"], "avatar.txt", { type: "text/plain" }),
        removeAvatar: true
      },
      {}
    )

    assert.deepEqual(actual, { user_id: 43 })
    assert.deepEqual(calls, [
      {
        method: "user_edit",
        params: {
          user: 43,
          ip_address: "192.0.2.43",
          bypass_filter: false,
          birthday: null,
          avatar_uploaded_blob_id: null
        },
        context: {}
      }
    ])
  })

  test("normalizes a null birthday and supports password changes", async (t) => {
    const calls: JSONRPCParams[] = []
    const originalRequest = client.request.bind(client)
    t.after(() => {
      client.request = originalRequest
    })
    ;(client as SsrModuleExport).request = async (
      method: string,
      params: SsrModuleExport,
      context: SsrModuleExport
    ) => {
      calls.push({ method, params, context })
      if (method === "user_password_change") {
        return { password_changed: true, other_sessions_revoked: 3 }
      }
      return { user_id: 44 }
    }

    assert.deepEqual(await userEdit(44, "192.0.2.44", { birthday: null }, undefined), {
      user_id: 44
    })
    assert.deepEqual(await userPasswordChange("old", "new", "192.0.2.44", undefined), {
      password_changed: true,
      other_sessions_revoked: 3
    })
    assert.deepEqual(calls, [
      {
        method: "user_edit",
        params: {
          user: 44,
          ip_address: "192.0.2.44",
          bypass_filter: false,
          birthday: null
        },
        context: undefined
      },
      {
        method: "user_password_change",
        params: {
          current_password: "old",
          new_password: "new",
          ip_address: "192.0.2.44"
        },
        context: undefined
      }
    ])
  })

  test("serializes registration and Wikidot claim operations", async (t) => {
    const calls: JSONRPCParams[] = []
    const originalRequest = client.request.bind(client)
    t.after(() => {
      client.request = originalRequest
    })
    ;(client as SsrModuleExport).request = async (
      method: string,
      params: SsrModuleExport
    ) => {
      calls.push({ method, params })
      if (method === "user_create") return { user_id: 50, slug: "new-user" }
      if (method === "wikidot_claim_challenge_start") {
        return {
          wikidot_user_id: 51,
          proof_kind: "wikidot_profile_challenge",
          token: "claim-token",
          challenge_nonce: "nonce",
          expires_at: "2030-01-01T00:00:00Z"
        }
      }
      if (method === "wikidot_claim_challenge_verify") return "staff_issued"
      if (method === "user_self_activate_from_wikidot") return { user_id: 52 }
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    assert.deepEqual(
      await userCreate({
        userType: "regular" as UserType,
        name: "New User",
        email: "new@example.test",
        locales: ["en"],
        color_scheme: "light",
        font_preference: "open-dyslexic",
        password: "password",
        ipAddress: "192.0.2.50",
        passcode: "PASSCODE",
        registrationProof: "proof",
        bypassFilter: true,
        bypassEmailVerification: true
      }),
      { user_id: 50, slug: "new-user" }
    )
    assert.deepEqual(
      await userCreate({
        userType: "system" as UserType,
        name: "Staff User",
        email: "staff@example.test",
        locales: [],
        password: "password",
        ipAddress: "192.0.2.51"
      }),
      { user_id: 50, slug: "new-user" }
    )
    assert.deepEqual(await wikidotClaimChallengeStart(51, "192.0.2.51"), {
      wikidot_user_id: 51,
      proof_kind: "wikidot_profile_challenge",
      token: "claim-token",
      challenge_nonce: "nonce",
      expires_at: "2030-01-01T00:00:00Z"
    })
    assert.equal(
      await wikidotClaimChallengeVerify("claim-token", "192.0.2.51"),
      "staff_issued"
    )
    assert.deepEqual(
      await userSelfActivateFromWikidot({
        claimToken: "claim-token",
        email: "new@example.test",
        locales: ["en", "ja"],
        password: "password",
        ipAddress: "192.0.2.52"
      }),
      { user_id: 52 }
    )

    assert.deepEqual(calls, [
      {
        method: "user_create",
        params: {
          user_type: "regular",
          name: "New User",
          email: "new@example.test",
          locales: ["en"],
          password: "password",
          ip_address: "192.0.2.50",
          passcode: "PASSCODE",
          registration_proof: "proof",
          bypass_filter: true,
          bypass_email_verification: true
        }
      },
      {
        method: "user_create",
        params: {
          user_type: "system",
          name: "Staff User",
          email: "staff@example.test",
          locales: [],
          password: "password",
          ip_address: "192.0.2.51",
          bypass_filter: false,
          bypass_email_verification: false
        }
      },
      {
        method: "wikidot_claim_challenge_start",
        params: {
          wikidot_user_id: 51,
          proof_kind: "wikidot_profile_challenge",
          ip_address: "192.0.2.51"
        }
      },
      {
        method: "wikidot_claim_challenge_verify",
        params: { token: "claim-token", ip_address: "192.0.2.51" }
      },
      {
        method: "user_self_activate_from_wikidot",
        params: {
          claim_token: "claim-token",
          email: "new@example.test",
          locales: ["en", "ja"],
          password: "password",
          ip_address: "192.0.2.52"
        }
      }
    ])
  })

  test("builds Deepwell request headers for all request-context forms", () => {
    assert.deepEqual(deepwellRequestHeaders(), {
      authorization: `Bearer ${"0".repeat(64)}`,
      "content-type": "application/json"
    })
    assert.deepEqual(
      deepwellRequestHeaders(
        {
          sessionToken: "session",
          siteId: 17,
          page: "category:page",
          localPageMutationActor: true
        },
        "Bearer explicit"
      ),
      {
        authorization: "Bearer explicit",
        "content-type": "application/json",
        "X-Deepwell-Session-Token": "session",
        "X-Deepwell-Site-Id": "17",
        "X-Deepwell-Page": "category:page",
        "X-Deepwell-Local-Page-Mutation-Actor": "-1"
      }
    )
    assert.deepEqual(deepwellRequestHeaders({ page: "日本語" }, "Bearer unicode"), {
      authorization: "Bearer unicode",
      "content-type": "application/json",
      "X-Deepwell-Page-Encoded": "%E6%97%A5%E6%9C%AC%E8%AA%9E"
    })
    assert.deepEqual(
      deepwellRequestHeaders({ sessionToken: "", siteId: 0, page: 0 }, "Bearer empty"),
      {
        authorization: "Bearer empty",
        "content-type": "application/json"
      }
    )
  })

  test("sends JSON-RPC responses and strips private error data", async (t) => {
    const originalReceive = client.receive.bind(client)
    const originalFetch = globalThis.fetch
    let received: SsrModuleExport
    t.after(() => {
      client.receive = originalReceive
      globalThis.fetch = originalFetch
    })
    ;(client as SsrModuleExport).receive = (response: SsrModuleExport) => {
      received = response
    }
    let requestUrl: RequestInfo | URL | undefined
    let requestInit: RequestInit | undefined
    globalThis.fetch = async (url, init) => {
      requestUrl = url
      requestInit = init
      return new Response(
        JSON.stringify({
          jsonrpc: "2.0",
          id: 7,
          error: { code: 4000, message: "private", data: { secret: true } }
        }),
        { headers: { "content-type": "application/json" } }
      )
    }

    const request: JSONRPCRequest = {
      jsonrpc: "2.0",
      id: 7,
      method: "ping",
      params: {}
    }
    await sendJsonRpcRequest(request, { sessionToken: "session", siteId: 17 }, 100)
    assert.equal(requestUrl, "http://localhost:2747/jsonrpc")
    assert.equal(requestInit?.method, "POST")
    assert.equal(requestInit?.redirect, "error")
    assert.deepEqual(JSON.parse(String(requestInit?.body)), request)
    assert.deepEqual(received, {
      jsonrpc: "2.0",
      id: 7,
      error: { code: 4000, message: "private" }
    })
  })

  test("preserves transport errors and converts aborts to timeout errors", async (t) => {
    const originalFetch = globalThis.fetch
    t.after(() => {
      globalThis.fetch = originalFetch
    })

    globalThis.fetch = async () => {
      throw new Error("network failure")
    }
    await assert.rejects(
      sendJsonRpcRequest({ jsonrpc: "2.0", id: 8, method: "ping", params: {} }, {}, 100),
      /network failure/u
    )

    globalThis.fetch = async (_url, init) =>
      await new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener("abort", () => {
          const error = new Error("aborted")
          error.name = "AbortError"
          reject(error)
        })
      })
    await assert.rejects(
      sendJsonRpcRequest({ jsonrpc: "2.0", id: 9, method: "ping", params: {} }, {}, 1),
      /DEEPWELL RPC transport timed out/u
    )
  })

  test("rejects non-OK transport responses and exposes service probes", async (t) => {
    const originalFetch = globalThis.fetch
    const originalRequest = client.request.bind(client)
    t.after(() => {
      globalThis.fetch = originalFetch
      client.request = originalRequest
    })
    globalThis.fetch = async () => new Response(null, { status: 503 })
    await assert.rejects(
      sendJsonRpcRequest({ jsonrpc: "2.0", id: 10, method: "ping", params: {} }, {}, 100),
      /DEEPWELL RPC transport returned HTTP 503/u
    )

    const calls: JSONRPCParams[] = []
    ;(client as SsrModuleExport).request = async (
      method: string,
      params: SsrModuleExport
    ) => {
      calls.push({ method, params })
      if (method === "status") return { ok: true }
      if (method === "info") return { hostname: "deepwell" }
      return null
    }
    await ping()
    assert.deepEqual(await status(), { ok: true })
    assert.deepEqual(await info(), { hostname: "deepwell" })
    assert.deepEqual(calls, [
      { method: "ping", params: {} },
      { method: "status", params: {} },
      { method: "info", params: {} }
    ])
  })
})
