import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, before, describe, test } from "node:test"
import { fileURLToPath } from "node:url"
import { safeParse } from "valibot"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"
import type { SsrModuleExport } from "./test-types.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
process.chdir(root)
registerNodeTestModuleHooks()
const moduleSuffix = process.execArgv.some((value) =>
  value.startsWith("--test-coverage-")
)
  ? ""
  : "?claim-user-coverage"

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

let superformsHooks: { deregister(): void } | undefined

const registerCoverageSuperforms = () => {
  superformsHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (
        specifier === "sveltekit-superforms" &&
        (context.parentURL?.includes(`/load/claim.ts${moduleSuffix}`) ||
          context.parentURL?.includes(`/load/user.ts${moduleSuffix}`))
      ) {
        return {
          url: dataModule(
            "export default class TestSvelteComponent {};" +
              "export const fail=(status,data)=>({status,data});" +
              "export const withFiles=(value)=>value;" +
              "export const superValidate=(...args)=>globalThis.__coverageSuperValidate(...args);"
          ),
          shortCircuit: true
        }
      }
      return nextResolve(specifier, context)
    }
  })
}

type CoverageForm = {
  id: string
  valid: boolean
  posted: boolean
  data: Record<string, unknown>
  errors?: Record<string, unknown>
}

const formFromRequest = async (
  input: unknown,
  schema?: unknown
): Promise<CoverageForm> => {
  if (!(input instanceof Request)) {
    const seed = (input ?? {}) as Record<string, unknown>
    if (schema) safeParse(schema as never, seed)
    return {
      id: "coverage-form",
      valid: false,
      posted: false,
      data: { ...seed }
    }
  }

  if (input.method !== "POST") {
    if (schema) safeParse(schema as never, { expectedUserRevision: 0 })
    return {
      id: "coverage-form",
      valid: false,
      posted: false,
      data: { expectedUserRevision: 0 }
    }
  }

  const fields = await input.formData()
  const isClaim = new URL(input.url).pathname === "/-/claim"
  if (isClaim) {
    const locale = fields.getAll("locale").map(String)
    const data = {
      claimToken: String(fields.get("claimToken") ?? ""),
      email: String(fields.get("email") ?? ""),
      password: String(fields.get("password") ?? ""),
      confirmPassword: String(fields.get("confirmPassword") ?? ""),
      leaveBlank: fields.get("leaveBlank")?.toString(),
      locale: locale.length > 0 ? locale : ["en"]
    }
    const valid =
      data.claimToken.trim().length > 0 &&
      data.email.includes("@") &&
      data.password.length >= 8 &&
      data.password === data.confirmPassword &&
      data.locale.length > 0 &&
      data.locale.every((value) =>
        ["en", "ja", "ko", "pl", "vi", "zh-Hans"].includes(value)
      )
    if (schema) safeParse(schema as never, data)
    return { id: "coverage-form", valid, posted: true, data }
  }

  const avatar = fields.get("avatar")
  const revision = Number(fields.get("expectedUserRevision") ?? NaN)
  const removeAvatar = fields.get("removeAvatar")
  const data = {
    expectedUserRevision: revision,
    name: fields.get("name")?.toString(),
    realName: fields.get("realName")?.toString(),
    email: fields.get("email")?.toString(),
    currentPassword: fields.get("currentPassword")?.toString(),
    avatar: avatar instanceof File ? avatar : undefined,
    removeAvatar:
      removeAvatar === null
        ? undefined
        : removeAvatar?.toString() === "true"
          ? true
          : removeAvatar?.toString() === "false"
            ? false
            : undefined,
    pronouns: fields.get("pronouns")?.toString(),
    birthday: fields.get("birthday")?.toString(),
    location: fields.get("location")?.toString(),
    website: fields.get("website")?.toString(),
    userPage: fields.get("userPage")?.toString(),
    biography: fields.get("biography")?.toString(),
    locales: fields.get("locales")?.toString()
  }
  if (schema) safeParse(schema as never, data)
  return {
    id: "coverage-form",
    valid: Number.isInteger(revision) && revision >= 0,
    posted: true,
    data
  }
}

