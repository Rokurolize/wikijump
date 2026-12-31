import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import test, { after } from "node:test"
import { fileURLToPath } from "node:url"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const framerailRoot = fileURLToPath(new URL("..", import.meta.url))
process.chdir(framerailRoot)
const baseHooks = registerNodeTestModuleHooks()

let superValidateInterceptor: ((args: unknown[]) => Promise<unknown>) | null = null
const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

const overrideHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$lib/types") {
      return {
        url: dataModule(
          'export const UserType = { Regular: "regular", System: "system", Site: "site", Bot: "bot" };'
        ),
        shortCircuit: true
      }
    }
    if (specifier === "sveltekit-superforms") {
      return {
        url: dataModule(
          "export default class TestSvelteComponent {};" +
            "export const fail=()=>({});" +
            "export const withFiles=(value)=>value;" +
            "export const superValidate = (...args) => globalThis.__wjTestSuperValidate(...args);"
        ),
        shortCircuit: true
      }
    }
    return nextResolve(specifier, context)
  }
})

;(
  globalThis as unknown as {
    __wjTestSuperValidate: (...args: unknown[]) => Promise<unknown>
  }
).__wjTestSuperValidate = (...args: unknown[]) =>
  superValidateInterceptor
    ? superValidateInterceptor(args)
    : Promise.resolve({
        valid: true,
        data: {
          password: "",
          confirmPassword: "",
          challengeToken: "stale",
          challengeResponse: "42"
        }
      })

after(() => {
  overrideHooks.deregister()
  baseHooks.deregister()
})

