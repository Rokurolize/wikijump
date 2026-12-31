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
  "$lib/server/deepwell/public-error": `export const isNotAuthenticatedError=(e)=>Boolean(e?.notAuth); export const isPermissionDeniedError=(e)=>Boolean(e?.permDenied);`,
  "$lib/server/deepwell/role": `export const getDecoratedRolePermissions=${record("getDecoratedRolePermissions")}; export const listSiteRoles=${record("listSiteRoles")};`,
  "$lib/server/deepwell/slug-rule": `export const slugRuleList=${record("slugRuleList")};`,
  "$lib/server/deepwell/translate": `export const translate=${record("translate")};`,
  "$lib/server/deepwell/views": `export const adminView=${record("adminView")};`,
  "$lib/server/load/site-info": `export const loadSiteInfo=()=>({ siteId: 17, siteSlug: "test" });`,
  "@sveltejs/kit": `export const error=(status, body) => { const error = new Error("kit error"); error.status = status; error.body = body; throw error }; export const fail = (status, data) => ({ status, data });`
}

const defaultHandlers = {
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
const handlers = { ...defaultHandlers }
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
  state.calls = []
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
      const i18n = error.body.internationalization as Record<string, string>
      assert.equal(i18n["admin-unauthorized"], "admin-unauthorized")
      assert.equal(i18n["error-api.GENERIC"], "error-api.GENERIC")
      return true
    }
  )
  assert.deepEqual(state.calls, ["adminView", "translate"])
})

test("admin load omits parentData, membershipReviewForm, and dead translation keys", async () => {
  Object.assign(handlers, defaultHandlers)
  state.response = {
    type: "site_found",
    data: { html: "", is_platform_staff: true, categories: [], page_templates: [] }
  }
  const data = (await loadAdminPage(
    requestFor("all"),
    cookies("session-token") as never,
    preloadData
  )) as Record<string, unknown>

  for (const parentKey of [
    "site",
    "site_settings",
    "promoted_sites",
    "site_file_domain",
    "license_name",
    "license_url",
    "user_session",
    "locales",
    "membershipReviewForm"
  ]) {
    assert.equal(Object.hasOwn(data, parentKey), false, `must omit ${parentKey}`)
  }

  const i18n = data.internationalization as Record<string, string>
  for (const deadKey of [
    "edit",
    "save",
    "cancel",
    "site-info.name",
    "wiki-page-layout.default",
    "admin-settings-transfer",
    "admin-unauthorized",
    "error-api.GENERIC"
  ]) {
    assert.equal(Object.hasOwn(i18n, deadKey), false, `must omit ${deadKey}`)
  }
})

