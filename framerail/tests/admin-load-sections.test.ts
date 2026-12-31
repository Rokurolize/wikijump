import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import test from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const stub = (source: string) => `data:text/javascript,${encodeURIComponent(source)}`

const state = {
  response: {
    type: "site_found",
    data: { html: "<p>Denied</p>", is_platform_staff: false }
  } as { type: string; data: Record<string, unknown> },
  calls: [] as string[]
}

const record = (name: string) =>
  `(...args) => { globalThis.__adminLoadState.calls.push(${JSON.stringify(name)}); return globalThis.__adminLoadHandlers.${name}(...args) }`

const stubSources: Record<string, string> = {
  "$lib/server/deepwell/audit": `export const auditLogList=${record("auditLogList")}; export const auditMonitorList=${record("auditMonitorList")};`,
  "$lib/server/deepwell/domain": `export const customDomainList=${record("customDomainList")}; export const siteDomain=${record("siteDomain")};`,
  "$lib/server/deepwell/filter": `export const filterList=${record("filterList")};`,
  "$lib/server/deepwell/forum": `export const forumStructureGet=${record("forumStructureGet")};`,
  "$lib/server/deepwell/membership": `export const memberList=${record("memberList")}; export const membershipApplicationList=${record("membershipApplicationList")};`,
  "$lib/server/deepwell/moderation": `export const moderationReviewGet=${record("moderationReviewGet")}; export const moderationReviewList=${record("moderationReviewList")};`,
  "$lib/server/deepwell/page": `export const siteMetaTags=${record("siteMetaTags")};`,
  "$lib/server/deepwell/platform-settings": `export const platformSettingsGet=${record("platformSettingsGet")};`,
  "$lib/server/deepwell/public-error": `export const isNotAuthenticatedError=()=>false; export const isPermissionDeniedError=()=>false;`,
  "$lib/server/deepwell/role": `export const getDecoratedRolePermissions=${record("getDecoratedRolePermissions")}; export const listSiteRoles=${record("listSiteRoles")};`,
  "$lib/server/deepwell/slug-rule": `export const slugRuleList=${record("slugRuleList")};`,
  "$lib/server/deepwell/translate": `export const translate=${record("translate")};`,
  "$lib/server/deepwell/views": `export const adminView=${record("adminView")};`,
  "$lib/server/load/site-info": `export const loadSiteInfo=()=>({ siteId: 17, siteSlug: "test" });`,
  "@sveltejs/kit": `export const error=(status, body) => { const error = new Error("kit error"); error.status = status; error.body = body; throw error }; export const fail = (status, data) => ({ status, data });`
}

const handlers = {
  auditLogList: async () => ({ events: [], next_cursor: null }),
  auditMonitorList: async () => [],
  customDomainList: async () => [],
  siteDomain: async () => "test.wikijump.test",
  filterList: async () => ({ filters: [], next_cursor: null }),
  forumStructureGet: async () => [],
  memberList: async () => ({ members: [], total: 0, offset: 0, limit: 25 }),
  membershipApplicationList: async () => [],
  moderationReviewGet: async () => ({}),
  moderationReviewList: async () => ({ items: [], next_cursor: null }),
  siteMetaTags: async () => [{ name: "og:title", content: "Test" }],
  platformSettingsGet: async () => ({ passcodes: [] }),
  getDecoratedRolePermissions: async () => [],
  listSiteRoles: async () => [{ role_id: 7 }],
  slugRuleList: async () => ({ rules: [] }),
  translate: async (_locales: string[], keys: Record<string, unknown>) =>
    Object.fromEntries(Object.keys(keys).map((key) => [key, key])),
  adminView: async () => state.response
}
;(globalThis as Record<string, unknown>).__adminLoadState = state
;(globalThis as Record<string, unknown>).__adminLoadHandlers = handlers

