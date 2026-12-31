import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import test from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const stub = (source: string) => `data:text/javascript,${encodeURIComponent(source)}`

const state: {
  preloadCalls: {
    siteId: number
    locales: string[]
    sessionToken: string | undefined
  }[]
  deletedCookies: string[]
  preloadImpl: (
    siteId: number,
    locales: string[],
    sessionToken: string | undefined
  ) => Promise<Record<string, unknown>>
} = {
  preloadCalls: [],
  deletedCookies: [],
  preloadImpl: async () => ({
    site: {
      site_id: 17,
      locale: "en",
      settings_revision: 4,
      created_at: "2020-01-01T00:00:00.000Z"
    },
    site_settings: {
      revision: 4,
      access_policy: "closed",
      toolbars: { top: false, bottom: false, promote: true }
    },
    promoted_sites: [{ slug: "a", name: "A", description: "Desc" }],
    site_file_domain: "test.wjfiles.localhost",
    license_name: "CC BY-SA 4.0",
    license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
    license_kind: "standard",
    license_html: null,
    user_session: null
  })
}
;(globalThis as Record<string, unknown>).__rootLayoutPreloadState = state

const moduleHooks = registerNodeTestModuleHooks()
const stubHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$lib/server/auth/session-cookie") {
      return {
        url: stub(
          `export const deleteSessionCookie = () => { globalThis.__rootLayoutPreloadState.deletedCookies.push("deleted") }; export const refreshSessionCookie = () => undefined;`
        ),
        shortCircuit: true
      }
    }
    if (specifier === "$lib/server/deepwell/public-error") {
      return {
        url: stub(
          `export const isInvalidSessionTokenError = (error) => Boolean(error && error.code === 3001)`
        ),
        shortCircuit: true
      }
    }
    if (specifier === "$lib/server/deepwell/views") {
      return {
        url: stub(
          `export const preloadView = (siteId, locales, sessionToken) => {
            globalThis.__rootLayoutPreloadState.preloadCalls.push({ siteId, locales, sessionToken });
            return globalThis.__rootLayoutPreloadState.preloadImpl(siteId, locales, sessionToken);
          }`
        ),
        shortCircuit: true
      }
    }
    if (specifier === "$lib/server/load/site-info") {
      return {
        url: stub(`export const loadSiteInfo = () => ({ siteId: 17, siteSlug: "test" })`),
        shortCircuit: true
      }
    }
    return nextResolve(specifier, context)
  }
})

const { load } = await import("../src/routes/+layout.server.ts")
const {
  finalizePreloadData,
  getPreloadBackendLocales,
  getPreloadRequestLocales,
  loadPreload,
  pageRouteProvidesPreload,
  routeRequiresAdminPreload
} = await import("../src/lib/server/load/preload.ts")

stubHooks.deregister()
moduleHooks.deregister()

const requestFor = (url = "https://wikijump.test/-/logout") =>
  new Request(url, {
    headers: {
      "Accept-Language": "ja,en-US;q=0.8",
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": "test"
    }
  })

const cookiesFor = (token: string | undefined) => ({
  get: (name: string) => (name === "wikijump_token" ? token : undefined),
  delete: () => undefined
})

