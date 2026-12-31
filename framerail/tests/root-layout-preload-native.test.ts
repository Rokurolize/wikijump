import assert from "node:assert/strict"
import test from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

registerNodeTestModuleHooks()

const { client } = await import("../src/lib/server/deepwell/index.ts")
const { load } = await import("../src/routes/+layout.server.ts")
const {
  finalizePreloadData,
  getPreloadBackendLocales,
  getPreloadRequestLocales,
  loadPreload,
  pageRouteProvidesPreload,
  routeRequiresAdminPreload
} = await import("../src/lib/server/load/preload.ts")

const basePreload = {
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
}

const requestFor = (url = "https://wikijump.test/-/logout") =>
  new Request(url, {
    headers: {
      "Accept-Language": "ja,en-US;q=0.8",
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": "test"
    }
  })

const cookiesFor = (token: string | undefined, deleted: string[] = []) => ({
  get: (name: string) => (name === "wikijump_token" ? token : undefined),
  delete: (name: string) => {
    deleted.push(name)
  }
})

test("root layout load projects public and admin preload payloads natively", async () => {
  const originalRequest = Reflect.get(client, "request") as typeof client.request
  const calls: string[] = []
  client.request = async (method) => {
    calls.push(method)
    return basePreload
  }
  try {
    const articleLocals: Record<string, unknown> = {}
    const articleData = await load({
      request: requestFor("https://wikijump.test/start"),
      cookies: cookiesFor(undefined),
      route: { id: "/(app)/[slug]/[...extra]" },
      locals: articleLocals
    } as never)
    assert.ok(articleData.native_footer_destinations)
    assert.equal("site" in articleData, false)
    assert.equal(calls.length, 0)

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
  } finally {
    client.request = originalRequest
  }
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

  const originalRequest = Reflect.get(client, "request") as typeof client.request
  const calls: (string | undefined)[] = []
  const deleted: string[] = []
  try {
    client.request = async (_method, params) => {
      const token = (params as { session_token?: string } | undefined)?.session_token
      calls.push(token)
      if (token === "stale") {
        throw Object.assign(new Error("invalid session"), { code: 3001 })
      }
      return basePreload
    }

    const recovered = await loadPreload(
      requestFor(),
      cookiesFor("stale", deleted) as never
    )
    assert.equal(recovered.user_session, null)
    assert.deepEqual(deleted, ["wikijump_token", "wikijump_token_expiry"])
    assert.deepEqual(calls, ["stale", undefined])

    client.request = async () => {
      throw new Error("transport down")
    }
    await assert.rejects(
      loadPreload(requestFor(), cookiesFor("active") as never),
      /transport down/
    )
  } finally {
    client.request = originalRequest
  }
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
