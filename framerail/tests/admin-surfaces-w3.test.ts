import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const siteId = 23
const sessionToken = "admin-surfaces-session"
const ipAddress = "192.0.2.63"

const customDomain = {
  domain: "wiki.example.com",
  site_id: siteId,
  created_at: "2026-01-02T03:04:05Z",
  www_redirect: true
}
const role = {
  role_id: 7,
  site_id: siteId,
  name: "Moderator",
  description: "Handles the forums",
  from_wikidot: false,
  is_virtual: false,
  parent_role_id: null,
  revision: 3,
  created_at: "2026-01-02T03:04:05Z",
  updated_at: null,
  deleted_at: null
}
const decoratedPermission = {
  permission: { resource_type: "page", resource_category: null, action: "view" },
  active: true,
  addable: false,
  removable: true
}
const siteBan = {
  relation_id: 99,
  relation_type: "site-ban",
  dest_type: "site",
  dest_id: siteId,
  from_type: "user",
  from_id: 42,
  metadata: { banned_until: null, reason: "Spamming" },
  created_by: 41,
  created_at: "2026-02-03T04:05:06Z",
  overwritten_by: null,
  overwritten_at: null,
  deleted_by: null,
  deleted_at: null
}

const makeMemberRoster = (roles: SsrModuleExport[] = []) => ({
  total: 1,
  offset: 0,
  limit: 25,
  members: [
    {
      user_id: 42,
      user_name: "Test User",
      user_slug: "test-user",
      joined_at: "2026-02-03T04:05:06Z",
      accepted: { cause: "accepted", user_id: 41 },
      roles
    }
  ]
})
const filterRule = {
  filter_id: 91,
  regex: "blocked-title",
  description: "Fixture filter",
  site_id: siteId,
  affects_user: false,
  affects_email: false,
  affects_page: true,
  affects_file: false,
  affects_forum: false,
  created_at: "2026-02-03T04:05:06Z",
  updated_at: null,
  deleted_at: null
}
const slugRule = {
  slug_rule_id: 51,
  site_id: siteId,
  kind: "blacklist",
  pattern: "scp-[6-9][0-9]{3}",
  note: "Reserve future SCP slots",
  created_by: 41,
  created_at: "2026-02-03T04:05:06Z",
  deleted_at: null
}

let memberRoster = makeMemberRoster()

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let readable: SsrModuleExport
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let actions: SsrModuleExport
let loadAdminPage: SsrModuleExport
let domainComponent: SsrModuleExport
let rolesComponent: SsrModuleExport
let blocksComponent: SsrModuleExport
let memberComponent: SsrModuleExport
let transferComponent: SsrModuleExport
let serverModule: SsrModuleExport

const parentData = async () => ({
  site: {
    site_id: siteId,
    settings_revision: 4,
    slug: "test",
    name: "Test Wiki",
    tagline: "",
    description: "",
    default_page: "start",
    welcome_page: "welcome",
    locale: "en",
    layout: "wikidot"
  },
  site_settings: {
    access_policy: "open",
    membership: {
      application_enabled: false,
      password_enabled: false,
      password_configured: false
    }
  },
  promoted_sites: [],
  site_file_domain: "test.wjfiles.localhost",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  locales: ["en-US", "en"]
})

const adminViewData = () => ({
  site_domain: "test.wikijump.dev.localhost",
  custom_domains: [customDomain],
  roles: [role],
  role_permissions: [decoratedPermission]
})

