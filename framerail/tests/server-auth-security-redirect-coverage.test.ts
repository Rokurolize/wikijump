import assert from "node:assert/strict"
import { after, afterEach, before, beforeEach, describe, test } from "node:test"

import { isRedirect } from "@sveltejs/kit"

import type { Cookies, RequestEvent } from "@sveltejs/kit"

import { crossSitePostResponse } from "../src/lib/server/cross-site-post.ts"
import { DEEPWELL_SESSION_INVALID } from "../src/lib/server/deepwell/public-error.ts"
import {
  DEFAULT_HCAPTCHA_VERIFY_URL,
  parseHCaptchaVerifyBody,
  readHCaptchaConfig,
  verifyHCaptchaToken
} from "../src/lib/server/hcaptcha.ts"
import {
  resolvePageRedirect,
  throwPageRedirect
} from "../src/lib/server/page-redirect.ts"
import {
  applyStaticSecurityHeaders,
  applyStaticSecurityHeadersToNodeResponse,
  isLoopbackOrigin,
  materializeSiteCsp,
  staticSecurityHeaderEntries
} from "../src/lib/server/security-headers.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type GetSessionModule = typeof import("../src/lib/server/auth/get-session.ts")
type LogoutModule = typeof import("../src/lib/server/load/logout.ts")
type DeepwellModule = typeof import("../src/lib/server/deepwell/index.ts")
type TranslateModule = typeof import("../src/lib/server/deepwell/translate.ts")

type EnvSnapshot = Record<string, string | undefined>

const snapshotEnv = (keys: readonly string[]): EnvSnapshot => {
  const snapshot: EnvSnapshot = {}
  for (const key of keys) snapshot[key] = process.env[key]
  return snapshot
}

const restoreEnv = (snapshot: EnvSnapshot) => {
  for (const [key, value] of Object.entries(snapshot)) {
    if (value === undefined) delete process.env[key]
    else process.env[key] = value
  }
}

const rpcError = (code: number, message = "rpc failure") =>
  Object.assign(new Error(message), { code })

const activeSession = (expiresAt: string) => ({
  session_token: "wj:session",
  user_id: 41,
  created_at: "2026-01-01T00:00:00.000Z",
  expires_at: expiresAt,
  ip_address: "192.0.2.10",
  user_agent: "Coverage-Agent/1.0",
  restricted: false
})

