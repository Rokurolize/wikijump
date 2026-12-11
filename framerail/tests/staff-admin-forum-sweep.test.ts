import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

let vite: Awaited<ReturnType<typeof createTestViteServer>>

before(async () => {
  vite = await createTestViteServer()
})

after(async () => {
  if (vite) await vite.close()
})

test("#2848 availableQuickPromotionRoles surfaces unheld moderator, admin, and staff roles", async () => {
  const { availableQuickPromotionRoles } = await vite.ssrLoadModule(
    "/src/lib/admin/member-management.ts"
  )

  const assignableRoles = [
    { role_id: 1, name: "admin" },
    { role_id: 2, name: "moderator" },
    { role_id: 3, name: "staff" },
    { role_id: 4, name: "translator" }
  ]

  const plainMember = { roles: [] }
  assert.deepEqual(
    availableQuickPromotionRoles(plainMember, assignableRoles).map(
      (r: SsrModuleExport) => r.name
    ),
    ["admin", "moderator", "staff"]
  )

  const modMember = { roles: [{ role_id: 2, name: "moderator" }] }
  assert.deepEqual(
    availableQuickPromotionRoles(modMember, assignableRoles).map(
      (r: SsrModuleExport) => r.name
    ),
    ["admin", "staff"]
  )
})

test("#2847 formatAuditEventSummary distinguishes member join, leave, and remove events", async () => {
  const { formatAuditEventSummary } = await vite.ssrLoadModule(
    "/src/lib/admin/member-management.ts"
  )

  assert.equal(
    formatAuditEventSummary("site_member.join"),
    "A new member joined your site"
  )
  assert.equal(formatAuditEventSummary("site_member.leave"), "A member left your site")
  assert.equal(
    formatAuditEventSummary("site_member.remove"),
    "A member was removed from your site"
  )
  assert.equal(formatAuditEventSummary("page.edit"), null)
})

test("#2852 resolvePageCommentsRedirect returns discussion URL when comments route option is set", async () => {
  const { resolvePageCommentsRedirect } = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page.ts"
  )

  assert.equal(
    resolvePageCommentsRedirect({ comments: true }, "/forum/t-123/my-page"),
    "/forum/t-123/my-page"
  )
  assert.equal(
    resolvePageCommentsRedirect({ comments: false }, "/forum/t-123/my-page"),
    null
  )
  assert.equal(resolvePageCommentsRedirect({ comments: true }, null), null)
  assert.equal(resolvePageCommentsRedirect(undefined, "/forum/t-123/my-page"), null)
})