const installRpcMock = (calls: SsrModuleExport[], data = adminViewData()) => {
  memberRoster = makeMemberRoster()
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "admin_view") {
      return { type: "site_found", data: { categories: [], page_templates: [] } }
    }
    if (method === "translate") return {}
    if (method === "audit_log_list") return { events: [], next_cursor: null }
    if (method === "audit_monitor_list") return []
    if (method === "membership_application_list") return []
    if (method === "site_domain") return data.site_domain
    if (method === "custom_domain_list") return data.custom_domains
    if (method === "list_site_roles") return data.roles
    if (method === "member_list") return memberRoster
    if (method === "filter_list") return { filters: [filterRule], next_cursor: null }
    if (method === "moderation_review_list") return { items: [], next_cursor: null }
    if (method === "slug_rule_list") return { rules: [slugRule] }
    if (method === "site_meta_tags") {
      return [
        {
          name: "viewport",
          content: "width=device-width, initial-scale=1.0",
          all_pages: true
        }
      ]
    }
    if (method === "filter_create") return filterRule
    if (method === "filter_update") return filterRule
    if (method === "filter_delete") {
      return { ...filterRule, deleted_at: "2026-02-04T04:05:06Z" }
    }
    if (method === "filter_restore") return filterRule
    if (method === "slug_rule_create") return slugRule
    if (method === "slug_rule_delete") {
      return { ...slugRule, deleted_at: "2026-02-04T04:05:06Z" }
    }
    if (method === "get_decorated_role_permissions") return data.role_permissions
    if (method === "session_get") return { user_id: 41 }
    if (method === "user_get") return { user_id: 42, name: "Test User" }
    if (method === "site_ban_get") return siteBan
    if (method === "custom_domain_create") return undefined
    if (method === "custom_domain_remove") return undefined
    if (method === "role_create") return role
    if (method === "role_delete") return role
    if (method === "role_update_info") return role
    if (method === "role_update_permissions") return undefined
    if (method === "site_ban_set") return undefined
    if (method === "site_ban_set_batch") {
      return {
        site_id: params.site_id,
        results: params.user_ids.map((userId: number, index: number) => ({
          user_id: userId,
          outcome: index === 0 ? "banned" : index === 1 ? "already_banned" : "not_found"
        }))
      }
    }
    if (method === "user_role_grant") {
      memberRoster.members[0].roles.push({
        role_id: params.role_id,
        name: "Moderator",
        expires_at: null,
        immutable: false
      })
      return undefined
    }
    if (method === "user_role_revoke") {
      memberRoster.members[0].roles = memberRoster.members[0].roles.filter(
        (entry: SsrModuleExport) => entry.role_id !== params.role_id
      )
      return undefined
    }
    if (method === "member_remove") return siteBan
    if (method === "site_ban_remove") return siteBan
    if (method === "forum_structure_get") return []
    throw new Error(`Unexpected Deepwell method ${method}`)
  }
}

const adminData = async (calls: SsrModuleExport[], data = adminViewData()) => {
  installRpcMock(calls, data)
  const request = new Request("https://wikijump.test/--/admin", {
    headers: {
      "X-Wikijump-Site-Id": String(siteId),
      "X-Wikijump-Site-Slug": "test"
    }
  })
  const parent = await parentData()
  const page = await loadAdminPage(
    request,
    { get: () => sessionToken },
    async () => parent
  )
  assert.equal(Object.hasOwn(page, "site"), false)
  assert.equal(Object.hasOwn(page, "site_settings"), false)
  assert.equal(Object.hasOwn(page, "membershipReviewForm"), false)
  return { ...parent, ...page }
}

const actionEvent = (
  action: string,
  fields: Record<string, unknown>,
  token: string | null = sessionToken
) => {
  const data = new FormData()
  for (const [name, value] of Object.entries(fields)) {
    if (Array.isArray(value)) {
      for (const item of value) data.append(name, String(item))
    } else {
      data.set(name, String(value))
    }
  }
  return {
    request: new Request(`https://wikijump.test/--/admin?/${action}`, {
      method: "POST",
      body: data,
      headers: {
        "X-Wikijump-Site-Id": String(siteId),
        "X-Wikijump-Site-Slug": "test"
      }
    }),
    cookies: { get: () => token },
    getClientAddress: () => ipAddress
  }
}

const requestContext = (data: SsrModuleExport) => {
  const page = {
    data,
    error: null,
    form: null,
    params: {},
    route: { id: "/[x+2d]/admin" },
    state: {},
    status: 200,
    url: new URL("https://wikijump.test/--/admin")
  }
  const updated = readable(false)
  return new Map([
    ["__request__", { page }],
    [
      "__svelte__",
      {
        page: readable(page),
        navigating: readable(null),
        updated: { subscribe: updated.subscribe, check: async () => false }
      }
    ]
  ])
}

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ readable } = await vite.ssrLoadModule("svelte/store"))
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  actions = await vite.ssrLoadModule("/src/lib/server/load/admin.ts")
  ;({ loadAdminPage } = actions)
  ;({ default: domainComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/CustomDomainSettings.svelte"
  ))
  ;({ default: rolesComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/PermissionsSettings.svelte"
  ))
  ;({ default: blocksComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/BlocksSettings.svelte"
  ))
  ;({ default: memberComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/MemberManagementSettings.svelte"
  ))
  ;({ default: transferComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/SiteSettingsTransfer.svelte"
  ))
  serverModule = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/+page.server.ts"
  )
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