;(
  globalThis as typeof globalThis & {
    __coverageSuperValidate: (...args: unknown[]) => Promise<CoverageForm>
  }
).__coverageSuperValidate = async (...args: unknown[]) =>
  formFromRequest(args[0], args[1])
const siteHeaders = {
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "coverage"
}

const siteRequest = (path: string, init?: RequestInit) =>
  new Request(`https://wikijump.test${path}`, { headers: siteHeaders, ...init })

const claimRequest = ({ leaveBlank = "" } = {}) => {
  const data = new FormData()
  data.set("claimToken", " claim-token ")
  data.set("email", "claim@example.invalid")
  data.set("password", "long-enough-password")
  data.set("confirmPassword", "long-enough-password")
  data.set("leaveBlank", leaveBlank)
  data.set("locale", "en")
  return siteRequest("/-/claim", { method: "POST", body: data })
}

const userRequest = ({
  removeAvatar,
  avatar,
  currentPassword = "current password",
  locales = "en_US, ja-JP"
}: {
  removeAvatar?: string
  avatar?: File
  currentPassword?: string
  locales?: string
} = {}) => {
  const data = new FormData()
  data.set("expectedUserRevision", "3")
  data.set("name", "Coverage User")
  data.set("realName", "Real Coverage User")
  data.set("email", "user@example.invalid")
  data.set("currentPassword", currentPassword)
  if (removeAvatar !== undefined) data.set("removeAvatar", removeAvatar)
  if (avatar) data.set("avatar", avatar, avatar.name)
  data.set("pronouns", "they/them")
  data.set("birthday", "2000-01-01")
  data.set("location", "Tokyo")
  data.set("website", "https://example.invalid")
  data.set("userPage", "coverage-user")
  data.set("biography", "Biography")
  data.set("locales", locales)
  return siteRequest("/-/user", { method: "POST", body: data })
}

const parentData = (overrides: Record<string, unknown> = {}) =>
  ({
    site: { slug: "coverage", name: "Coverage Site", locale: "en" },
    site_file_domain: "coverage.wjfiles.test",
    license_name: "CC BY-SA 4.0",
    license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
    license_kind: "standard",
    license_html: null,
    locales: ["en"],
    user_session: null,
    ...overrides
  }) as never

const user = {
  user_id: 41,
  user_type: "regular",
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-02T00:00:00Z",
  revision: 7,
  deleted_at: null,
  name: "Coverage User",
  slug: "coverage-user",
  avatar_s3_hash: [1, 2, 3],
  website: "https://example.invalid",
  user_page: "coverage-user",
  email: "user@example.invalid",
  email_verified_at: "2026-01-01T00:00:00Z",
  locales: ["en", "ja"],
  color_scheme: "system",
  font_preference: "default",
  no_redirect: false,
  desktop_notifications_enabled: true,
  notify_forum_replies: true,
  notification_display_mode: "subtle",
  forum_signature: "Signature",
  real_name: "Real Coverage User",
  pronouns: "they/them",
  birthday: "2000-01-01",
  location: "Tokyo",
  biography: "Biography",
  private_field: "must not be exposed"
}