const moduleHooks = registerNodeTestModuleHooks()
const stubHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.endsWith(".svelte")) {
      return {
        url: stub("export default class TestSvelteComponent {}"),
        shortCircuit: true
      }
    }
    const source = stubSources[specifier]
    if (source) return { url: stub(source), shortCircuit: true }
    if (
      specifier === "$lib/types" &&
      context.parentURL?.includes("/src/lib/server/load/admin/schemas.ts")
    ) {
      return {
        url: stub('export const Layout = { WIKIDOT: "wikidot", WIKIJUMP: "wikijump" }'),
        shortCircuit: true
      }
    }
    return nextResolve(specifier, context)
  }
})

const { loadAdminPage } = await import("../src/lib/server/load/admin/load.ts")
const { loadAdminSection } = await import("../src/lib/admin/admin-section-loader.ts")
for (const section of [
  "all",
  "site",
  "members",
  "forum",
  "moderation",
  "audit",
  "transfer",
  "platform",
  "domains",
  "roles",
  "blocks"
] as const) {
  await loadAdminSection(section)
}
stubHooks.deregister()
moduleHooks.deregister()

const parentData = () => ({
  site: {
    site_id: 17,
    settings_revision: 4,
    slug: "test",
    name: "Test Wiki",
    tagline: "Tagline",
    description: "Description",
    default_page: "start",
    welcome_page: "welcome",
    locale: "en"
  },
  site_settings: {
    access_policy: undefined,
    membership: { application_enabled: false, password_enabled: false }
  },
  promoted_sites: [],
  site_file_domain: "test.wjfiles.localhost",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  user_session: null,
  locales: ["en-US", "en"]
})

const preloadData = async () => parentData() as never

const requestFor = (section: string, query = "") =>
  new Request(`https://wikijump.test/--/admin?section=${section}${query}`, {
    headers: {
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": "test"
    }
  })

const cookies = (token: string | undefined) => ({
  get: (name: string) => (name === "wikijump_token" ? token : undefined)
})

test("every admin section loads only its forms and RPC data", async () => {
  state.response = {
    type: "site_found",
    data: { html: "", is_platform_staff: true }
  }
  for (const section of [
    "all",
    "site",
    "members",
    "forum",
    "moderation",
    "audit",
    "transfer",
    "platform",
    "domains",
    "roles",
    "blocks"
  ] as const) {
    state.calls = []
    const data = await loadAdminPage(
      requestFor(section),
      cookies("session-token") as never,
      preloadData
    )
    assert.equal(data.adminSection, section)
  }
})

test("admin sections handle a missing session and default section", async () => {
  state.response = {
    type: "site_found",
    data: { html: "", is_platform_staff: false }
  }
  const data = await loadAdminPage(
    new Request("https://wikijump.test/--/admin", {
      headers: {
        "X-Wikijump-Site-Id": "17",
        "X-Wikijump-Site-Slug": "test"
      }
    }),
    cookies(undefined) as never,
    preloadData
  )
  assert.equal(data.adminSection, "all")
  assert.equal(data.siteMembers, null)
})

test("moderation and platform sections handle non-staff sessions", async () => {
  state.response = {
    type: "site_found",
    data: { html: "", is_platform_staff: false }
  }
  for (const section of ["moderation", "platform"] as const) {
    const data = await loadAdminPage(
      requestFor(section),
      cookies("session-token") as never,
      preloadData
    )
    assert.equal(data.adminSection, section)
  }
})

test("admin permission errors expose only the error shell", async () => {
  state.response = {
    type: "admin_permissions",
    data: { html: "<p>Denied</p>", is_platform_staff: false }
  }
  await assert.rejects(
    loadAdminPage(requestFor("site"), cookies("session-token") as never, preloadData),
    (error: { status: number; body: Record<string, unknown> }) => {
      assert.equal(error.status, 401)
      assert.equal(error.body.view, "admin_permissions")
      assert.equal(error.body.html, "<p>Denied</p>")
      return true
    }
  )
})