test("admin surfaces load from the real domain and role endpoints", async () => {
  const calls: JSONRPCParams[] = []
  const data = await adminData(calls)
  assert.deepEqual(
    calls.map((call) => call.method),
    [
      "admin_view",
      "translate",
      "membership_application_list",
      "site_domain",
      "custom_domain_list",
      "list_site_roles",
      "member_list",
      "audit_log_list",
      "audit_monitor_list",
      "forum_structure_get",
      "filter_list",
      "moderation_review_list",
      "slug_rule_list",
      "site_meta_tags",
      "get_decorated_role_permissions"
    ]
  )
  assert.deepEqual(calls.find((call) => call.method === "site_domain").params, [siteId])
  assert.deepEqual(calls.find((call) => call.method === "custom_domain_list").params, {
    site_id: siteId
  })
  assert.deepEqual(calls.find((call) => call.method === "list_site_roles").params, {
    site_id: siteId
  })
  assert.deepEqual(
    calls.find((call) => call.method === "get_decorated_role_permissions").params,
    {
      site_id: siteId,
      role_reference: role.role_id,
      human_readable_categories: false
    }
  )
  assert.equal(data.siteAuthority, "test.wikijump.dev.localhost")
  assert.deepEqual(data.customDomains, [customDomain])
  assert.deepEqual(data.roles, [role])
  assert.deepEqual(data.rolePermissions, [[decoratedPermission]])
  assert.equal(data.domainForm.valid, true)
  assert.equal(data.roleForm.valid, true)
  assert.equal(data.blockLookupForm.valid, true)
  assert.equal(data.siteMembers.total, 1)
  assert.equal(data.siteMembers.members[0].user_id, 42)
  assert.equal(data.siteFilters.filters[0].filter_id, filterRule.filter_id)

  const domainBody = render(domainComponent, {
    props: { data },
    context: requestContext(data)
  }).body
  assert.match(domainBody, /Custom domain/u)
  assert.match(domainBody, /wiki\.example\.com/u)
  assert.match(domainBody, /test\.wikijump\.dev\.localhost/u)
  assert.match(domainBody, /\?\/customDomainCreate/u)

  const rolesBody = render(rolesComponent, {
    props: { data },
    context: requestContext(data)
  }).body
  assert.match(rolesBody, /Moderator/u)
  assert.match(rolesBody, /page:null:view|page:\*:view/u)
  assert.match(rolesBody, /\?\/roleCreate/u)
  assert.match(rolesBody, /\?\/rolePermissions/u)
  assert.equal(
    (rolesBody.match(/name="expectedRoleRevision"[^>]*value="3"/g) ?? []).length,
    2
  )

  const blocksBody = render(blocksComponent, {
    props: { data },
    context: requestContext(data)
  }).body
  assert.match(blocksBody, /Block user|Check user/u)
  assert.match(blocksBody, /\?\/blockLookup/u)
  assert.match(blocksBody, /\?\/blockBatch/u)
  assert.match(blocksBody, /name="userIdsText"/u)

  const batchResultsBody = render(blocksComponent, {
    props: {
      data,
      actionData: {
        blockBatch: {
          userIdsText: "42\n43\n999",
          results: [
            { user_id: 42, outcome: "banned" },
            { user_id: 43, outcome: "already_banned" },
            { user_id: 999, outcome: "not_found" }
          ]
        }
      }
    },
    context: requestContext(data)
  }).body
  assert.match(batchResultsBody, /data-batch-user-id="42"/u)
  assert.match(batchResultsBody, /data-batch-outcome="banned"/u)
  assert.match(batchResultsBody, /data-batch-outcome="already_banned"/u)
  assert.match(batchResultsBody, /data-batch-outcome="not_found"/u)

  const memberBody = render(memberComponent, {
    props: { data },
    context: requestContext(data)
  }).body
  assert.match(memberBody, /Test User/u)
  assert.match(memberBody, /Moderator/u)
  assert.match(memberBody, /\?\/memberRoles/u)
  assert.match(memberBody, /\?\/memberRemove/u)

  const transferBody = render(transferComponent, {
    props: { data },
    context: requestContext(data)
  }).body
  assert.match(transferBody, /category=forum_structure/u)
  assert.match(transferBody, /admin-settings-transfer\.category-forum-structure/u)
  assert.match(transferBody, /category=membership/u)
  assert.match(transferBody, /admin-settings-transfer\.category-membership/u)
})