describe("claim and user load coverage", () => {
  let previousWorkingDirectory: string
  let client: typeof import("../src/lib/server/deepwell/index.ts").client
  let originalClientRequest: typeof client.request
  let loadClaimPage: typeof import("../src/lib/server/load/claim.ts").loadClaimPage
  let claimAction: typeof import("../src/lib/server/load/claim.ts").claimAction
  let startProfileChallengeAction: typeof import("../src/lib/server/load/claim.ts").startProfileChallengeAction
  let verifyProfileChallengeAction: typeof import("../src/lib/server/load/claim.ts").verifyProfileChallengeAction
  let loadUser: typeof import("../src/lib/server/load/user.ts").loadUser
  let sanitizeUserData: typeof import("../src/lib/server/load/user.ts").sanitizeUserData
  let userEditAction: typeof import("../src/lib/server/load/user.ts").userEditAction
  let clearTranslationCache: typeof import("../src/lib/server/deepwell/translate.ts").clearTranslationCache

  before(async () => {
    previousWorkingDirectory = process.cwd()
    process.chdir(root)
    registerCoverageSuperforms()
    ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
    originalClientRequest = client.request.bind(client)
    ;({
      loadClaimPage,
      claimAction,
      startProfileChallengeAction,
      verifyProfileChallengeAction
    } = await import(`../src/lib/server/load/claim.ts${moduleSuffix}`))
    ;({ loadUser, sanitizeUserData, userEditAction } = await import(
      `../src/lib/server/load/user.ts${moduleSuffix}`
    ))
    ;({ clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts"))
  })

  after(async () => {
    if (client && originalClientRequest) client.request = originalClientRequest
    superformsHooks?.deregister()
    if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
  })

  const withClient = async (
    handler: Parameters<typeof client.request>[0] extends string
      ? typeof client.request
      : never,
    run: () => Promise<void>
  ) => {
    client.request = handler
    clearTranslationCache()
    try {
      await run()
    } finally {
      client.request = originalClientRequest
      clearTranslationCache()
    }
  }

  const runClaimAction = (event: unknown) =>
    claimAction(event as never) as Promise<SsrModuleExport>
  const runStartChallenge = (event: unknown) =>
    startProfileChallengeAction(event as never) as Promise<SsrModuleExport>
  const runVerifyChallenge = (event: unknown) =>
    verifyProfileChallengeAction(event as never) as Promise<SsrModuleExport>
  const runUserEditAction = (event: unknown) =>
    userEditAction(event as never) as Promise<SsrModuleExport>

  test("loads the claim page for anonymous and signed-in parents", async () => {
    await withClient(
      async (method, params) => {
        assert.equal(method, "translate")
        assert.ok(params.messages.email)
        return { email: "Email", password: "Password" }
      },
      async () => {
        const anonymous = await loadClaimPage(
          siteRequest("/-/claim"),
          async () => parentData(),
          new URL("https://wikijump.test/-/claim?token=%20abc123%20")
        )
        assert.equal(anonymous.isLoggedIn, false)
        assert.equal(anonymous.claimForm.data.claimToken, "abc123")
        assert.deepEqual(
          anonymous.userInterfaceLocales.map(({ value }) => value),
          ["en", "ja", "ko", "pl", "vi", "zh-Hans"]
        )

        const signedIn = await loadClaimPage(
          siteRequest("/-/claim"),
          async () => parentData({ user_session: { user: { user_id: 41 } } }),
          new URL("https://wikijump.test/-/claim")
        )
        assert.equal(signedIn.isLoggedIn, true)
        assert.equal(signedIn.claimForm.data.claimToken, "")
      }
    )
  })

  test("claim actions validate, trip the honeypot, activate, and redact failures", async () => {
    const address = () => "192.0.2.41"
    const event = (request: Request) => ({ request, getClientAddress: address })

    const invalid = await runClaimAction(
      event(siteRequest("/-/claim", { method: "POST", body: new FormData() })) as never
    )
    assert.equal(invalid.status, 400)

    const honeypot = await runClaimAction(
      event(claimRequest({ leaveBlank: "trap" })) as never
    )
    assert.equal(honeypot.status, 400)

    await withClient(
      async (method, params) => {
        if (method === "user_self_activate_from_wikidot") {
          assert.deepEqual(params, {
            claim_token: "claim-token",
            email: "claim@example.invalid",
            locales: ["en"],
            password: "long-enough-password",
            ip_address: "192.0.2.41"
          })
          return { ...user, slug: "activated-user" }
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const success = await runClaimAction(event(claimRequest()) as never)
        assert.equal(success.status, undefined)
        assert.equal(success.activatedSlug, "activated-user")
        assert.equal(success.isClaimed, true)
        assert.equal(success.form.data.password, "")
        assert.equal(success.form.data.confirmPassword, "")
      }
    )

    for (const [error, status] of [
      [{ code: 2100, message: "Already claimed", data: { detail: "private" } }, 400],
      [{ code: 5000, message: "Backend unavailable" }, 500]
    ] as const) {
      await withClient(
        async (method) => {
          assert.equal(method, "user_self_activate_from_wikidot")
          throw error
        },
        async () => {
          const result = await runClaimAction(event(claimRequest()) as never)
          assert.equal(result.status, status)
          assert.equal(result.data.form.data.password, "")
          assert.equal(result.data.form.data.confirmPassword, "")
          assert.match(result.data.message, /claimed|unavailable/u)
        }
      )
    }
  })

  test("profile challenge actions reject malformed input and map start/verify results", async () => {
    const event = (request: Request) => ({
      request,
      getClientAddress: () => "192.0.2.42"
    })
    for (const value of [undefined, "", "0", "-1", "3.5", "abc"]) {
      const data = new FormData()
      if (value !== undefined) data.set("wikidotUserId", value)
      const result = await runStartChallenge(
        event(siteRequest("/-/claim", { method: "POST", body: data })) as never
      )
      assert.equal(result.status, 400)
    }

    await withClient(
      async (method, params) => {
        if (method === "wikidot_claim_challenge_start") {
          assert.deepEqual(params, {
            wikidot_user_id: 123,
            proof_kind: "wikidot_profile_challenge",
            ip_address: "192.0.2.42"
          })
          return {
            token: "challenge-token",
            challenge_nonce: "nonce",
            wikidot_user_id: 123
          }
        }
        if (method === "wikidot_claim_challenge_verify") {
          assert.deepEqual(params, { token: "challenge-token", ip_address: "192.0.2.42" })
          return "wikidot_profile_challenge"
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const startData = new FormData()
        startData.set("wikidotUserId", " 123 ")
        assert.deepEqual(
          await runStartChallenge(
            event(siteRequest("/-/claim", { method: "POST", body: startData })) as never
          ),
          {
            challengeToken: "challenge-token",
            challengeNonce: "nonce",
            challengeWikidotUserId: 123
          }
        )

        const missing = await runVerifyChallenge(
          event(
            siteRequest("/-/claim", { method: "POST", body: new FormData() })
          ) as never
        )
        assert.equal(missing.status, 400)
        const verifyData = new FormData()
        verifyData.set("challengeToken", " challenge-token ")
        assert.deepEqual(
          await runVerifyChallenge(
            event(siteRequest("/-/claim", { method: "POST", body: verifyData })) as never
          ),
          { verifiedToken: "challenge-token", challengeVerified: true }
        )
      }
    )

    for (const action of [runStartChallenge, runVerifyChallenge]) {
      await withClient(
        async () => {
          throw new Error("challenge backend failed")
        },
        async () => {
          const data = new FormData()
          if (action === runStartChallenge) data.set("wikidotUserId", "123")
          else data.set("challengeToken", "token")
          const result = await action(
            event(siteRequest("/-/claim", { method: "POST", body: data })) as never
          )
          assert.equal(result.status, 500)
        }
      )
    }
  })

  test("sanitizes private user fields for self and public profile views", () => {
    const self = sanitizeUserData(user as never, false)
    assert.equal(self.email, user.email)
    assert.equal(self.biography, user.biography)
    assert.equal(Object.hasOwn(self, "private_field"), false)

    const publicData = sanitizeUserData(user as never, true)
    assert.equal(publicData.slug, user.slug)
    assert.equal(Object.hasOwn(publicData, "email"), false)
    assert.equal(Object.hasOwn(publicData, "private_field"), false)
  })

  test("loads self, public, redirected, missing, and imported profiles", async () => {
    const cookies = {
      get: (name: string) => (name === "wikijump_token" ? "session" : undefined)
    }
    const noCookies = { get: () => undefined }
    const votes = [
      {
        page_id: 10,
        page_slug: "page",
        page_title: "Page",
        value: 1,
        rating_system: "points",
        created_at: "2026-01-01T00:00:00Z"
      }
    ]
    const baseResponse = { type: "user_found", data: { user, sites: [], site_bans: [] } }

    await withClient(
      async (method, params) => {
        if (method === "user_view") return baseResponse
        if (method === "vote_list_user") return { votes, total: 1 }
        if (method === "translate") {
          return Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const self = await loadUser(
          siteRequest("/-/user?votesPage=1"),
          cookies as never,
          async () => parentData({ user_session: { user } })
        )
        assert.equal(self.view, "user_found")
        assert.equal(self.user?.email, user.email)
        assert.equal(self.voteHistory?.total, 1)
        assert.ok(self.userEditForm)

        const publicProfile = await loadUser(
          siteRequest("/-/user/coverage-user"),
          noCookies as never,
          async () => parentData({ user_session: { user: { user_id: 99 } } }),
          "coverage-user"
        )
        assert.equal(publicProfile.user?.email, undefined)
        assert.equal(publicProfile.voteHistory, undefined)
        assert.equal(Object.hasOwn(publicProfile, "userEditForm"), false)

        const selfBySlug = await loadUser(
          siteRequest("/-/user/coverage-user"),
          cookies as never,
          async () => parentData({ user_session: { user } }),
          "coverage-user"
        )
        assert.ok(selfBySlug.voteHistory)
        assert.equal(Object.hasOwn(selfBySlug, "userEditForm"), false)

        const ownWithoutCookie = await loadUser(
          siteRequest("/-/user"),
          noCookies as never,
          async () => parentData()
        )
        assert.ok(ownWithoutCookie.userEditForm)
      }
    )

    await withClient(
      async (method) => {
        if (method === "user_view") return { type: "user_found", data: { user } }
        if (method === "translate") return {}
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const sparseProfile = await loadUser(
          siteRequest("/-/user/coverage-user"),
          noCookies as never,
          async () => parentData(),
          "coverage-user"
        )
        assert.deepEqual(sparseProfile.sites, [])
        assert.deepEqual(sparseProfile.siteBans, [])
      }
    )

    await withClient(
      async (method) => {
        if (method === "user_view") return baseResponse
        if (method === "translate") return {}
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        await assert.rejects(
          loadUser(
            siteRequest("/-/user/old-name"),
            noCookies as never,
            async () => parentData(),
            "old-name"
          ),
          (error: { status?: number; location?: string }) =>
            error.status === 308 && error.location === "/-/user/coverage-user"
        )
      }
    )

    for (const [response, expectedStatus, username] of [
      [{ type: "user_missing" }, 404, "missing-user"],
      [
        { type: "user_found", data: { user: { ...user, user_type: "wikidot" } } },
        404,
        "imported-user"
      ]
    ] as const) {
      await withClient(
        async (method) => {
          if (method === "user_view") return response
          if (method === "translate") return {}
          throw new Error(`Unexpected RPC ${method}`)
        },
        async () => {
          await assert.rejects(
            loadUser(
              siteRequest(`/-/user/${username}`),
              noCookies as never,
              async () => parentData(),
              username
            ),
            (error: { status?: number; body?: { view?: string } }) =>
              error.status === expectedStatus && error.body?.view === "user_missing"
          )
        }
      )
    }

    await withClient(
      async (method) => {
        if (method === "user_view") return { type: "user_missing" }
        if (method === "translate") return {}
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        await assert.rejects(
          loadUser(siteRequest("/-/user"), noCookies as never, async () => parentData()),
          (error: { status?: number }) => error.status === 404
        )
      }
    )

    await withClient(
      async (method) => {
        if (method === "user_view") {
          return { type: "user_found", data: { user: { ...user, user_type: "wikidot" } } }
        }
        if (method === "translate") return {}
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        await assert.rejects(
          loadUser(siteRequest("/-/user"), noCookies as never, async () => parentData()),
          (error: { status?: number }) => error.status === 404
        )
      }
    )
  })

  test("reloads missing parent data for slug profiles", async () => {
    await withClient(
      async (method, params) => {
        if (method === "preload_view") {
          assert.equal(params.site_id, 17)
          return {
            site: { slug: "coverage", name: "Coverage Site", locale: "en" },
            site_settings: {},
            promoted_sites: [],
            site_file_domain: "coverage.wjfiles.test",
            license_name: "CC BY-SA 4.0",
            license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
            license_kind: "standard",
            license_html: null,
            user_session: null
          }
        }
        if (method === "user_view") return { type: "user_missing" }
        if (method === "translate") return {}
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        await assert.rejects(
          loadUser(
            siteRequest("/-/user/missing-user"),
            { get: () => undefined } as never,
            async () => ({ locales: ["en"] }) as never,
            "missing-user"
          ),
          (error: { status?: number }) => error.status === 404
        )
      }
    )
  })

  test("user edit action validates sessions, conflicts, updates revisions, and maps errors", async () => {
    const event = (request: Request, token?: string) => ({
      request,
      cookies: { get: (name: string) => (name === "wikijump_token" ? token : undefined) },
      getClientAddress: () => "192.0.2.43",
      locals: { requestContext: { siteId: 17, sessionToken: token } }
    })
    const invalidData = new FormData()
    invalidData.set("expectedUserRevision", "not-a-number")
    const invalid = await runUserEditAction(
      event(
        siteRequest("/-/user", { method: "POST", body: invalidData }),
        "session"
      ) as never
    )
    assert.equal(invalid.status, 400)

    const missingSession = await runUserEditAction(
      event(userRequest(), undefined) as never
    )
    assert.equal(missingSession.status, 401)

    await withClient(
      async (method) => {
        if (method === "session_get") return null
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const missingActionSession = await runUserEditAction(
          event(userRequest(), "session") as never
        )
        assert.equal(missingActionSession.status, 401)
      }
    )

    const file = new File([new Uint8Array([1, 2, 3])], "avatar.png", {
      type: "image/png"
    })
    await withClient(
      async (method) => {
        if (method === "session_get") return { user_id: 41 }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const conflict = await runUserEditAction(
          event(userRequest({ avatar: file, removeAvatar: "true" }), "session") as never
        )
        assert.equal(conflict.status, 400)
        assert.match(conflict.data.message, /not both/u)
      }
    )

    await withClient(
      async (method, params, context) => {
        if (method === "session_get") return { user_id: 41 }
        if (method === "user_edit") {
          assert.equal(params.user, 41)
          assert.equal(params.ip_address, "192.0.2.43")
          assert.equal(params.locales[0], "en-US")
          assert.equal(params.locales[1], "ja-JP")
          assert.deepEqual(context, { siteId: 17, sessionToken: "session" })
          return { ...user, revision: 9 }
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const success = await runUserEditAction(event(userRequest(), "session") as never)
        assert.equal(success.status, undefined)
        assert.equal(success.form.data.expectedUserRevision, 9)
      }
    )

    await withClient(
      async (method, params) => {
        if (method === "session_get") return { user_id: 41 }
        if (method === "user_edit") {
          assert.equal(Object.hasOwn(params, "current_password"), false)
          assert.equal(Object.hasOwn(params, "locales"), false)
          return { ...user, revision: 10 }
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const minimal = await runUserEditAction(
          event(userRequest({ currentPassword: "", locales: "" }), "session") as never
        )
        assert.equal(minimal.status, undefined)
      }
    )

    await withClient(
      async (method) => {
        if (method === "session_get") return { user_id: 41 }
        if (method === "user_edit") return { ...user, revision: "not-a-number" }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const unchangedRevision = await runUserEditAction(
          event(userRequest(), "session") as never
        )
        assert.equal(unchangedRevision.form.data.expectedUserRevision, 3)
      }
    )

    await withClient(
      async (method) => {
        if (method === "session_get") return { user_id: 41 }
        if (method === "user_edit") throw new Error("edit failed")
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const failed = await runUserEditAction(event(userRequest(), "session") as never)
        assert.equal(failed.status, 500)
        assert.equal(failed.data.message, "edit failed")
      }
    )
  })
})