describe("server auth, security, and redirect coverage", () => {
  let moduleHooks: ReturnType<typeof registerNodeTestModuleHooks>
  let getSession: GetSessionModule
  let logoutModule: LogoutModule
  let client: DeepwellModule["client"]
  let clearTranslationCache: TranslateModule["clearTranslationCache"]
  let originalClientRequest: typeof client.request

  before(async () => {
    moduleHooks = registerNodeTestModuleHooks()
    ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
    ;({ clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts"))
    getSession = await import("../src/lib/server/auth/get-session.ts")
    logoutModule = await import("../src/lib/server/load/logout.ts")
  })

  after(() => {
    moduleHooks.deregister()
  })

  beforeEach(() => {
    originalClientRequest = client.request.bind(client)
    clearTranslationCache()
  })

  afterEach(() => {
    client.request = originalClientRequest
    clearTranslationCache()
  })

  describe("get-session", () => {
    type CookieWrite = {
      kind: "set" | "delete"
      name: string
      value?: string
      options?: Record<string, unknown>
    }

    const createCookieJar = (initial: Record<string, string> = {}) => {
      const jar = new Map(Object.entries(initial))
      const writes: CookieWrite[] = []
      const cookies = {
        get: (name: string) => jar.get(name),
        set: (name: string, value: string, options?: Record<string, unknown>) => {
          jar.set(name, value)
          writes.push({ kind: "set", name, value, options })
        },
        delete: (name: string, options?: Record<string, unknown>) => {
          jar.delete(name)
          writes.push({ kind: "delete", name, options })
        }
      } as unknown as Cookies
      return { cookies, jar, writes }
    }

    test("authGetSession forwards tokens and empty tokens to session_get", async () => {
      const calls: [string, unknown][] = []
      const session = activeSession("2099-01-01T00:00:00.000Z")
      client.request = async (method, params) => {
        calls.push([method, params])
        return session
      }

      assert.deepEqual(await getSession.authGetSession("wj:token"), session)
      assert.deepEqual(await getSession.authGetSession(undefined), session)
      assert.deepEqual(calls, [
        ["session_get", ["wj:token"]],
        ["session_get", [""]]
      ])
    })

    test("withAnonymousSessionFallback retries only invalid tokens once", async () => {
      const successSeen: (string | undefined)[] = []
      assert.equal(
        await getSession.withAnonymousSessionFallback("wj:token", async (token) => {
          successSeen.push(token)
          return "session"
        }),
        "session"
      )
      assert.deepEqual(successSeen, ["wj:token"])

      const fallbackSeen: (string | undefined)[] = []
      assert.equal(
        await getSession.withAnonymousSessionFallback("wj:bad", async (candidate) => {
          fallbackSeen.push(candidate)
          if (candidate === "wj:bad") throw rpcError(DEEPWELL_SESSION_INVALID)
          return "anonymous"
        }),
        "anonymous"
      )
      assert.deepEqual(fallbackSeen, ["wj:bad", undefined])

      const nonInvalidSeen: (string | undefined)[] = []
      await assert.rejects(
        () =>
          getSession.withAnonymousSessionFallback("wj:token", async (token) => {
            nonInvalidSeen.push(token)
            throw rpcError(5000, "backend failed")
          }),
        (error: { code?: number }) => error.code === 5000
      )
      assert.deepEqual(nonInvalidSeen, ["wj:token"])

      for (const token of [undefined, ""]) {
        const seen: (string | undefined)[] = []
        await assert.rejects(
          () =>
            getSession.withAnonymousSessionFallback(token, async (candidate) => {
              seen.push(candidate)
              throw rpcError(DEEPWELL_SESSION_INVALID)
            }),
          (error: { code?: number }) => error.code === DEEPWELL_SESSION_INVALID
        )
        assert.deepEqual(seen, [token])
      }
    })

    test("resolveCookieSessionToken handles absent, valid, stale, and invalid sessions", async () => {
      const requestUrl = "https://example.test/page"

      let calls = 0
      client.request = async () => {
        calls += 1
        return null
      }
      const absent = createCookieJar()
      assert.equal(
        await getSession.resolveCookieSessionToken(absent.cookies, requestUrl),
        undefined
      )
      assert.equal(calls, 0)
      assert.deepEqual(absent.writes, [])

      const expiresAt = "2099-01-01T00:00:00.000Z"
      client.request = async () => activeSession(expiresAt)
      const valid = createCookieJar({ wikijump_token: "wj:session" })
      assert.equal(
        await getSession.resolveCookieSessionToken(valid.cookies, requestUrl),
        "wj:session"
      )
      assert.deepEqual(
        valid.writes.map(({ kind, name, value }) => ({ kind, name, value })),
        [
          { kind: "set", name: "wikijump_token", value: "wj:session" },
          { kind: "set", name: "wikijump_token_expiry", value: expiresAt }
        ]
      )
      assert.equal(valid.writes[0]?.options?.expires instanceof Date, true)

      const synced = createCookieJar({
        wikijump_token: "wj:session",
        wikijump_token_expiry: expiresAt
      })
      assert.equal(
        await getSession.resolveCookieSessionToken(synced.cookies, requestUrl),
        "wj:session"
      )
      assert.deepEqual(synced.writes, [])

      client.request = async () => activeSession("2000-01-01T00:00:00.000Z")
      const expired = createCookieJar({ wikijump_token: "wj:session" })
      assert.equal(
        await getSession.resolveCookieSessionToken(expired.cookies, requestUrl),
        "wj:session"
      )
      assert.deepEqual(expired.writes, [])

      client.request = async () => null
      const missing = createCookieJar({
        wikijump_token: "wj:session",
        wikijump_token_expiry: expiresAt
      })
      assert.equal(
        await getSession.resolveCookieSessionToken(missing.cookies, requestUrl),
        undefined
      )
      assert.deepEqual(
        missing.writes.map(({ kind, name }) => ({ kind, name })),
        [
          { kind: "delete", name: "wikijump_token" },
          { kind: "delete", name: "wikijump_token_expiry" }
        ]
      )

      client.request = async () => {
        throw rpcError(DEEPWELL_SESSION_INVALID)
      }
      const invalid = createCookieJar({ wikijump_token: "wj:session" })
      assert.equal(
        await getSession.resolveCookieSessionToken(invalid.cookies, requestUrl),
        undefined
      )
      assert.equal(invalid.writes.length, 2)
      assert.ok(invalid.writes.every(({ kind }) => kind === "delete"))

      client.request = async () => {
        throw rpcError(5000, "backend failed")
      }
      const failing = createCookieJar({ wikijump_token: "wj:session" })
      await assert.rejects(
        () => getSession.resolveCookieSessionToken(failing.cookies, requestUrl),
        (error: { code?: number }) => error.code === 5000
      )
      assert.deepEqual(failing.writes, [])
    })
  })

  describe("logout", () => {
    const createLogoutCookies = (sessionToken?: string) => {
      const jar = new Map<string, string>()
      if (sessionToken !== undefined) jar.set("wikijump_token", sessionToken)
      const writes: { kind: "get" | "delete"; name: string; options?: unknown }[] = []
      const cookies = {
        get: (name: string) => {
          writes.push({ kind: "get", name })
          return jar.get(name)
        },
        delete: (name: string, options?: unknown) => {
          jar.delete(name)
          writes.push({ kind: "delete", name, options })
        }
      } as unknown as Cookies
      return { cookies, writes }
    }

    const requestEvent = (
      cookies: Cookies,
      url = "https://example.test/-/logout",
      acceptLanguage?: string
    ) =>
      ({
        cookies,
        request: new Request(url, {
          headers:
            acceptLanguage === undefined
              ? undefined
              : { "Accept-Language": acceptLanguage }
        })
      }) as unknown as RequestEvent

    test("loadLogoutPage reports anonymous sessions and echoed translations", async () => {
      const request = new Request("https://example.test/-/logout", {
        headers: {
          "X-Wikijump-Site-Id": "17",
          "X-Wikijump-Site-Slug": "scp-wiki"
        }
      })
      const result = await logoutModule.loadLogoutPage(
        request,
        async () =>
          ({
            locales: ["default"],
            user_session: null
          }) as never
      )
      assert.equal(result.isLoggedIn, false)
      assert.equal(result.internationalization.logout, "logout")
      assert.equal(result.internationalization["logout.toast"], "logout.toast")
    })

    test("logoutAction refuses requests without a session token", async () => {
      const { cookies } = createLogoutCookies()
      const seenLocales: string[][] = []
      client.request = async (method, params) => {
        assert.equal(method, "translate")
        seenLocales.push((params as { locales: string[] }).locales)
        return { "error-api.NOT_LOGGED_IN": "Please log in" }
      }

      const result = (await logoutModule.logoutAction(
        requestEvent(cookies, undefined, "fr, en;q=0.8")
      )) as { status: number; data: Record<string, unknown> }
      assert.equal(result.status, 400)
      assert.deepEqual(result.data, {
        message: "Please log in"
      })
      assert.deepEqual(seenLocales, [["fr", "en"]])
    })

    test("logoutAction deletes the cookie on success and invalid sessions", async () => {
      const calls: [string, unknown][] = []
      client.request = async (method, params) => {
        calls.push([method, params])
      }
      const success = createLogoutCookies("wj:token")
      assert.deepEqual(await logoutModule.logoutAction(requestEvent(success.cookies)), {
        success: true
      })
      assert.deepEqual(calls, [["logout", ["wj:token"]]])
      assert.deepEqual(
        success.writes.filter(({ kind }) => kind === "delete").map(({ name }) => name),
        ["wikijump_token", "wikijump_token_expiry"]
      )

      client.request = async () => {
        throw rpcError(DEEPWELL_SESSION_INVALID)
      }
      const invalid = createLogoutCookies("wj:stale")
      assert.deepEqual(await logoutModule.logoutAction(requestEvent(invalid.cookies)), {
        success: true
      })
      assert.equal(invalid.writes.filter(({ kind }) => kind === "delete").length, 2)
    })

    test("logoutAction maps other logout failures through failForActionError", async () => {
      client.request = async () => {
        throw rpcError(3106, "Permission denied")
      }
      const { cookies, writes } = createLogoutCookies("wj:token")
      const result = (await logoutModule.logoutAction(requestEvent(cookies))) as {
        status: number
        data: Record<string, unknown>
      }
      assert.equal(result.status, 403)
      assert.equal(result.data.message, "Permission denied")
      assert.equal(
        writes.some(({ kind }) => kind === "delete"),
        false
      )
    })
  })

  describe("hcaptcha", () => {
    const envKeys = [
      "HCAPTCHA_SITE_KEY",
      "HCAPTCHA_SECRET_KEY",
      "HCAPTCHA_VERIFY_URL",
      "OFFLINE_LOCK"
    ] as const
    let savedEnv: EnvSnapshot
    let originalFetch: typeof fetch

    beforeEach(() => {
      savedEnv = snapshotEnv(envKeys)
      originalFetch = globalThis.fetch
    })

    afterEach(() => {
      restoreEnv(savedEnv)
      globalThis.fetch = originalFetch
    })

    test("reads configuration defaults, trimming, and fallback verify URL", () => {
      assert.deepEqual(readHCaptchaConfig({}), {
        enabled: false,
        siteKey: "",
        secretKey: "",
        verifyUrl: DEFAULT_HCAPTCHA_VERIFY_URL
      })
      assert.deepEqual(
        readHCaptchaConfig({
          HCAPTCHA_SITE_KEY: " site-key ",
          HCAPTCHA_SECRET_KEY: " secret-key ",
          HCAPTCHA_VERIFY_URL: "   "
        }),
        {
          enabled: true,
          siteKey: "site-key",
          secretKey: "secret-key",
          verifyUrl: DEFAULT_HCAPTCHA_VERIFY_URL
        }
      )
      assert.equal(
        readHCaptchaConfig({
          HCAPTCHA_SITE_KEY: "site-key",
          HCAPTCHA_SECRET_KEY: "secret-key",
          HCAPTCHA_VERIFY_URL: " https://verify.example/path "
        }).verifyUrl,
        "https://verify.example/path"
      )
      assert.equal(readHCaptchaConfig({ HCAPTCHA_SITE_KEY: "site-key" }).enabled, false)
      assert.equal(
        readHCaptchaConfig({ HCAPTCHA_SECRET_KEY: "secret-key" }).enabled,
        false
      )

      process.env.HCAPTCHA_SITE_KEY = " env-site "
      process.env.HCAPTCHA_SECRET_KEY = " env-secret "
      delete process.env.HCAPTCHA_VERIFY_URL
      const fromProcess = readHCaptchaConfig()
      assert.equal(fromProcess.enabled, true)
      assert.equal(fromProcess.siteKey, "env-site")
      assert.equal(fromProcess.secretKey, "env-secret")
      assert.equal(fromProcess.verifyUrl, DEFAULT_HCAPTCHA_VERIFY_URL)
    })

    test("parses malformed and mixed hCaptcha verification bodies", () => {
      for (const raw of [null, undefined, "text", 42, false]) {
        assert.deepEqual(parseHCaptchaVerifyBody(raw), {
          ok: false,
          errorCodes: ["invalid-json"]
        })
      }
      assert.deepEqual(parseHCaptchaVerifyBody({ success: true }), {
        ok: true,
        errorCodes: []
      })
      assert.deepEqual(
        parseHCaptchaVerifyBody({
          success: false,
          "error-codes": ["invalid-input-response", 7, null, "timeout"]
        }),
        { ok: false, errorCodes: ["invalid-input-response", "timeout"] }
      )
      assert.deepEqual(
        parseHCaptchaVerifyBody({ success: "true", "error-codes": "not-an-array" }),
        { ok: false, errorCodes: [] }
      )
    })

    test("skips verification when disabled, missing, or offline", async () => {
      assert.deepEqual(
        await verifyHCaptchaToken("token", "203.0.113.5", readHCaptchaConfig({})),
        { ok: true, skipped: true, errorCodes: [] }
      )

      for (const key of envKeys) delete process.env[key]
      assert.deepEqual(await verifyHCaptchaToken(null), {
        ok: true,
        skipped: true,
        errorCodes: []
      })

      const enabled = readHCaptchaConfig({
        HCAPTCHA_SITE_KEY: "site-key",
        HCAPTCHA_SECRET_KEY: "secret-key"
      })
      for (const token of [null, undefined, "", "   "]) {
        assert.deepEqual(await verifyHCaptchaToken(token, null, enabled), {
          ok: false,
          errorCodes: ["missing-input-response"]
        })
      }

      process.env.OFFLINE_LOCK = "1"
      let called = false
      globalThis.fetch = (async () => {
        called = true
        return new Response(JSON.stringify({ success: true }), { status: 200 })
      }) as typeof fetch
      assert.deepEqual(await verifyHCaptchaToken(" token ", null, enabled), {
        ok: true,
        skipped: true,
        errorCodes: []
      })
      assert.equal(called, false)
    })

    test("posts verification bodies, handles remote IP, and maps HTTP failures", async () => {
      delete process.env.OFFLINE_LOCK
      const enabled = readHCaptchaConfig({
        HCAPTCHA_SITE_KEY: "site-key",
        HCAPTCHA_SECRET_KEY: "secret-key"
      })
      const requests: { url: string; body: URLSearchParams; init?: RequestInit }[] = []
      const fetchStub = (async (input: string | URL | Request, init?: RequestInit) => {
        assert.ok(init?.body instanceof URLSearchParams)
        requests.push({ url: String(input), body: init.body, init })
        return new Response(
          JSON.stringify({
            success: false,
            "error-codes": ["invalid-input-response"]
          }),
          { status: 200 }
        )
      }) as typeof fetch

      assert.deepEqual(
        await verifyHCaptchaToken("  token-1  ", " 203.0.113.5 ", enabled, fetchStub),
        { ok: false, errorCodes: ["invalid-input-response"] }
      )
      assert.equal(requests.length, 1)
      assert.equal(requests[0]!.url, DEFAULT_HCAPTCHA_VERIFY_URL)
      assert.equal(requests[0]!.init?.method, "POST")
      assert.deepEqual(requests[0]!.init?.headers, {
        "content-type": "application/x-www-form-urlencoded"
      })
      assert.equal(requests[0]!.body.get("secret"), "secret-key")
      assert.equal(requests[0]!.body.get("response"), "token-1")
      assert.equal(requests[0]!.body.get("remoteip"), "203.0.113.5")

      for (const remoteIp of [undefined, null, "   "]) {
        const result = await verifyHCaptchaToken("token-2", remoteIp, enabled, fetchStub)
        assert.equal(result.ok, false)
        assert.equal(requests.at(-1)!.body.has("remoteip"), false)
      }

      const failingFetch = (async () =>
        new Response("unavailable", { status: 503 })) as typeof fetch
      assert.deepEqual(
        await verifyHCaptchaToken("token-3", null, enabled, failingFetch),
        { ok: false, errorCodes: ["http-503"] }
      )
    })

    test("uses the production config and fetch defaults", async () => {
      delete process.env.OFFLINE_LOCK
      process.env.HCAPTCHA_SITE_KEY = "site-key"
      process.env.HCAPTCHA_SECRET_KEY = "secret-key"
      const calls: { url: string; body: URLSearchParams }[] = []
      globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
        assert.ok(init?.body instanceof URLSearchParams)
        calls.push({ url: String(input), body: init.body })
        return new Response(JSON.stringify({ success: true }), { status: 200 })
      }) as typeof fetch

      assert.deepEqual(await verifyHCaptchaToken(" direct-token "), {
        ok: true,
        errorCodes: []
      })
      assert.equal(calls.length, 1)
      assert.equal(calls[0]!.url, DEFAULT_HCAPTCHA_VERIFY_URL)
      assert.equal(calls[0]!.body.get("secret"), "secret-key")
      assert.equal(calls[0]!.body.get("response"), "direct-token")
    })
  })

  describe("page-redirect", () => {
    const captureRedirect = (run: () => never) => {
      try {
        run()
        assert.fail("expected a SvelteKit redirect")
      } catch (thrown) {
        assert.ok(isRedirect(thrown))
        return thrown
      }
    }

    test("throwPageRedirect preserves external and relative targets", () => {
      const external = captureRedirect(() =>
        throwPageRedirect({
          status: 301,
          location: "https://example.test/target"
        })
      )
      assert.equal(external.status, 301)
      assert.equal(external.location, "https://example.test/target")

      const relative = captureRedirect(() =>
        throwPageRedirect({ status: 302, location: "/target" })
      )
      assert.equal(relative.status, 302)
      assert.equal(relative.location, "/target")
    })

    test("canonical redirects handle queries, missing extras, and bad URLs", () => {
      assert.deepEqual(
        resolvePageRedirect(
          { redirect_page: "canonical", redirect_kind: null },
          "source",
          "history",
          "https://example.test/source?view=history"
        ),
        { status: 301, location: "/canonical/history?view=history" }
      )
      assert.deepEqual(
        resolvePageRedirect(
          { redirect_page: "canonical", redirect_kind: undefined },
          "source",
          undefined,
          "https://example.test/source"
        ),
        { status: 301, location: "/canonical" }
      )
      assert.deepEqual(
        resolvePageRedirect(
          { redirect_page: "canonical" },
          "source",
          "",
          "https://example.test/source"
        ),
        { status: 301, location: "/canonical" }
      )
      assert.deepEqual(
        resolvePageRedirect(
          { redirect_page: "canonical" },
          "source",
          "history",
          "not a url"
        ),
        { status: 301, location: "/canonical/history" }
      )
      assert.equal(
        resolvePageRedirect(
          { redirect_page: null },
          "source",
          undefined,
          "https://example.test/source"
        ),
        null
      )
      assert.equal(
        resolvePageRedirect(
          { redirect_page: "" },
          "source",
          undefined,
          "https://example.test/source"
        ),
        null
      )
      assert.equal(
        resolvePageRedirect(
          { redirect_page: "target", redirect_kind: "unknown" as never },
          "source",
          undefined,
          "https://example.test/source"
        ),
        null
      )
    })

    test("wikidot module redirects fail closed on malformed and unsafe targets", () => {
      const base = "https://example.test/source"
      const resolve = (
        location: string,
        extra: string | null | undefined = undefined,
        requestUrl = base
      ) =>
        resolvePageRedirect(
          { redirect_page: location, redirect_kind: "wikidot_module" },
          "source",
          extra,
          requestUrl
        )

      assert.equal(resolve("/target", undefined, "not a url"), null)
      assert.equal(resolve("/target", undefined, "ftp://example.test/source"), null)
      assert.equal(resolve("https://user@example.test/target"), null)
      assert.equal(resolve("https://user:secret@example.test/target"), null)
      assert.equal(resolve("https://example.test/bad%ZZ"), null)
      assert.equal(resolve("/", "//[bad"), null)
      assert.equal(resolve("/", "//evil.test"), null)
      assert.equal(resolve("//evil.test/path"), null)
      assert.equal(resolve("/bad\\path"), null)
      assert.equal(resolve("/target\r\nInjected: 1"), null)
      // eslint-disable-next-line no-script-url -- negative fixture must exercise script URL rejection
      assert.equal(resolve("javascript:alert(1)"), null)
      assert.equal(resolve("/base/", "\\evil"), null)
      assert.equal(resolve("/base/", "bad\x00path"), null)
      assert.equal(resolve("/source"), null)
      assert.deepEqual(resolve("/source?view=1"), {
        status: 301,
        location: "/source?view=1"
      })
    })

    test("wikidot module redirects append route extras only in safe shapes", () => {
      const resolve = (
        location: string,
        extra: string | null | undefined,
        requestUrl = "https://example.test/source"
      ) =>
        resolvePageRedirect(
          { redirect_page: location, redirect_kind: "wikidot_module" },
          "source",
          extra,
          requestUrl
        )

      assert.deepEqual(resolve("/base/", "mapped/file.html"), {
        status: 301,
        location: "/base/mapped/file.html"
      })
      assert.deepEqual(resolve("http://www.example.com/base/", "mapped/file.html"), {
        status: 301,
        location: "http://www.example.com/base/mapped/file.html"
      })
      assert.deepEqual(resolve("/base/", "next?view=1"), {
        status: 301,
        location: "/base/"
      })
      assert.deepEqual(resolve("/base/", "next#part"), {
        status: 301,
        location: "/base/"
      })
      assert.deepEqual(resolve("/base/?view=1", "next"), {
        status: 301,
        location: "/base/?view=1"
      })
      assert.deepEqual(resolve("/base/#part", "next"), {
        status: 301,
        location: "/base/#part"
      })
      assert.deepEqual(resolve("/base/", ""), {
        status: 301,
        location: "/base/"
      })
      assert.deepEqual(resolve("/base/", undefined), {
        status: 301,
        location: "/base/"
      })
    })

    test("random helper redirects validate slugs and handle malformed URLs", () => {
      const requestUrl = "https://example.test/random:random-page?view=1"
      const resolve = (slug: string, url = requestUrl) =>
        resolvePageRedirect(
          { redirect_page: slug, redirect_kind: "random_helper" },
          "random:random-page",
          undefined,
          url
        )

      assert.deepEqual(resolve("scp-4890"), {
        status: 302,
        location: "/scp-4890?view=1"
      })
      assert.deepEqual(resolve("scp-4890", "https://example.test/random:random-page"), {
        status: 302,
        location: "/scp-4890"
      })
      assert.equal(resolve("scp-1", "not a url"), null)
      assert.equal(resolve("scp-1", "https://example.test/scp%2D1"), null)
      assert.equal(resolve("scp-1", "https://example.test/scp-1"), null)
      for (const slug of [
        "",
        "scp 4890",
        "scp\t4890",
        "scp\x7f4890",
        "/leading",
        "//evil.test",
        "https://evil.test",
        "scp-4890?view=1",
        "scp-4890#part",
        "back\\slash"
      ]) {
        assert.equal(resolve(slug), null, slug)
      }
    })
  })

  describe("security-headers", () => {
    const envKeys = [
      "FRAMERAIL_ENV",
      "NODE_ENV",
      "WIKIJUMP_ENABLE_HSTS",
      "ENABLE_HSTS",
      "WIKIJUMP_HTTPS_PORT",
      "WIKIJUMP_MAIN_DOMAIN",
      "WIKIJUMP_FILES_DOMAIN"
    ] as const
    let savedEnv: EnvSnapshot

    beforeEach(() => {
      savedEnv = snapshotEnv(envKeys)
      for (const key of envKeys) delete process.env[key]
    })

    afterEach(() => {
      restoreEnv(savedEnv)
    })

    test("HSTS defaults and environment overrides behave per deployment", () => {
      const headerNames = (environment: "local" | "dev" | "prod") =>
        staticSecurityHeaderEntries(environment).map(([name]) => name)

      assert.equal(headerNames("local").includes("strict-transport-security"), false)
      assert.equal(headerNames("dev").includes("strict-transport-security"), true)
      assert.equal(headerNames("prod").includes("strict-transport-security"), true)
      assert.equal(
        staticSecurityHeaderEntries().some(
          ([name]) => name === "strict-transport-security"
        ),
        true
      )

      for (const value of ["false", "0", "no", " FALSE "]) {
        process.env.WIKIJUMP_ENABLE_HSTS = value
        assert.equal(
          headerNames("prod").includes("strict-transport-security"),
          false,
          value
        )
      }
      for (const value of ["true", "1", "yes", " YES "]) {
        process.env.WIKIJUMP_ENABLE_HSTS = value
        assert.equal(
          headerNames("prod").includes("strict-transport-security"),
          true,
          value
        )
      }
      process.env.WIKIJUMP_ENABLE_HSTS = "unexpected"
      assert.equal(headerNames("prod").includes("strict-transport-security"), true)

      delete process.env.WIKIJUMP_ENABLE_HSTS
      process.env.ENABLE_HSTS = "no"
      assert.equal(headerNames("prod").includes("strict-transport-security"), false)
      process.env.ENABLE_HSTS = "yes"
      assert.equal(headerNames("prod").includes("strict-transport-security"), true)

      process.env.WIKIJUMP_ENABLE_HSTS = ""
      process.env.ENABLE_HSTS = "no"
      assert.equal(headerNames("prod").includes("strict-transport-security"), true)
    })

    test("email token paths and Wikidot frames apply to fetch responses", () => {
      for (const pathname of [
        "/-/forgot",
        "/-/verify-email",
        "/-/delete-account",
        "/-/reset/token",
        "/-/verify-email/token",
        "/-/delete-account/token"
      ]) {
        const response = new Response("ok")
        applyStaticSecurityHeaders(response, pathname, "scp-wiki", "local")
        assert.equal(response.headers.get("cache-control"), "no-store", pathname)
        assert.equal(response.headers.get("referrer-policy"), "no-referrer", pathname)
      }

      process.env.FRAMERAIL_ENV = "local"
      const ordinary = new Response("ok")
      applyStaticSecurityHeaders(ordinary, "/some-page")
      assert.equal(ordinary.headers.get("cache-control"), null)
      assert.equal(ordinary.headers.get("x-frame-options"), "DENY")
      assert.equal(ordinary.headers.get("strict-transport-security"), null)

      const prod = new Response("ok")
      applyStaticSecurityHeaders(prod, "/some-page", "scp-wiki", "prod")
      assert.equal(
        prod.headers.get("strict-transport-security"),
        "max-age=31536000; includeSubDomains"
      )

      const styleFrame = new Response("ok")
      applyStaticSecurityHeaders(
        styleFrame,
        "/-/wikidot-interwiki/styleFrame.html",
        "scp-wiki",
        "local"
      )
      assert.equal(styleFrame.headers.get("x-frame-options"), "SAMEORIGIN")
      assert.match(
        styleFrame.headers.get("content-security-policy") ?? "",
        /script-src 'sha256-/u
      )

      for (const environment of ["local", "dev", "prod"] as const) {
        const interwiki = new Response("ok")
        applyStaticSecurityHeaders(
          interwiki,
          "/-/wikidot-interwiki/interwikiFrame.html",
          "scp-wiki",
          environment
        )
        assert.equal(interwiki.headers.get("x-frame-options"), "SAMEORIGIN")
        const policy = interwiki.headers.get("content-security-policy") ?? ""
        assert.match(policy, /style-src 'self'/u)
        assert.equal(
          policy.includes("https://scp-wiki.wjfiles.localhost"),
          environment === "local"
        )
      }
    })

    test("email token paths and frame policies apply to Node responses", () => {
      const headers = new Map<string, string>()
      const response = {
        setHeader(name: string, value: string) {
          headers.set(name, value)
        },
        removeHeader(name: string) {
          headers.delete(name)
        }
      }

      applyStaticSecurityHeadersToNodeResponse(response, "/-/forgot", "local")
      assert.equal(headers.get("cache-control"), "no-store")
      assert.equal(headers.get("referrer-policy"), "no-referrer")
      assert.equal(headers.get("strict-transport-security"), undefined)

      headers.clear()
      applyStaticSecurityHeadersToNodeResponse(
        response,
        "/-/wikidot-interwiki/interwikiFrame.html",
        "prod"
      )
      assert.equal(headers.get("x-frame-options"), "SAMEORIGIN")
      assert.equal(
        headers.get("strict-transport-security"),
        "max-age=31536000; includeSubDomains"
      )
      assert.match(
        headers.get("content-security-policy") ?? "",
        /frame-ancestors 'self'/u
      )

      headers.clear()
      process.env.FRAMERAIL_ENV = "prod"
      applyStaticSecurityHeadersToNodeResponse(response, "/ordinary")
      assert.equal(headers.get("x-frame-options"), "DENY")
      assert.equal(
        headers.get("strict-transport-security"),
        "max-age=31536000; includeSubDomains"
      )
    })

    test("detects loopback origins and materializes site CSP placeholders", () => {
      assert.equal(isLoopbackOrigin(undefined), false)
      assert.equal(isLoopbackOrigin(""), false)
      assert.equal(isLoopbackOrigin("not a url"), false)
      assert.equal(isLoopbackOrigin("https://localhost:3000/path"), true)
      assert.equal(isLoopbackOrigin("https://scp.wikijump.localhost"), true)
      assert.equal(isLoopbackOrigin("https://LOCALHOST"), true)
      assert.equal(isLoopbackOrigin("https://notlocalhost"), false)
      assert.equal(isLoopbackOrigin("https://example.test"), false)

      const missingPolicy = new Response("ok")
      materializeSiteCsp(missingPolicy, "scp-wiki", "local")
      assert.equal(missingPolicy.headers.get("content-security-policy"), null)

      for (const slug of [
        null,
        undefined,
        "scp-wiki.evil",
        "Bad_Slug",
        123 as unknown as string
      ]) {
        const response = new Response("ok", {
          headers: {
            "content-security-policy": "img-src https://wikijump-current-site.invalid"
          }
        })
        materializeSiteCsp(response, slug, "local")
        assert.equal(
          response.headers.get("content-security-policy"),
          "img-src https://wikijump-current-site.invalid"
        )
      }

      const untouched = new Response("ok", {
        headers: { "content-security-policy": "default-src 'self'; img-src data:" }
      })
      materializeSiteCsp(untouched, "scp-wiki", "local")
      assert.equal(
        untouched.headers.get("content-security-policy"),
        "default-src 'self'; img-src data:"
      )

      const local = new Response("ok", {
        headers: {
          "content-security-policy":
            "default-src 'self';; img-src 'self' https://wikijump-current-site.invalid https://wikijump-current-site-main.invalid; style-src https://scp-wiki.wjfiles.localhost;"
        }
      })
      materializeSiteCsp(local, "scp-wiki", "local", "not a url")
      assert.equal(
        local.headers.get("content-security-policy"),
        "default-src 'self'; img-src 'self' https://scp-wiki.wjfiles.localhost https://scp-wiki.wikijump.localhost; style-src https://scp-wiki.wjfiles.localhost"
      )

      const ported = new Response("ok", {
        headers: {
          "content-security-policy":
            "img-src https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost"
        }
      })
      materializeSiteCsp(
        ported,
        "scp-wiki",
        "local",
        "https://scp-wiki.wikijump.localhost:18443"
      )
      assert.equal(
        ported.headers.get("content-security-policy"),
        "img-src https://scp-wiki.wjfiles.localhost https://scp-wiki.wjfiles.localhost:18443 https://scp-wiki.wjfiles.localhost https://scp-wiki.wjfiles.localhost:18443"
      )

      const dev = new Response("ok", {
        headers: {
          "content-security-policy":
            "img-src https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost"
        }
      })
      materializeSiteCsp(dev, "scp-wiki", "dev")
      assert.equal(
        dev.headers.get("content-security-policy"),
        "img-src https://scp-wiki.wjfiles.dev https://scp-wiki.wjfiles.localhost"
      )

      process.env.WIKIJUMP_HTTPS_PORT = "8443"
      const configuredPort = new Response("ok", {
        headers: {
          "content-security-policy":
            "img-src https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost https://scp-wiki.wjfiles.localhost:8443"
        }
      })
      materializeSiteCsp(configuredPort, "scp-wiki", "local")
      assert.equal(
        configuredPort.headers.get("content-security-policy"),
        "img-src https://scp-wiki.wjfiles.localhost:8443 https://scp-wiki.wjfiles.localhost:8443 https://scp-wiki.wjfiles.localhost:8443"
      )
    })

    test("local loopback compare and pane routes relax framing headers", () => {
      const compareHeaders = () => ({
        "content-security-policy":
          "default-src 'self';; frame-src 'self'; frame-ancestors 'none';",
        "cross-origin-embedder-policy": "credentialless"
      })
      const compare = new Response("ok", { headers: compareHeaders() })
      applyStaticSecurityHeaders(
        compare,
        "/translate/compare",
        "scp-wiki",
        "local",
        "https://localhost:3000",
        new URLSearchParams()
      )
      assert.equal(
        compare.headers.get("content-security-policy"),
        "default-src 'self'; frame-src 'self' https://localhost:3000; frame-ancestors 'none'"
      )
      assert.equal(compare.headers.get("cross-origin-embedder-policy"), null)
      assert.equal(compare.headers.get("x-frame-options"), "DENY")

      const compareWithoutPolicy = new Response("ok", {
        headers: { "cross-origin-embedder-policy": "credentialless" }
      })
      applyStaticSecurityHeaders(
        compareWithoutPolicy,
        "/translate/compare",
        "scp-wiki",
        "local",
        "https://localhost:3000"
      )
      assert.equal(compareWithoutPolicy.headers.get("content-security-policy"), null)
      assert.equal(compareWithoutPolicy.headers.get("cross-origin-embedder-policy"), null)

      for (const pathname of [
        "/-/wikidot-interwiki/styleFrame.html",
        "/-/wikidot-interwiki/interwikiFrame.html"
      ]) {
        const frame = new Response("ok", {
          headers: {
            "content-security-policy": "default-src 'self'; frame-ancestors 'none'"
          }
        })
        applyStaticSecurityHeaders(
          frame,
          pathname,
          "scp-wiki",
          "local",
          "https://scp-wiki.wikijump.localhost:3443"
        )
        assert.equal(
          frame.headers
            .get("content-security-policy")
            ?.endsWith(
              "frame-ancestors 'self' https://*.wikijump.localhost https://*.wikijump.localhost:3443"
            ),
          true
        )
        assert.equal(frame.headers.get("x-frame-options"), null)
        assert.equal(frame.headers.get("cross-origin-resource-policy"), "cross-origin")
      }

      const pane = new Response("ok", {
        headers: {
          "content-security-policy":
            "default-src 'self'; frame-src 'self'; frame-ancestors 'none'"
        }
      })
      applyStaticSecurityHeaders(
        pane,
        "/scp-8980",
        "scp-wiki",
        "local",
        "https://scp-wiki.wikijump.localhost",
        new URLSearchParams("_wj_compare_pane=1")
      )
      assert.equal(
        pane.headers.get("content-security-policy"),
        "default-src 'self'; frame-src 'self'; frame-ancestors 'self' https://*.wikijump.localhost"
      )
      assert.equal(pane.headers.get("x-frame-options"), null)
      assert.equal(pane.headers.get("cross-origin-resource-policy"), "cross-origin")

      const paneWithoutPolicy = new Response("ok")
      applyStaticSecurityHeaders(
        paneWithoutPolicy,
        "/scp-8980",
        "scp-wiki",
        "local",
        "https://localhost:3000",
        new URLSearchParams("_wj_compare_pane=1")
      )
      assert.equal(paneWithoutPolicy.headers.get("content-security-policy"), null)
      assert.equal(paneWithoutPolicy.headers.get("x-frame-options"), null)
      assert.equal(
        paneWithoutPolicy.headers.get("cross-origin-resource-policy"),
        "cross-origin"
      )

      const untouchedPane = new Response("ok")
      applyStaticSecurityHeaders(
        untouchedPane,
        "/scp-8980",
        "scp-wiki",
        "local",
        "https://localhost:3000",
        new URLSearchParams("_wj_compare_pane=0")
      )
      assert.equal(untouchedPane.headers.get("x-frame-options"), "DENY")
      assert.equal(untouchedPane.headers.get("cross-origin-resource-policy"), null)

      for (const [environment, origin] of [
        ["prod", "https://scp-wiki.wikijump.com"],
        ["local", undefined],
        ["local", "https://example.test"]
      ] as const) {
        const response = new Response("ok", {
          headers: {
            "content-security-policy": "default-src 'self'; frame-src 'self'",
            "cross-origin-embedder-policy": "credentialless"
          }
        })
        applyStaticSecurityHeaders(
          response,
          "/translate/compare",
          "scp-wiki",
          environment,
          origin,
          new URLSearchParams("_wj_compare_pane=1")
        )
        assert.equal(
          response.headers.get("content-security-policy"),
          "default-src 'self'; frame-src 'self'"
        )
        assert.equal(
          response.headers.get("cross-origin-embedder-policy"),
          "credentialless"
        )
        assert.equal(response.headers.get("x-frame-options"), "DENY")
      }
    })
  })

  describe("cross-site-post", () => {
    const envKeys = ["FRAMERAIL_ENV", "FRAMERAIL_CSRF_CHECK_ORIGIN"] as const
    let savedEnv: EnvSnapshot

    beforeEach(() => {
      savedEnv = snapshotEnv(envKeys)
      process.env.FRAMERAIL_ENV = "prod"
      delete process.env.FRAMERAIL_CSRF_CHECK_ORIGIN
    })

    afterEach(() => {
      restoreEnv(savedEnv)
    })

    const request = (url: string, init: RequestInit) => new Request(url, init)

    test("ignores safe methods and allows same-origin or missing-origin requests", () => {
      for (const method of ["GET", "HEAD", "OPTIONS"]) {
        assert.equal(
          crossSitePostResponse(
            request("https://example.test/path", {
              method,
              headers: {
                origin: "https://evil.test",
                "sec-fetch-site": "cross-site"
              }
            })
          ),
          null,
          method
        )
      }

      assert.equal(
        crossSitePostResponse(
          request("https://example.test/path", {
            method: "POST",
            headers: { origin: "https://example.test", "sec-fetch-site": "same-origin" }
          })
        ),
        null
      )
      assert.equal(
        crossSitePostResponse(
          request("https://example.test/path", {
            method: "POST",
            headers: { "sec-fetch-site": "same-origin" }
          })
        ),
        null
      )
      assert.equal(
        crossSitePostResponse(request("https://example.test/path", { method: "POST" })),
        null
      )
    })

    test("rejects cross-origin and cross-site state-changing requests", async () => {
      for (const method of ["POST", "PUT", "PATCH", "DELETE"]) {
        const response = crossSitePostResponse(
          request("https://example.test/path", {
            method,
            headers: { origin: "https://evil.test" }
          })
        )
        assert.ok(response)
        assert.equal(response.status, 403)
        assert.equal(
          await response.text(),
          `Cross-site ${method} form submissions are forbidden`
        )
        assert.equal(response.headers.get("content-type"), "text/plain;charset=UTF-8")
      }

      const crossSite = crossSitePostResponse(
        request("https://example.test/path", {
          method: "POST",
          headers: { "sec-fetch-site": "cross-site" }
        })
      )
      assert.ok(crossSite)
      assert.equal(crossSite.status, 403)
      assert.equal(
        await crossSite.text(),
        "Cross-site POST form submissions are forbidden"
      )

      const nullOrigin = crossSitePostResponse(
        request("https://example.test/path", {
          method: "POST",
          headers: { origin: "null" }
        })
      )
      assert.ok(nullOrigin)
      assert.equal(nullOrigin.status, 403)
    })

    test("returns JSON when requested and bypasses when the guard is disabled", async () => {
      const json = crossSitePostResponse(
        request("https://example.test/path", {
          method: "POST",
          headers: {
            origin: "https://evil.test",
            accept: "application/json"
          }
        })
      )
      assert.ok(json)
      assert.equal(json.status, 403)
      assert.equal(json.headers.get("content-type"), "application/json")
      assert.deepEqual(await json.json(), {
        message: "Cross-site POST form submissions are forbidden"
      })

      const otherAccept = crossSitePostResponse(
        request("https://example.test/path", {
          method: "POST",
          headers: {
            origin: "https://evil.test",
            accept: "text/html"
          }
        })
      )
      assert.ok(otherAccept)
      assert.equal(otherAccept.headers.get("content-type"), "text/plain;charset=UTF-8")

      process.env.FRAMERAIL_ENV = "local"
      delete process.env.FRAMERAIL_CSRF_CHECK_ORIGIN
      assert.equal(
        crossSitePostResponse(
          request("https://example.test/path", {
            method: "POST",
            headers: {
              origin: "https://evil.test",
              "sec-fetch-site": "cross-site"
            }
          })
        ),
        null
      )
      process.env.FRAMERAIL_CSRF_CHECK_ORIGIN = "false"
      assert.equal(
        crossSitePostResponse(
          request("https://example.test/path", {
            method: "DELETE",
            headers: {
              origin: "https://evil.test",
              "sec-fetch-site": "cross-site"
            }
          })
        ),
        null
      )
    })
  })
})