test("root layout load projects public and admin preload payloads natively", async () => {
  state.preloadCalls = []
  state.deletedCookies = []

  const articleLocals: Record<string, unknown> = {}
  const articleData = await load({
    request: requestFor("https://wikijump.test/start"),
    cookies: cookiesFor(undefined),
    route: { id: "/(app)/[slug]/[...extra]" },
    locals: articleLocals
  } as never)
  assert.ok(articleData.native_footer_destinations)
  assert.equal("site" in articleData, false)
  assert.equal(state.preloadCalls.length, 0)

  const forumLocals: Record<string, unknown> = {}
  const forumData = await load({
    request: requestFor("https://wikijump.test/forum/start"),
    cookies: cookiesFor(undefined),
    route: { id: "/(app)/forum/start/[...extra]" },
    locals: forumLocals
  } as never)
  assert.equal(forumLocals.siteLocale, "en")
  assert.equal("settings_revision" in forumData.site, false)
  assert.equal("created_at" in forumData.site, false)
  assert.equal("access_policy" in forumData.site_settings, false)
  assert.deepEqual(forumData.promoted_sites, [])

  for (const routeId of ["/(native)/[x+2d]/admin", "/(app)/_admin"]) {
    const adminData = await load({
      request: requestFor("https://wikijump.test/--/admin"),
      cookies: cookiesFor(undefined),
      route: { id: routeId },
      locals: {}
    } as never)
    assert.equal(adminData.site.settings_revision, 4)
    assert.equal("created_at" in adminData.site, false)
    assert.equal(adminData.site_settings.access_policy, "closed")
  }

  const nullRouteData = await load({
    request: requestFor("https://wikijump.test/unknown"),
    cookies: cookiesFor(undefined),
    route: { id: null },
    locals: {}
  } as never)
  assert.equal("settings_revision" in nullRouteData.site, false)
})

test("preload route helpers and session recovery execute natively", async () => {
  assert.equal(pageRouteProvidesPreload("/(app)"), true)
  assert.equal(pageRouteProvidesPreload(null), false)
  assert.equal(routeRequiresAdminPreload("/(native)/[x+2d]/admin"), true)
  assert.equal(routeRequiresAdminPreload("/(app)/_admin"), true)
  assert.equal(routeRequiresAdminPreload("/(app)/forum/start/[...extra]"), false)
  assert.equal(routeRequiresAdminPreload(null), false)

  assert.deepEqual(getPreloadRequestLocales(requestFor()), ["ja", "en-US"])
  assert.ok(getPreloadBackendLocales(["ja"]).includes("ja"))

  const finalized = finalizePreloadData(
    {
      site: {
        site_id: 17,
        locale: "en",
        settings_revision: 4
      },
      site_settings: {
        access_policy: "closed",
        toolbars: { top: false, bottom: false, promote: true }
      },
      promoted_sites: [],
      site_file_domain: "test.wjfiles.localhost",
      license_name: "CC BY-SA 4.0",
      license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
      license_kind: "standard",
      license_html: null,
      user_session: {
        user: { user_id: 7, locales: ["ko"], email: "private@example.test" }
      }
    } as never,
    ["ja"]
  )
  assert.equal("settings_revision" in finalized.site, false)
  assert.equal(finalized.user_session?.user.user_id, 7)

  const originalImpl = state.preloadImpl
  state.preloadCalls = []
  state.deletedCookies = []
  state.preloadImpl = async (_siteId, _locales, sessionToken) => {
    if (sessionToken === "stale") {
      throw Object.assign(new Error("invalid session"), { code: 3001 })
    }
    return originalImpl(_siteId, _locales, sessionToken)
  }

  const recovered = await loadPreload(requestFor(), cookiesFor("stale") as never)
  assert.equal(recovered.user_session, null)
  assert.deepEqual(state.deletedCookies, ["deleted"])
  assert.equal(state.preloadCalls.length, 2)

  state.preloadImpl = async () => {
    throw new Error("transport down")
  }
  await assert.rejects(
    loadPreload(requestFor(), cookiesFor("active") as never),
    /transport down/
  )

  state.preloadImpl = originalImpl
})

test("root layout applies non-empty platform footer destination overrides", async () => {
  const previous = process.env.PUBLIC_WIKIJUMP_FOOTER_DOCS_URL
  process.env.PUBLIC_WIKIJUMP_FOOTER_DOCS_URL = "https://docs.example.test/"
  try {
    const data = await load({
      request: requestFor("https://wikijump.test/start"),
      cookies: cookiesFor(undefined),
      route: { id: "/(app)/[slug]/[...extra]" },
      locals: {}
    } as never)
    assert.equal(data.native_footer_destinations?.docs, "https://docs.example.test/")
  } finally {
    if (previous === undefined) delete process.env.PUBLIC_WIKIJUMP_FOOTER_DOCS_URL
    else process.env.PUBLIC_WIKIJUMP_FOOTER_DOCS_URL = previous
  }
})