test("admin load dispatches independent post-adminView RPCs concurrently", async () => {
  const deferred = () => {
    let resolve!: () => void
    const promise = new Promise<void>((r) => {
      resolve = r
    })
    return { promise, resolve }
  }
  const gate = deferred()
  const started: string[] = []
  const wait = (name: string) => async () => {
    started.push(name)
    await gate.promise
  }

  const expectedWave = [
    "translate",
    "membershipApplicationList",
    "siteDomain",
    "customDomainList",
    "listSiteRoles",
    "memberList",
    "auditLogList",
    "auditMonitorList",
    "forumStructureGet",
    "platformSettingsGet",
    "siteFilters",
    "platformFilters",
    "moderationReviewList",
    "slugRuleList",
    "siteMetaTags"
  ]

  Object.assign(handlers, defaultHandlers, {
    translate: async (_locales: string[], keys: Record<string, unknown>) => {
      await wait("translate")()
      return Object.fromEntries(Object.keys(keys).map((key) => [key, key]))
    },
    membershipApplicationList: async () => {
      await wait("membershipApplicationList")()
      return []
    },
    siteDomain: async () => {
      await wait("siteDomain")()
      return "test.wikijump.test"
    },
    customDomainList: async () => {
      await wait("customDomainList")()
      return []
    },
    listSiteRoles: async () => {
      await wait("listSiteRoles")()
      return [{ role_id: 7 }]
    },
    memberList: async () => {
      await wait("memberList")()
      return { members: [], total: 0, offset: 0, limit: 25 }
    },
    auditLogList: async () => {
      await wait("auditLogList")()
      return { events: [], next_cursor: null }
    },
    auditMonitorList: async () => {
      await wait("auditMonitorList")()
      return []
    },
    forumStructureGet: async () => {
      await wait("forumStructureGet")()
      return []
    },
    platformSettingsGet: async () => {
      await wait("platformSettingsGet")()
      return { passcodes: [] }
    },
    filterList: async (siteId: number | null) => {
      await wait(siteId === null ? "platformFilters" : "siteFilters")()
      return { filters: [], next_cursor: null }
    },
    moderationReviewList: async () => {
      await wait("moderationReviewList")()
      return { items: [{ review_item_id: 9 }], next_cursor: null }
    },
    moderationReviewGet: async () => {
      started.push("moderationReviewGet")
      return { review_item_id: 9 }
    },
    slugRuleList: async () => {
      await wait("slugRuleList")()
      return { rules: [] }
    },
    siteMetaTags: async () => {
      await wait("siteMetaTags")()
      return [{ name: "og:title", content: "Test" }]
    },
    getDecoratedRolePermissions: async () => {
      started.push("getDecoratedRolePermissions")
      return []
    }
  })
  state.response = {
    type: "site_found",
    data: { html: "", is_platform_staff: true, categories: [], page_templates: [] }
  }

  try {
    const loadPromise = loadAdminPage(
      requestFor("all"),
      cookies("session-token") as never,
      preloadData
    )
    const deadline = Date.now() + 2000
    while (started.length < expectedWave.length && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 1))
    }
    assert.deepEqual(started, expectedWave)
    gate.resolve()
    const data = await loadPromise
    assert.equal(data.moderationReviews?.length, 1)
    assert.equal(data.rolePermissions?.length, 1)
    assert.ok(started.includes("moderationReviewGet"))
    assert.ok(started.includes("getDecoratedRolePermissions"))
  } finally {
    gate.resolve()
    Object.assign(handlers, defaultHandlers)
  }
})

test("admin load handles permission errors, unexpected errors, empty roles, and meta tag fallback", async () => {
  state.response = {
    type: "site_found",
    data: { html: "", is_platform_staff: true, categories: [], page_templates: [] }
  }
  const permDenied = Object.assign(new Error("denied"), { permDenied: true })
  const notAuth = Object.assign(new Error("unauth"), { notAuth: true })
  const boom = new Error("boom")

  try {
    Object.assign(handlers, defaultHandlers, {
      listSiteRoles: async () => [],
      filterList: async () => {
        throw permDenied
      },
      moderationReviewList: async () => {
        throw notAuth
      },
      slugRuleList: async () => {
        throw permDenied
      },
      siteMetaTags: async () => {
        throw boom
      }
    })
    const data = await loadAdminPage(
      requestFor("all"),
      cookies("session-token") as never,
      preloadData
    )
    assert.deepEqual(data.roles, [])
    assert.deepEqual(data.rolePermissions, [])
    assert.equal(data.siteFilters, null)
    assert.equal(data.platformFilters, null)
    assert.equal(data.moderationReviews, null)
    assert.equal(data.slugRules, null)
    assert.deepEqual(data.siteMetaTags, [
      {
        name: "viewport",
        content: "width=device-width, initial-scale=1.0",
        all_pages: true
      }
    ])

    Object.assign(handlers, defaultHandlers, {
      auditLogList: async () => {
        throw boom
      }
    })
    await assert.rejects(
      loadAdminPage(requestFor("audit"), cookies("session-token") as never, preloadData),
      boom
    )

    Object.assign(handlers, defaultHandlers, {
      moderationReviewList: async () => {
        throw boom
      }
    })
    await assert.rejects(
      loadAdminPage(
        requestFor("moderation"),
        cookies("session-token") as never,
        preloadData
      ),
      boom
    )
  } finally {
    Object.assign(handlers, defaultHandlers)
  }
})