test("admin member search query reaches the roster endpoint", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const request = new Request(
    "https://wikijump.test/--/admin?membersSearch=Fixture+Member",
    {
      headers: {
        "X-Wikijump-Site-Id": String(siteId),
        "X-Wikijump-Site-Slug": "test"
      }
    }
  )
  const parent = await parentData()
  const page = await loadAdminPage(
    request,
    { get: () => sessionToken },
    async () => parent
  )
  const data = { ...parent, ...page }
  const memberCall = calls.find((call) => call.method === "member_list")
  assert.deepEqual(memberCall.params, {
    site_id: siteId,
    user_id: null,
    search: "Fixture Member",
    offset: 0,
    limit: 25
  })
  assert.equal(data.membersSearch, "Fixture Member")

  const memberBody = render(memberComponent, {
    props: { data },
    context: requestContext(data)
  }).body
  assert.match(memberBody, /name="membersSearch"/u)
  assert.match(memberBody, /value="Fixture Member"/u)
})

test("an explicit admin section loads only its forms and RPC data", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const request = new Request("https://wikijump.test/--/admin?section=members", {
    headers: {
      "X-Wikijump-Site-Id": String(siteId),
      "X-Wikijump-Site-Slug": "test"
    }
  })

  const data = await loadAdminPage(request, { get: () => sessionToken }, parentData)

  assert.equal(data.adminSection, "members")
  assert.deepEqual(
    calls.map((call) => call.method),
    [
      "admin_view",
      "translate",
      "membership_application_list",
      "list_site_roles",
      "member_list",
      "get_decorated_role_permissions"
    ]
  )
  assert.ok(data.siteMembers)
  assert.equal(data.adminForm, undefined)
  assert.equal(data.auditEvents, undefined)
  assert.equal(data.siteFilters, undefined)
})