const { client } = await import("../src/lib/server/deepwell/index.ts")
const { clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts")
const { load: loadDmca } =
  await import("../src/routes/(native)/[x+2d]/dmca/+page.server.ts")
const { load: loadContacts } =
  await import("../src/routes/(native)/[x+2d]/contacts/+page.server.ts")
const { loadLoginPage } = await import("../src/lib/server/load/login.ts")
const { loadRegisterPage, reloadRegistrationChallengeAction } =
  await import("../src/lib/server/load/register.ts")
const { load: loadRegisterRoute } =
  await import("../src/routes/(native)/[x+2d]/register/+page.server.ts")
const { loadClaimPage } = await import("../src/lib/server/load/claim.ts")
const { load: loadClaimRoute } =
  await import("../src/routes/(native)/[x+2d]/claim/+page.server.ts")
const { loadLogoutPage } = await import("../src/lib/server/load/logout.ts")
const {
  loadForgotPage,
  loadVerifyPage,
  loadVerifyTokenPage,
  loadResetTokenPage,
  loadDeleteAccountPage,
  loadDeleteTokenPage
} = await import("../src/lib/server/load/email-token.ts")

const createBarrier = (target: number) => {
  let arrived = 0
  let release!: () => void
  const promise = new Promise<void>((resolve) => {
    release = resolve
  })
  return {
    async arrive() {
      arrived += 1
      if (arrived >= target) {
        release()
        return
      }
      let timer: ReturnType<typeof setTimeout> | undefined
      try {
        await Promise.race([
          promise,
          new Promise<never>((_, reject) => {
            timer = setTimeout(
              () =>
                reject(
                  new Error(
                    `Expected ${target} concurrent operations, but only ${arrived} arrived`
                  )
                ),
              250
            )
          })
        ])
      } finally {
        if (timer) clearTimeout(timer)
      }
    },
    count: () => arrived
  }
}

const fullParent = {
  site: {
    site_id: 17,
    slug: "scp-wiki",
    name: "SCP Foundation",
    locale: "en"
  },
  site_settings: { theme: { name: "sigma-9" } },
  promoted_sites: [{ slug: "wanderers", name: "Wanderers", description: "Library" }],
  site_file_domain: "scp-wiki.wjfiles.test",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  license_kind: "cc-by-sa-3.0",
  license_html: null,
  locales: ["en"],
  user_session: { user: { user_id: 41, name: "Fixture User", slug: "fixture-user" } }
}

const makeParent =
  (overrides: Record<string, unknown> = {}) =>
  async () =>
    ({ ...structuredClone(fullParent), ...overrides }) as never

const siteRequest = (path: string) =>
  new Request(`https://wikijump.test${path}`, {
    headers: {
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": "scp-wiki"
    }
  })

const locals = { requestContext: { siteId: 17, sessionToken: "tok" } } as App.Locals

const DUPLICATED_LAYOUT_KEYS = [
  "site",
  "site_settings",
  "promoted_sites",
  "site_file_domain",
  "license_name",
  "license_url",
  "license_kind",
  "license_html",
  "user_session",
  "locales"
]

const withMockClient = async (
  handler: typeof client.request,
  run: () => Promise<void>
) => {
  const original = client.request.bind(client)
  clearTranslationCache()
  client.request = handler
  try {
    await run()
  } finally {
    client.request = original
    superValidateInterceptor = null
    clearTranslationCache()
  }
}

test("dmca load omits parent() and duplicated layout fields", () => {
  const result = loadDmca() as Record<string, unknown>
  assert.ok(Array.isArray(result.notices))
  assert.ok(Object.hasOwn(result, "externalArchiveUrl"))
  for (const key of DUPLICATED_LAYOUT_KEYS) {
    assert.equal(Object.hasOwn(result, key), false, key)
  }
})

test("contacts load redirects when anonymous, parallelizes translate and contact_list, and drops redundant fields", async () => {
  await assert.rejects(
    async () =>
      loadContacts({ parent: makeParent({ user_session: null }), locals } as never),
    (err: { status?: number; location?: string }) =>
      err.status === 303 && err.location === "/-/login"
  )

  const barrier = createBarrier(2)
  await withMockClient(
    async (method, params) => {
      if (method === "translate") {
        await barrier.arrive()
        const messages = (params as { messages: Record<string, unknown> }).messages
        assert.ok("contacts" in messages)
        return {
          contacts: "Contacts Translated",
          "contacts.list": "   ",
          "contacts.accept": "contacts.accept"
        }
      }
      if (method === "contact_list") {
        await barrier.arrive()
        return { contacts: [], incoming_requests: [], outgoing_requests: [] }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const result = (await loadContacts({
        parent: makeParent(),
        locals
      } as never)) as Record<string, unknown>
      assert.equal(barrier.count(), 2)
      assert.equal(Object.hasOwn(result, "internationalization"), false)
      for (const key of DUPLICATED_LAYOUT_KEYS) {
        assert.equal(Object.hasOwn(result, key), false, key)
      }
      const labels = result.contactLabels as Record<string, string>
      assert.equal(labels.contacts, "Contacts Translated")
      assert.equal(labels.list, "Contacts")
      assert.equal(labels.accept, "Accept")
      assert.deepEqual(result.contactList, {
        contacts: [],
        incoming_requests: [],
        outgoing_requests: []
      })
    }
  )
})

test("login load runs translate, mfa-code lookup, and superValidate concurrently without mutating cached translations", async () => {
  const barrier = createBarrier(3)
  let mainTranslateRef: Record<string, string> | null = null
  let requestedKeys: string[] = []
  await withMockClient(
    async (method, params) => {
      if (method === "translate") {
        const messages = (params as { messages: Record<string, unknown> }).messages
        if ("mfa-code" in messages) {
          await barrier.arrive()
          return { "mfa-code": "One-time code" }
        }
        requestedKeys = Object.keys(messages)
        await barrier.arrive()
        mainTranslateRef = Object.fromEntries(
          requestedKeys.map((key) => [key, `t:${key}`])
        )
        return mainTranslateRef
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      superValidateInterceptor = async () => {
        await barrier.arrive()
        return { valid: false, data: { nameOrEmail: "", password: "" } }
      }
      const result = await loadLoginPage(
        siteRequest("/-/login"),
        makeParent({ user_session: null })
      )
      assert.equal(barrier.count(), 3)
      assert.equal(result.isLoggedIn, false)
      assert.equal(result.internationalization["mfa-code"], "One-time code")
      assert.equal(Object.hasOwn(mainTranslateRef!, "mfa-code"), false)
      for (const dropped of ["forgot-password", "remember-me", "create-account"]) {
        assert.equal(requestedKeys.includes(dropped), false, dropped)
      }
    }
  )
})

test("register route redirects signed-in users before RPCs and overlaps load and reload operations", async () => {
  await withMockClient(
    async (method) => {
      throw new Error(`Unexpected RPC ${method} for signed-in redirect`)
    },
    async () => {
      await assert.rejects(
        loadRegisterRoute({
          request: siteRequest("/-/register"),
          parent: makeParent(),
          getClientAddress: () => "192.0.2.10"
        } as never),
        (err: { status?: number; location?: string }) =>
          err.status === 303 && err.location === "/"
      )
    }
  )

  const loadBarrier = createBarrier(3)
  let requestedKeys: string[] = []
  await withMockClient(
    async (method, params) => {
      if (method === "translate") {
        requestedKeys = Object.keys(
          (params as { messages: Record<string, unknown> }).messages
        )
        await loadBarrier.arrive()
        return Object.fromEntries(requestedKeys.map((key) => [key, `t:${key}`]))
      }
      if (method === "info") {
        await loadBarrier.arrive()
        return {
          registration_open: true,
          registration_mode: "open",
          registration_challenge_required: true
        }
      }
      if (method === "registration_challenge_issue") {
        return {
          token: "chal-1",
          operation: "add",
          left_operand: 1,
          right_operand: 2,
          expires_at: "2026-12-31T01:00:00Z"
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      superValidateInterceptor = async () => {
        await loadBarrier.arrive()
        return { valid: false, data: {} }
      }
      const data = await loadRegisterRoute({
        request: siteRequest("/-/register"),
        parent: makeParent({ user_session: null }),
        getClientAddress: () => "192.0.2.10"
      } as never)
      assert.equal(loadBarrier.count(), 3)
      assert.equal(requestedKeys.includes("register"), false)
      assert.equal(data.registrationOpen, true)
      assert.equal(data.registrationChallengeRequired, true)
      assert.equal(data.registrationChallenge?.token, "chal-1")
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { cancel: "Cancel" }
      if (method === "info") {
        return { registration_open: false, registration_challenge_required: false }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const closed = await loadRegisterPage(
        siteRequest("/-/register"),
        makeParent({ user_session: null }),
        "192.0.2.10"
      )
      assert.equal(closed.registrationMode, "closed")
      assert.equal(closed.registrationChallenge, null)
    }
  )

  const reloadBarrier = createBarrier(2)
  await withMockClient(
    async (method) => {
      if (method === "info") {
        await reloadBarrier.arrive()
        return {
          registration_open: true,
          registration_mode: "open",
          registration_challenge_required: true
        }
      }
      if (method === "registration_challenge_issue") {
        return {
          token: "chal-2",
          operation: "add",
          left_operand: 3,
          right_operand: 4,
          expires_at: "2026-12-31T01:00:00Z"
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      superValidateInterceptor = async () => {
        await reloadBarrier.arrive()
        return {
          valid: true,
          data: {
            password: "secret",
            confirmPassword: "secret",
            challengeToken: "old",
            challengeResponse: "7"
          }
        }
      }
      const result = await reloadRegistrationChallengeAction({
        request: siteRequest("/-/register"),
        getClientAddress: () => "192.0.2.10"
      } as never)
      assert.equal(reloadBarrier.count(), 2)
      assert.equal(result.registrationChallengeReloaded, true)
      assert.equal(result.registrationChallenge?.token, "chal-2")
      assert.equal(result.form.data.challengeToken, "")
      assert.equal(result.form.data.challengeResponse, "")
    }
  )
})

test("claim route redirects signed-in users before RPCs and overlaps translate with superValidate", async () => {
  await withMockClient(
    async (method) => {
      throw new Error(`Unexpected RPC ${method} for signed-in redirect`)
    },
    async () => {
      await assert.rejects(
        loadClaimRoute({
          request: siteRequest("/-/claim"),
          parent: makeParent(),
          url: new URL("https://wikijump.test/-/claim")
        } as never),
        (err: { status?: number; location?: string }) =>
          err.status === 303 && err.location === "/"
      )
    }
  )

  const barrier = createBarrier(2)
  let capturedSeed: unknown = null
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await barrier.arrive()
        return { email: "Email" }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      superValidateInterceptor = async (args) => {
        capturedSeed = args[0]
        await barrier.arrive()
        return { valid: false, data: args[0] }
      }
      const data = await loadClaimRoute({
        request: siteRequest("/-/claim"),
        parent: makeParent({ user_session: null }),
        url: new URL("https://wikijump.test/-/claim?token=%20abc123%20")
      } as never)
      assert.equal(barrier.count(), 2)
      assert.deepEqual(capturedSeed, { claimToken: "abc123", locale: ["en"] })
      assert.equal(data.isLoggedIn, false)

      clearTranslationCache()
      const plain = await loadClaimPage(
        siteRequest("/-/claim"),
        makeParent({ user_session: null }),
        new URL("https://wikijump.test/-/claim")
      )
      assert.deepEqual(capturedSeed, { claimToken: "", locale: ["en"] })
      assert.equal(plain.isLoggedIn, false)
    }
  )
})

test("email-token loaders overlap translate and superValidate and call parent() once on delete-account", async () => {
  const cases: Array<{
    name: string
    expectedParallel: number
    parentOverrides?: Record<string, unknown>
    run: (parent: () => Promise<never>) => Promise<unknown>
  }> = [
    {
      name: "forgot",
      expectedParallel: 2,
      run: (parent) => loadForgotPage(siteRequest("/-/forgot"), parent)
    },
    {
      name: "verify-email",
      expectedParallel: 3,
      run: (parent) => loadVerifyPage(siteRequest("/-/verify-email"), parent)
    },
    {
      name: "verify-email/[token]",
      expectedParallel: 2,
      run: (parent) =>
        loadVerifyTokenPage(
          siteRequest(`/-/verify-email/${"a".repeat(48)}`),
          parent,
          "a".repeat(48)
        )
    },
    {
      name: "reset/[token]",
      expectedParallel: 3,
      run: (parent) =>
        loadResetTokenPage(
          siteRequest(`/-/reset/${"a".repeat(48)}`),
          parent,
          "a".repeat(48)
        )
    },
    {
      name: "delete-account",
      expectedParallel: 2,
      run: (parent) => loadDeleteAccountPage(siteRequest("/-/delete-account"), parent)
    },
    {
      name: "delete-account/[token]",
      expectedParallel: 3,
      run: (parent) =>
        loadDeleteTokenPage(
          siteRequest(`/-/delete-account/${"a".repeat(48)}`),
          parent,
          "a".repeat(48)
        )
    }
  ]

  for (const entry of cases) {
    let parentCalls = 0
    const parent = async () => {
      parentCalls += 1
      return {
        ...structuredClone(fullParent),
        ...(entry.parentOverrides ?? {})
      } as never
    }
    const barrier = createBarrier(entry.expectedParallel)
    await withMockClient(
      async (method) => {
        if (method === "translate") {
          await barrier.arrive()
          return { send: "Send" }
        }
        throw new Error(`Unexpected RPC ${method} in ${entry.name}`)
      },
      async () => {
        superValidateInterceptor = async () => {
          await barrier.arrive()
          return { valid: false, data: {} }
        }
        await entry.run(parent)
        assert.equal(barrier.count(), entry.expectedParallel, entry.name)
        assert.equal(parentCalls, 1, `${entry.name} parent() calls`)
      }
    )
  }

  await assert.rejects(
    loadDeleteAccountPage(
      siteRequest("/-/delete-account"),
      makeParent({ user_session: null })
    ),
    (err: { status?: number; location?: string }) =>
      err.status === 303 && err.location === "/-/login"
  )
})

test("logout load omits unused cancel translation key", async () => {
  let requestedKeys: string[] = []
  await withMockClient(
    async (method, params) => {
      if (method === "translate") {
        requestedKeys = Object.keys(
          (params as { messages: Record<string, unknown> }).messages
        )
        return { logout: "Log out", "logout.toast": "Logged out" }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const result = await loadLogoutPage(siteRequest("/-/logout"), makeParent())
      assert.equal(result.isLoggedIn, true)
      assert.equal(requestedKeys.includes("cancel"), false)
      assert.equal(result.internationalization.logout, "Log out")
    }
  )
})
