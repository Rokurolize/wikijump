import assert from "node:assert/strict"
import { after, before, describe, test } from "node:test"
import { registerHooks } from "node:module"

import { fileURLToPath } from "node:url"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

declare global {
  var __adminSharedRoleState: { roles: unknown[]; calls: unknown[] } | undefined
}

describe("admin shared and member management helpers", () => {
  let previousWorkingDirectory: string
  let hooks: ReturnType<typeof registerNodeTestModuleHooks>
  let overrides: ReturnType<typeof registerHooks>
  let shared: typeof import("../src/lib/server/load/admin/shared.ts")
  let members: typeof import("../src/lib/admin/member-management.ts")
  let roleState: { roles: unknown[]; calls: unknown[] }

  before(async () => {
    previousWorkingDirectory = process.cwd()
    process.chdir(root)
    roleState = { roles: [], calls: [] }
    globalThis.__adminSharedRoleState = roleState
    hooks = registerNodeTestModuleHooks()
    const roleUrl = `data:text/javascript,${encodeURIComponent(`
      export const listSiteRoles = async (...args) => {
        globalThis.__adminSharedRoleState.calls.push(args)
        return globalThis.__adminSharedRoleState.roles
      }
    `)}`
    const actionErrorUrl = `data:text/javascript,${encodeURIComponent(`
      export class PageActionContextMismatchError extends Error {}
    `)}`
    overrides = registerHooks({
      resolve(specifier, context, nextResolve) {
        if (specifier === "$lib/server/deepwell/role") {
          return { url: roleUrl, shortCircuit: true }
        }
        if (specifier === "$lib/server/load/action-error") {
          return { url: actionErrorUrl, shortCircuit: true }
        }
        return nextResolve(specifier, context)
      }
    })
    const sharedUrl = new URL(
      "../src/lib/server/load/admin/shared.ts?coverage-fresh",
      import.meta.url
    )
    shared = (await import(
      sharedUrl.href
    )) as typeof import("../src/lib/server/load/admin/shared.ts")
    members = await import("../src/lib/admin/member-management.ts")
  })

  after(async () => {
    delete globalThis.__adminSharedRoleState
    if (overrides) overrides.deregister()
    if (hooks) hooks.deregister()
    if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
  })

  const form = (entries: [string, string | File][]) => {
    const data = new FormData()
    for (const [name, value] of entries) data.append(name, value)
    return data
  }

  const request = (query = "") =>
    new Request(`https://wikijump.test/-/admin${query}`, {
      headers: {
        "X-Wikijump-Site-Id": "23",
        "X-Wikijump-Site-Slug": "source"
      }
    })

  const cookies = (token?: string) =>
    ({ get: () => token }) as unknown as Parameters<typeof shared.filterActionContext>[1]

  test("parses submitted text, integers, user ids, lists, and revisions", () => {
    assert.equal(shared.submittedText(form([["name", "  Alice  "]]), "name"), "Alice")
    assert.equal(
      shared.submittedText(form([["name", new File(["x"], "x.txt")]]), "name"),
      ""
    )
    assert.equal(shared.submittedText(form([]), "name"), "")

    assert.equal(shared.submittedInteger(form([["value", " 42 "]]), "value"), 42)
    assert.equal(shared.submittedInteger(form([["value", " "]]), "value"), -1)
    assert.equal(shared.submittedInteger(form([["value", "2.5"]]), "value"), -1)
    assert.equal(
      shared.submittedInteger(form([["value", "9007199254740992"]]), "value"),
      -1
    )
    assert.equal(
      shared.submittedInteger(form([["value", new File(["x"], "x.txt")]]), "value"),
      -1
    )
    assert.equal(shared.submittedInteger(form([]), "value"), -1)

    assert.equal(shared.submittedUserId(form([["userId", "7"]])), 7)
    assert.equal(shared.submittedUserId(form([["userId", "0"]])), 0)
    assert.equal(shared.submittedUserId(form([["userId", "-2"]])), 0)
    assert.equal(shared.submittedUserId(form([["userId", "2.5"]])), 0)
    assert.equal(shared.submittedUserId(form([["userId", new File(["x"], "x.txt")]])), 0)

    assert.deepEqual(
      shared.submittedIntegerList(
        form([
          ["roleIds", "4"],
          ["roleIds", "4"],
          ["roleIds", "2"],
          ["roleIds", "0"],
          ["roleIds", "-3"],
          ["roleIds", "3.5"],
          ["roleIds", "9007199254740992"],
          ["roleIds", new File(["x"], "x.txt")]
        ]),
        "roleIds"
      ),
      [4, 2]
    )
    assert.deepEqual(shared.submittedIntegerList(form([]), "roleIds"), [])

    assert.equal(shared.submittedRevision(form([["revision", "12"]]), "revision"), 12)
    assert.equal(shared.submittedRevision(form([["revision", "  "]]), "revision"), -1)
    assert.equal(shared.submittedRevision(form([["revision", "1.2"]]), "revision"), -1)
    assert.equal(
      shared.submittedRevision(
        form([["revision", new File(["x"], "x.txt")]]),
        "revision"
      ),
      -1
    )
  })

  test("normalizes member offsets, searches, and audit queries", () => {
    assert.equal(shared.MEMBER_LIST_PAGE_SIZE, 25)
    assert.equal(shared.requestedMembersOffset(request()), 0)
    assert.equal(shared.requestedMembersOffset(request("?membersOffset=50")), 50)
    assert.equal(shared.requestedMembersOffset(request("?membersOffset=0")), 0)
    assert.equal(shared.requestedMembersOffset(request("?membersOffset=-2")), 0)
    assert.equal(shared.requestedMembersOffset(request("?membersOffset=1.5")), 0)
    assert.equal(
      shared.requestedMembersOffset(request("?membersOffset=9007199254740992")),
      0
    )

    assert.equal(
      shared.requestedMembersSearch(request("?membersSearch=%20%20Alice%20")),
      "Alice"
    )
    assert.equal(shared.requestedMembersSearch(request()), "")

    assert.deepEqual(
      shared.requestedAuditQuery(
        request(
          "?auditEventType=%20member.join%20&auditEventTypePrefix=%20site_member.%20&auditCursor=9"
        ),
        23
      ),
      {
        scope: "site",
        site_id: 23,
        event_type: "member.join",
        event_type_prefix: "site_member.",
        cursor: 9,
        limit: 25
      }
    )
    assert.deepEqual(shared.requestedAuditQuery(request(), 23), {
      scope: "site",
      site_id: 23,
      limit: 25
    })
    assert.deepEqual(
      shared.requestedAuditQuery(request("?auditCursor=0&auditEventType=%20"), 23),
      {
        scope: "site",
        site_id: 23,
        limit: 25
      }
    )
    assert.deepEqual(shared.requestedAuditQuery(request("?auditCursor=-2"), 23), {
      scope: "site",
      site_id: 23,
      limit: 25
    })
  })

  test("validates and maps role permissions", () => {
    assert.deepEqual(
      shared.parseRolePermissions(
        JSON.stringify([
          { resource_type: "page", resource_category: null, action: "view" },
          { resource_type: "forum", resource_category: "general", action: "post" },
          { resource_type: "user", resource_category: 3, action: "edit" }
        ])
      ),
      [
        { resource_type: "page", resource_category: null, action: "view" },
        { resource_type: "forum", resource_category: "general", action: "post" },
        { resource_type: "user", resource_category: 3, action: "edit" }
      ]
    )

    assert.throws(() => shared.parseRolePermissions("not-json"), SyntaxError)
    for (const invalid of [
      null,
      new File(["x"], "permissions.json"),
      JSON.stringify({ resource_type: "page" }),
      JSON.stringify([null]),
      JSON.stringify(["permission"]),
      JSON.stringify([{ resource_category: null, action: "view" }]),
      JSON.stringify([{ resource_type: "page", resource_category: null }]),
      JSON.stringify([{ resource_type: "page", resource_category: true, action: "view" }])
    ] as FormDataEntryValue[]) {
      assert.throws(() => shared.parseRolePermissions(invalid), /Invalid permissions\./u)
    }
  })

  test("checks site role and trusted site context", async () => {
    roleState.calls = []
    roleState.roles = [
      {
        role_id: 9,
        site_id: 23,
        name: "Admin",
        description: "",
        from_wikidot: false,
        is_virtual: false,
        parent_role_id: null,
        revision: 1,
        created_at: "",
        updated_at: null,
        deleted_at: null
      }
    ]
    const context = { sessionToken: "session", siteId: 23 }
    const role = await shared.requireSiteRole(23, 9, context)
    assert.equal(role.role_id, 9)
    assert.deepEqual(roleState.calls, [[23, context]])
    await assert.rejects(
      shared.requireSiteRole(23, 10, context),
      (error: unknown) => error instanceof Error && error.message === "Permission denied."
    )

    assert.equal(shared.loadTrustedAdminSiteId(request(), 23), 23)
    assert.throws(
      () => shared.loadTrustedAdminSiteId(request(), 24),
      (error: unknown) => error instanceof Error && error.message === "Permission denied."
    )
  })

  test("returns authenticated action contexts and null for missing cookies", () => {
    const req = request()
    assert.deepEqual(shared.filterActionContext(req, cookies("session")), {
      sessionToken: "session",
      siteId: 23
    })
    assert.equal(shared.filterActionContext(req, cookies()), null)
    assert.deepEqual(shared.slugRuleActionContext(req, cookies("session")), {
      sessionToken: "session",
      siteId: 23
    })
    assert.equal(shared.slugRuleActionContext(req, cookies()), null)
    assert.equal(shared.emptyToNull("  value  "), "value")
    assert.equal(shared.emptyToNull("  "), null)
  })

  test("selects quick promotion roles and formats audit summaries", () => {
    const assignable = [
      { role_id: 1, name: "ADMIN" },
      { role_id: 2, name: "Moderator" },
      { role_id: 3, name: "staff" },
      { role_id: 4, name: "translator" }
    ]
    assert.deepEqual(
      members.availableQuickPromotionRoles(
        { roles: [{ role_id: 2, name: "Moderator", expires_at: null }] } as Parameters<
          typeof members.availableQuickPromotionRoles
        >[0],
        assignable
      ),
      [assignable[0], assignable[2]]
    )
    assert.deepEqual(
      members.availableQuickPromotionRoles({ roles: [] }, assignable),
      assignable.slice(0, 3)
    )

    assert.equal(
      members.formatAuditEventSummary("site_member.join"),
      "A new member joined your site"
    )
    assert.equal(
      members.formatAuditEventSummary("site_member.leave"),
      "A member left your site"
    )
    assert.equal(
      members.formatAuditEventSummary("site_member.remove"),
      "A member was removed from your site"
    )
    assert.equal(members.formatAuditEventSummary("other.event"), null)
  })

  test("filters members by all supported role filters", () => {
    const membersList = [
      { user_id: 1, roles: [{ role_id: 10, name: "Admin", expires_at: null }] },
      { user_id: 2, roles: [] },
      {
        user_id: 3,
        roles: [
          { role_id: 11, name: "Moderator", expires_at: null },
          { role_id: 10, name: "Admin", expires_at: null }
        ]
      }
    ] as Parameters<typeof members.filterMembersByRole>[0]
    assert.equal(members.filterMembersByRole(membersList, "all"), membersList)
    assert.equal(members.filterMembersByRole(membersList, ""), membersList)
    assert.deepEqual(
      members.filterMembersByRole(membersList, "unassigned").map((m) => m.user_id),
      [2]
    )
    assert.deepEqual(
      members.filterMembersByRole(membersList, "10").map((m) => m.user_id),
      [1, 3]
    )
    assert.deepEqual(
      members.filterMembersByRole(membersList, "11").map((m) => m.user_id),
      [3]
    )
    assert.deepEqual(
      members.filterMembersByRole(membersList, "not-a-number"),
      membersList
    )
    assert.deepEqual(members.filterMembersByRole(membersList, "0"), [])
  })

  test("summarizes assigned and unassigned members", () => {
    const membersList = [
      { user_id: 1, roles: [{ role_id: 10, name: "Admin", expires_at: null }] },
      { user_id: 2, roles: [] },
      {
        user_id: 3,
        roles: [
          { role_id: 10, name: "Admin", expires_at: null },
          { role_id: 11, name: "Moderator", expires_at: null }
        ]
      }
    ] as Parameters<typeof members.summarizeMemberRoles>[0]
    assert.deepEqual(
      members.summarizeMemberRoles(membersList, [
        { role_id: 10, name: "Admin" },
        { role_id: 11, name: "Moderator" },
        { role_id: 12, name: "Translator" }
      ]),
      {
        roleCounts: [
          { roleId: 10, name: "Admin", count: 2 },
          { roleId: 11, name: "Moderator", count: 1 },
          { roleId: 12, name: "Translator", count: 0 }
        ],
        unassignedCount: 1
      }
    )
  })

  test("validates member removal and ban input boundaries", () => {
    assert.equal(
      members.validateMemberRemoveAndBanInput({
        userId: Number.NaN,
        publicReason: "valid",
        privateReason: ""
      }),
      "Invalid member target."
    )
    assert.equal(
      members.validateMemberRemoveAndBanInput({
        userId: 0,
        publicReason: "valid",
        privateReason: ""
      }),
      "Invalid member target."
    )
    assert.equal(
      members.validateMemberRemoveAndBanInput({
        userId: 1,
        publicReason: "  ",
        privateReason: ""
      }),
      "Ban reason is required and must be 200 characters or fewer."
    )
    assert.equal(
      members.validateMemberRemoveAndBanInput({
        userId: 1,
        publicReason: "x".repeat(201),
        privateReason: ""
      }),
      "Ban reason is required and must be 200 characters or fewer."
    )
    assert.equal(
      members.validateMemberRemoveAndBanInput({
        userId: 1,
        publicReason: "x".repeat(200),
        privateReason: "y".repeat(501)
      }),
      "Private ban note must be 500 characters or fewer."
    )
    assert.equal(
      members.validateMemberRemoveAndBanInput({
        userId: 1,
        publicReason: "  valid reason  ",
        privateReason: "y".repeat(500)
      }),
      null
    )
  })
})
