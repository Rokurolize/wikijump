import assert from "node:assert/strict"
import test from "node:test"

import {
  adminSectionUses,
  adminTranslationKeys,
  parseAdminSection,
  projectAdminViewData,
  requestedAdminSection
} from "../src/lib/admin/admin-sections.ts"

test("admin sections accept the fixed names and documented aliases", () => {
  assert.equal(parseAdminSection("members"), "members")
  assert.equal(parseAdminSection(" SETTINGS "), "site")
  assert.equal(parseAdminSection("permissions"), "roles")
  assert.equal(parseAdminSection("unknown"), null)
  assert.equal(parseAdminSection(undefined), null)
  assert.equal(requestedAdminSection(new Request("https://example.test/-/admin")), "all")
  assert.equal(
    requestedAdminSection(new Request("https://example.test/-/admin?section=moderation")),
    "moderation"
  )
  assert.equal(
    requestedAdminSection(new Request("https://example.test/-/admin?section=unknown")),
    "all"
  )
})

test("section projections retain the shell and remove inactive data", () => {
  const data = {
    view: "site_found" as const,
    adminSection: "members" as const,
    html: undefined,
    internationalization: { "admin-members.heading": "Members" },
    siteMembers: { total: 0 },
    roles: [],
    siteFilters: { filters: [] },
    site: { site_id: 17 }
  }

  assert.deepEqual(projectAdminViewData(data, "members"), {
    view: "site_found",
    adminSection: "members",
    internationalization: { "admin-members.heading": "Members" },
    siteMembers: { total: 0 },
    roles: []
  })
  assert.deepEqual(projectAdminViewData(data, "all"), data)
  assert.equal(adminSectionUses("all", "audit"), true)
  assert.equal(adminSectionUses("members", "audit"), false)
})

test("translation key groups keep shared chrome and active section keys", () => {
  const keys = {
    edit: {},
    "footer-license-unless": { license: "CC" },
    "admin-unauthorized": {},
    "admin-members.heading": {},
    "admin-audit.heading": {},
    "admin-filters.heading": {}
  }

  assert.deepEqual(Object.keys(adminTranslationKeys(keys, "members")), [
    "edit",
    "footer-license-unless",
    "admin-unauthorized",
    "admin-members.heading"
  ])
  assert.deepEqual(Object.keys(adminTranslationKeys(keys, "all")), Object.keys(keys))
})