test("custom domain actions use real endpoints and reject other sites", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const created = await actions.domainCreateAction(
    actionEvent("customDomainCreate", {
      siteId,
      domain: "Wiki.Example.com",
      wwwRedirect: true
    })
  )
  assert.equal(created.res, true)
  assert.deepEqual(
    calls.map((call) => call.method),
    ["session_get", "custom_domain_create"]
  )
  assert.deepEqual(calls.at(-1), {
    method: "custom_domain_create",
    params: { site_id: siteId, domain: "wiki.example.com", www_redirect: true },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const denied = await actions.domainCreateAction(
    actionEvent("customDomainCreate", {
      siteId: 999,
      domain: "other.example.com",
      wwwRedirect: false
    })
  )
  assert.equal(denied.status, 403)
  assert.deepEqual(calls, [])

  calls.length = 0
  const removed = await actions.domainRemoveAction(
    actionEvent("customDomainRemove", { siteId, domain: customDomain.domain })
  )
  assert.equal(removed.res, true)
  assert.deepEqual(calls, [
    {
      method: "custom_domain_list",
      params: { site_id: siteId },
      context: { sessionToken, siteId }
    },
    {
      method: "custom_domain_remove",
      params: [customDomain.domain],
      context: { sessionToken, siteId }
    }
  ])

  calls.length = 0
  const wrongDomain = await actions.domainRemoveAction(
    actionEvent("customDomainRemove", { siteId, domain: "someone-else.example.com" })
  )
  assert.equal(wrongDomain.status, 403)
  assert.equal(calls.length, 1)
})

test("role actions use real endpoints with session attribution", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const created = await actions.roleCreateAction(
    actionEvent("roleCreate", {
      siteId,
      name: "Reviewer",
      description: "Reviews drafts",
      parentRoleId: role.role_id
    })
  )
  assert.equal(created.res.role_id, role.role_id)
  assert.deepEqual(calls, [
    { method: "session_get", params: [sessionToken], context: undefined },
    {
      method: "list_site_roles",
      params: { site_id: siteId },
      context: { sessionToken, siteId }
    },
    {
      method: "role_create",
      params: {
        site_id: siteId,
        name: "Reviewer",
        description: "Reviews drafts",
        parent_role_id: role.role_id,
        creating_user_id: 41,
        ip_address: ipAddress
      },
      context: { sessionToken, siteId }
    }
  ])

  calls.length = 0
  const renamed = await actions.roleUpdateInfoAction(
    actionEvent("roleUpdateInfo", {
      siteId,
      roleId: role.role_id,
      expectedRoleRevision: role.revision,
      name: "Senior moderator",
      description: "Updated description"
    })
  )
  assert.equal(renamed.res.role_id, role.role_id)
  assert.deepEqual(calls.at(-1), {
    method: "role_update_info",
    params: {
      site_id: siteId,
      role_id: role.role_id,
      expected_role_revision: role.revision,
      name: "Senior moderator",
      description: "Updated description",
      updating_user_id: 41,
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const deleted = await actions.roleDeleteAction(
    actionEvent("roleDelete", { siteId, roleId: role.role_id, reparentChildren: true })
  )
  assert.equal(deleted.res.role_id, role.role_id)
  assert.deepEqual(calls.at(-1), {
    method: "role_delete",
    params: {
      site_id: siteId,
      role_id: role.role_id,
      deleting_user_id: 41,
      reparent_children: true,
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const permissions = await actions.rolePermissionsUpdateAction(
    actionEvent("rolePermissions", {
      siteId,
      roleId: role.role_id,
      expectedRoleRevision: role.revision,
      permissions: JSON.stringify([decoratedPermission.permission])
    })
  )
  assert.equal(permissions.res, true)
  assert.deepEqual(calls.at(-1), {
    method: "role_update_permissions",
    params: {
      site_id: siteId,
      role_reference: role.role_id,
      expected_role_revision: role.revision,
      new_permissions: [decoratedPermission.permission],
      cascade_removals: true,
      updating_user_id: 41,
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const denied = await actions.roleCreateAction(
    actionEvent("roleCreate", {
      siteId: 999,
      name: "Other",
      description: "",
      parentRoleId: role.role_id
    })
  )
  assert.equal(denied.status, 403)
  assert.deepEqual(calls, [])
})

test("role writes reject a missing revision before reaching deepwell", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const permissions = await actions.rolePermissionsUpdateAction(
    actionEvent("rolePermissions", {
      siteId,
      roleId: role.role_id,
      permissions: JSON.stringify([decoratedPermission.permission])
    })
  )
  assert.equal(permissions.status, 400)
  assert.equal(permissions.data.message, "Missing role revision.")
  assert.equal(
    calls.some((call) => call.method === "role_update_permissions"),
    false
  )

  calls.length = 0
  const renamed = await actions.roleUpdateInfoAction(
    actionEvent("roleUpdateInfo", {
      siteId,
      roleId: role.role_id,
      name: "Senior moderator",
      description: "Updated description"
    })
  )
  assert.equal(renamed.status, 400)
  assert.equal(
    calls.some((call) => call.method === "role_update_info"),
    false
  )
})

test("block actions use the site ban endpoints with matching actor and IP", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const lookup = await actions.blockLookupAction(
    actionEvent("blockLookup", { siteId, userId: 42 })
  )
  assert.deepEqual(lookup.user, { user_id: 42, name: "Test User" })
  assert.deepEqual(lookup.ban, siteBan)
  assert.deepEqual(calls, [
    { method: "user_get", params: { user: 42 }, context: { sessionToken, siteId } },
    {
      method: "site_ban_get",
      params: { site_id: siteId, user_id: 42 },
      context: { sessionToken, siteId }
    }
  ])

  calls.length = 0
  const set = await actions.blockSetAction(
    actionEvent("blockSet", {
      siteId,
      userId: 42,
      reason: "Spamming",
      bannedUntil: "2026-12-31"
    })
  )
  assert.equal(set.res, true)
  assert.deepEqual(calls, [
    { method: "session_get", params: [sessionToken], context: undefined },
    {
      method: "site_ban_set",
      params: {
        site_id: siteId,
        user_id: 42,
        metadata: {
          banned_until: "2026-12-31",
          public_reason: "Spamming",
          private_reason: ""
        },
        created_by: 41,
        ip_address: ipAddress
      },
      context: { sessionToken, siteId }
    }
  ])

  calls.length = 0
  const batch = await actions.blockBatchAction(
    actionEvent("blockBatch", {
      siteId,
      userIdsText: "42, 43\n999",
      reason: "Raid cleanup",
      bannedUntil: ""
    })
  )
  assert.equal(batch.res, true)
  assert.deepEqual(batch.blockBatch.results, [
    { user_id: 42, outcome: "banned" },
    { user_id: 43, outcome: "already_banned" },
    { user_id: 999, outcome: "not_found" }
  ])
  assert.deepEqual(calls, [
    { method: "session_get", params: [sessionToken], context: undefined },
    {
      method: "site_ban_set_batch",
      params: {
        site_id: siteId,
        user_ids: [42, 43, 999],
        metadata: {
          banned_until: null,
          public_reason: "Raid cleanup",
          private_reason: ""
        },
        created_by: 41,
        ip_address: ipAddress
      },
      context: { sessionToken, siteId }
    }
  ])

  calls.length = 0
  const invalidBatch = await actions.blockBatchAction(
    actionEvent("blockBatch", {
      siteId,
      userIdsText: "42 42",
      reason: "Raid cleanup",
      bannedUntil: ""
    })
  )
  assert.equal(invalidBatch.status, 400)
  assert.equal(
    calls.some((call) => call.method === "site_ban_set_batch"),
    false
  )

  calls.length = 0
  const removed = await actions.blockRemoveAction(
    actionEvent("blockRemove", { siteId, userId: 42, reason: "Appealed" })
  )
  assert.equal(removed.res.relation_id, siteBan.relation_id)
  assert.deepEqual(calls.at(-1), {
    method: "site_ban_remove",
    params: {
      site_id: siteId,
      user_id: 42,
      removed_by: 41,
      reason: "Appealed",
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const anonymous = await actions.blockSetAction(
    actionEvent(
      "blockSet",
      { siteId, userId: 42, reason: "Spamming", bannedUntil: "" },
      null
    )
  )
  assert.equal(anonymous.status, 401)
  assert.deepEqual(calls, [])
})

test("member actions compare live role assignments before granting or revoking", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const granted = await actions.memberRolesAction(
    actionEvent("memberRoles", { siteId, userId: 42, roleIds: [role.role_id] })
  )
  assert.equal(granted.res, true)
  assert.deepEqual(
    calls.map((call) => call.method),
    ["session_get", "list_site_roles", "member_list", "user_role_grant"]
  )
  assert.deepEqual(calls.at(-1), {
    method: "user_role_grant",
    params: {
      site_id: siteId,
      user_id: 42,
      role_id: role.role_id,
      assigning_user_id: 41,
      expires_at: null,
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const unchanged = await actions.memberRolesAction(
    actionEvent("memberRoles", { siteId, userId: 42, roleIds: [role.role_id] })
  )
  assert.equal(unchanged.res, true)
  assert.equal(
    calls.some(
      (call) => call.method === "user_role_grant" || call.method === "user_role_revoke"
    ),
    false
  )

  calls.length = 0
  const removedRole = await actions.memberRolesAction(
    actionEvent("memberRoles", { siteId, userId: 42 })
  )
  assert.equal(removedRole.res, true)
  assert.deepEqual(calls.at(-1), {
    method: "user_role_revoke",
    params: {
      site_id: siteId,
      user_id: 42,
      role_id: role.role_id,
      revoking_user_id: 41,
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const invalidRole = await actions.memberRolesAction(
    actionEvent("memberRoles", { siteId, userId: 42, roleIds: [999] })
  )
  assert.equal(invalidRole.status, 403)
  assert.equal(
    calls.some(
      (call) => call.method === "user_role_grant" || call.method === "user_role_revoke"
    ),
    false
  )
})

test("member removal uses the membership endpoint with actor reason and IP", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const removed = await actions.memberRemoveAction(
    actionEvent("memberRemove", { siteId, userId: 42, reason: "Left the project" })
  )
  assert.equal(removed.res.relation_id, siteBan.relation_id)
  assert.deepEqual(calls.at(-1), {
    method: "member_remove",
    params: {
      site_id: siteId,
      user_id: 42,
      removed_by: 41,
      reason: "Left the project",
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const anonymous = await actions.memberRemoveAction(
    actionEvent("memberRemove", { siteId, userId: 42, reason: "Left" }, null)
  )
  assert.equal(anonymous.status, 401)
  assert.deepEqual(calls, [])
})

test("filter actions use the filter endpoints with IP and authenticated context", async () => {
  const calls: JSONRPCParams[] = []
  installRpcMock(calls)
  const created = await actions.filterCreateAction(
    actionEvent("filterCreate", {
      scope: "site",
      regex: "blocked-title",
      description: "Fixture filter",
      filterTypes: ["Page", "File"],
      caseSensitive: "true"
    })
  )
  assert.equal(created.filterManagement, true)
  assert.deepEqual(calls.at(-1), {
    method: "filter_create",
    params: {
      site_id: siteId,
      affects_user: false,
      affects_email: false,
      affects_page: true,
      affects_file: true,
      affects_forum: false,
      affects_message: false,
      match_kind: "regex",
      severity: "block",
      public_reason: null,
      case_sensitive: true,
      regex: "blocked-title",
      description: "Fixture filter",
      ip_address: ipAddress
    },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const updated = await actions.filterUpdateAction(
    actionEvent("filterUpdate", {
      filterId: 91,
      regex: "renamed-filter",
      description: "Updated fixture filter",
      filterTypes: ["Page"],
      caseSensitive: "true"
    })
  )
  assert.equal(updated.filterManagement, true)
  assert.equal(calls.at(-1).method, "filter_update")
  assert.equal(calls.at(-1).params.filter_id, 91)
  assert.equal(calls.at(-1).params.regex, "renamed-filter")
  assert.equal(calls.at(-1).params.ip_address, ipAddress)

  calls.length = 0
  const deleted = await actions.filterDeleteAction(
    actionEvent("filterDelete", { filterId: 91 })
  )
  assert.equal(deleted.filter.filter_id, 91)
  assert.deepEqual(calls.at(-1), {
    method: "filter_delete",
    params: { filter_id: 91, ip_address: ipAddress },
    context: { sessionToken, siteId }
  })

  calls.length = 0
  const anonymous = await actions.filterDeleteAction(
    actionEvent("filterDelete", { filterId: 91 }, null)
  )
  assert.equal(anonymous.status, 401)
  assert.deepEqual(calls, [])
})

test("the admin route exposes every new action", () => {
  assert.equal(typeof serverModule.actions.customDomainCreate, "function")
  assert.equal(typeof serverModule.actions.customDomainRemove, "function")
  assert.equal(typeof serverModule.actions.roleCreate, "function")
  assert.equal(typeof serverModule.actions.roleDelete, "function")
  assert.equal(typeof serverModule.actions.roleUpdateInfo, "function")
  assert.equal(typeof serverModule.actions.rolePermissions, "function")
  assert.equal(typeof serverModule.actions.blockLookup, "function")
  assert.equal(typeof serverModule.actions.blockSet, "function")
  assert.equal(typeof serverModule.actions.blockBatch, "function")
  assert.equal(typeof serverModule.actions.blockRemove, "function")
  assert.equal(typeof serverModule.actions.memberRoles, "function")
  assert.equal(typeof serverModule.actions.memberRemove, "function")
  assert.equal(typeof serverModule.actions.filterCreate, "function")
  assert.equal(typeof serverModule.actions.filterUpdate, "function")
  assert.equal(typeof serverModule.actions.filterDelete, "function")
  assert.equal(typeof serverModule.actions.filterRestore, "function")
})
