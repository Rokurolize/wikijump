import assert from "node:assert/strict"
import { after, afterEach, beforeEach, describe, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type RequestCall = (
  method: string,
  params: unknown,
  context?: unknown
) => Promise<unknown>
type Call = { method: string; params: unknown; context?: unknown }

const hooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const moderation = await import("../src/lib/server/deepwell/moderation.ts")
const filter = await import("../src/lib/server/deepwell/filter.ts")
const audit = await import("../src/lib/server/deepwell/audit.ts")
const siteBlock = await import("../src/lib/server/deepwell/site-block.ts")
const username = await import("../src/lib/server/deepwell/user/username.ts")

const rpcClient = client as unknown as { request: RequestCall }
const originalRequest = rpcClient.request
const result = { ok: true }
const requestContext = { sessionToken: "coverage-session", siteId: 17, page: "example" }

const assertRequest = async <T>(
  invoke: () => Promise<T>,
  method: string,
  params: unknown,
  context: unknown,
  response: T = result as T
) => {
  const calls: Call[] = []
  rpcClient.request = async (calledMethod, calledParams, calledContext) => {
    calls.push({ method: calledMethod, params: calledParams, context: calledContext })
    return response as unknown
  }

  assert.strictEqual(await invoke(), response)
  assert.deepEqual(calls, [{ method, params, context }])
}

describe("Deepwell moderation, filter, audit, site-block, and username adapters", () => {
  beforeEach(() => {
    rpcClient.request = originalRequest
  })

  afterEach(() => {
    rpcClient.request = originalRequest
  })

  after(() => {
    hooks.deregister()
  })

  test("moderation review and ban search wrappers forward every parameter and default context", async () => {
    await assertRequest(
      () => moderation.moderationReviewList(17, "open", requestContext),
      "moderation_review_list",
      { site_id: 17, status: "open", cursor: null, limit: 20 },
      requestContext
    )
    await assertRequest(
      () => moderation.moderationReviewList(undefined, null),
      "moderation_review_list",
      { site_id: null, status: null, cursor: null, limit: 20 },
      {}
    )
    await assertRequest(
      () => moderation.moderationReviewGet(42, requestContext),
      "moderation_review_get",
      { review_item_id: 42 },
      requestContext
    )
    await assertRequest(
      () => moderation.moderationReviewGet(43),
      "moderation_review_get",
      { review_item_id: 43 },
      {}
    )
    await assertRequest(
      () =>
        moderation.moderationReviewResolve(
          42,
          "dismissed",
          "No violation",
          "192.0.2.10",
          requestContext
        ),
      "moderation_review_resolve",
      {
        review_item_id: 42,
        outcome: "dismissed",
        resolution_note: "No violation",
        ip_address: "192.0.2.10"
      },
      requestContext
    )
    await assertRequest(
      () => moderation.moderationReviewResolve(43, "actioned", null, "192.0.2.11"),
      "moderation_review_resolve",
      {
        review_item_id: 43,
        outcome: "actioned",
        resolution_note: null,
        ip_address: "192.0.2.11"
      },
      {}
    )
    await assertRequest(
      () => moderation.banSearchLookup(17, "alice", "192.0.2.12", requestContext),
      "wikidot_ban_search_module",
      { site_id: 17, user: "alice", ip_address: "192.0.2.12" },
      requestContext
    )
    await assertRequest(
      () => moderation.banSearchLookup(18, "bob", "192.0.2.13"),
      "wikidot_ban_search_module",
      { site_id: 18, user: "bob", ip_address: "192.0.2.13" },
      {}
    )
  })

  test("filter wrappers normalize optional fields and forward rule values", async () => {
    await assertRequest(
      () => filter.filterList(17, "Page", true, 5, 25, requestContext),
      "filter_list",
      { site_id: 17, filter_type: "Page", deleted: true, cursor: 5, limit: 25 },
      requestContext
    )
    await assertRequest(
      () => filter.filterList(undefined),
      "filter_list",
      { site_id: null, filter_type: null, deleted: null, cursor: null, limit: 100 },
      {}
    )
    await assertRequest(
      () => filter.filterList(null, undefined, false, 0, 0, requestContext),
      "filter_list",
      { site_id: null, filter_type: null, deleted: false, cursor: 0, limit: 0 },
      requestContext
    )

    assert.deepEqual(
      filter.filterValues(
        "spam",
        "Block spam",
        ["User", "Email", "Page", "File", "Forum", "Message"],
        true,
        "regex",
        "block",
        "No spam"
      ),
      {
        affects_user: true,
        affects_email: true,
        affects_page: true,
        affects_file: true,
        affects_forum: true,
        affects_message: true,
        match_kind: "regex",
        severity: "block",
        public_reason: "No spam",
        case_sensitive: true,
        regex: "spam",
        description: "Block spam"
      }
    )
    assert.deepEqual(
      filter.filterValues("^foo$", "Flag link", [], false, "substring", "flag", null),
      {
        affects_user: false,
        affects_email: false,
        affects_page: false,
        affects_file: false,
        affects_forum: false,
        affects_message: false,
        match_kind: "substring",
        severity: "flag",
        public_reason: null,
        case_sensitive: false,
        regex: "^foo$",
        description: "Flag link"
      }
    )

    const values = filter.filterValues(
      "bad",
      "Rule",
      ["User", "Page"],
      false,
      "regex",
      "flag",
      "Reason"
    )

    await assertRequest(
      () => filter.filterCreate(17, values, "192.0.2.20", requestContext),
      "filter_create",
      { site_id: 17, ...values, ip_address: "192.0.2.20" },
      requestContext
    )
    await assertRequest(
      () => filter.filterCreate(null, values, "192.0.2.21"),
      "filter_create",
      { site_id: null, ...values, ip_address: "192.0.2.21" },
      {}
    )
    await assertRequest(
      () => filter.filterUpdate(7, values, "192.0.2.22", requestContext),
      "filter_update",
      { filter_id: 7, ...values, ip_address: "192.0.2.22" },
      requestContext
    )
    await assertRequest(
      () => filter.filterUpdate(8, values, "192.0.2.23"),
      "filter_update",
      { filter_id: 8, ...values, ip_address: "192.0.2.23" },
      {}
    )
    await assertRequest(
      () => filter.filterDelete(7, "192.0.2.24", requestContext),
      "filter_delete",
      { filter_id: 7, ip_address: "192.0.2.24" },
      requestContext
    )
    await assertRequest(
      () => filter.filterDelete(8, "192.0.2.25"),
      "filter_delete",
      { filter_id: 8, ip_address: "192.0.2.25" },
      {}
    )
    await assertRequest(
      () => filter.filterRestore(7, "192.0.2.26", requestContext),
      "filter_restore",
      { filter_id: 7, ip_address: "192.0.2.26" },
      requestContext
    )
    await assertRequest(
      () => filter.filterRestore(8, "192.0.2.27"),
      "filter_restore",
      { filter_id: 8, ip_address: "192.0.2.27" },
      {}
    )
  })

  test("audit wrappers forward queries, monitors, and deletions", async () => {
    const query = {
      scope: "site" as const,
      site_id: 17,
      event_type: "page_edit",
      limit: 25
    }

    await assertRequest(
      () => audit.auditLogList(query, requestContext),
      "audit_log_list",
      { query },
      requestContext
    )
    await assertRequest(
      () =>
        audit.auditMonitorCreate(
          { name: "Edit monitor", query, ipAddress: "192.0.2.30" },
          requestContext
        ),
      "audit_monitor_create",
      { name: "Edit monitor", query, ip_address: "192.0.2.30" },
      requestContext
    )
    await assertRequest(
      () => audit.auditMonitorList(17, requestContext),
      "audit_monitor_list",
      { scope: "site", site_id: 17 },
      requestContext
    )
    await assertRequest(
      () => audit.auditMonitorDelete(9, "192.0.2.31", requestContext),
      "audit_monitor_delete",
      { monitor_id: 9, ip_address: "192.0.2.31" },
      requestContext
    )
  })

  test("site block wrappers forward calls and expose translation keys", async () => {
    await assertRequest(
      () => siteBlock.siteBlockCreate("scp-wiki", requestContext),
      "site_block_create",
      { site: "scp-wiki" },
      requestContext
    )
    await assertRequest(
      () => siteBlock.siteBlockRemove(9, requestContext),
      "site_block_remove",
      { relation_id: 9 },
      requestContext
    )
    await assertRequest(
      () => siteBlock.siteBlockList(requestContext),
      "site_block_list",
      {},
      requestContext
    )
    assert.deepEqual(siteBlock.siteBlockKeys(), {
      "site-blocks.heading": {},
      "site-blocks.description": {},
      "site-blocks.site-label": {},
      "site-blocks.site-help": {},
      "site-blocks.block": {},
      "site-blocks.unblock": {},
      "site-blocks.empty": {},
      "site-blocks.blocked": {},
      "site-blocks.unblocked": {},
      "site-blocks.error": {},
      "site-blocks.error-site": {},
      "site-blocks.error-member": {}
    })
  })

  test("username history and resolution wrappers forward identifiers and default context", async () => {
    await assertRequest(
      () => username.userUsernameHistory(42, requestContext),
      "user_username_history",
      { user: 42 },
      requestContext
    )
    await assertRequest(
      () => username.userUsernameHistory("alice"),
      "user_username_history",
      { user: "alice" },
      {}
    )
    await assertRequest(
      () => username.userResolveUsername("alice", requestContext),
      "user_resolve_username",
      { username: "alice" },
      requestContext
    )
    await assertRequest(
      () => username.userResolveUsername("bob"),
      "user_resolve_username",
      { username: "bob" },
      {}
    )
  })
})
