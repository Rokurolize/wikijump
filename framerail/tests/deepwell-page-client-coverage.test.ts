import assert from "node:assert/strict"
import { after, afterEach, describe, test } from "node:test"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

import type { RequestContext } from "../src/lib/server/request-context.ts"
import type { Layout as LayoutType } from "../src/lib/types.ts"

const hooks = registerPageActionModuleHooks()
const page = await import("../src/lib/server/deepwell/page.ts")
const { DEEPWELL_PERMISSION_DENIED } =
  await import("../src/lib/server/deepwell/public-error.ts")
const { client } = await import("../src/lib/server/deepwell/index.ts")
const { Layout, PageLockType } = await import("../src/lib/types.ts")

type RequestFn = (method: string, params: unknown, context: unknown) => Promise<unknown>

interface RecordedCall {
  method: string
  params: unknown
  context: unknown
}

const rpcClient = client as unknown as { request: RequestFn }
const originalRequest = rpcClient.request
const context: RequestContext = {
  sessionToken: "session-17",
  siteId: 17,
  page: "sample"
}
const iso = (day: number) => `2025-01-${String(day).padStart(2, "0")}T00:00:00.000Z`

const pageRevisionFixture = (
  revisionId: number,
  revisionNumber: number,
  createdAt: string
) => ({
  revision_id: revisionId,
  revision_type: "regular",
  created_at: createdAt,
  updated_at: null,
  from_wikidot: false,
  revision_number: revisionNumber,
  page_id: 23,
  site_id: 17,
  user_id: 7,
  author: null,
  changes: ["body"],
  wikitext: null,
  compiled_body_html: null,
  compiled_body_styles: null,
  compiled_top_bar_html: null,
  compiled_side_bar_html: null,
  compiled_at: createdAt,
  compiled_generator: "wikijump",
  comments: `revision ${revisionNumber}`,
  hidden: [],
  title: "Title",
  alt_title: null,
  slug: "sample",
  tags: []
})

const fileRevisionFixture = (
  revisionId: number,
  revisionNumber: number,
  createdAt: string
) => ({
  revision_id: revisionId,
  revision_type: "regular",
  created_at: createdAt,
  revision_number: revisionNumber,
  file_id: 9,
  page_id: 23,
  site_id: 17,
  user_id: 7,
  author: null,
  changes: ["files"],
  comments: "file revision"
})

interface AdapterCase {
  name: string
  call: (ctx: RequestContext) => Promise<unknown>
  method: string
  params: unknown
}

const simpleAdapters: AdapterCase[] = [
  {
    name: "pageRedirectStatus",
    call: (ctx) => page.pageRedirectStatus(17, 23, ctx),
    method: "page_redirect_status",
    params: { site_id: 17, page: 23 }
  },
  {
    name: "pageGet",
    call: (ctx) => page.pageGet(17, "sample", ctx),
    method: "page_get",
    params: {
      site_id: 17,
      page: "sample",
      details: { compiled_html: false, wikitext: false }
    }
  },
  {
    name: "pageViewPermission",
    call: (ctx) => page.pageViewPermission(17, 23, ctx),
    method: "page_view_permission",
    params: { site_id: 17, page: 23 }
  },
  {
    name: "pageBacklinksView",
    call: (ctx) => page.pageBacklinksView(17, "sample", ctx),
    method: "page_backlinks_view",
    params: { site_id: 17, page: "sample" }
  },
  {
    name: "pageChildrenTreeView",
    call: (ctx) => page.pageChildrenTreeView(17, 23, ctx),
    method: "page_children_tree_view",
    params: { site_id: 17, page: 23 }
  },
  {
    name: "pageDraftSave",
    call: (ctx) =>
      page.pageDraftSave(
        {
          siteId: 17,
          userId: 7,
          pageId: 23,
          slug: "sample",
          title: "Title",
          wikitext: "content",
          comments: "draft"
        },
        ctx
      ),
    method: "page_draft_save",
    params: {
      site_id: 17,
      user_id: 7,
      page_id: 23,
      slug: "sample",
      title: "Title",
      wikitext: "content",
      comments: "draft"
    }
  },
  {
    name: "pageDraftGet",
    call: (ctx) =>
      page.pageDraftGet({ siteId: 17, userId: 7, pageId: 23, slug: "sample" }, ctx),
    method: "page_draft_get",
    params: { site_id: 17, user_id: 7, page_id: 23, slug: "sample" }
  },
  {
    name: "pageDraftExists",
    call: (ctx) => page.pageDraftExists({ siteId: 17, userId: 7, slug: "sample" }, ctx),
    method: "page_draft_exists",
    params: { site_id: 17, user_id: 7, page_id: undefined, slug: "sample" }
  },
  {
    name: "pageDraftRemove",
    call: (ctx) => page.pageDraftRemove({ siteId: 17, userId: 7, slug: "sample" }, ctx),
    method: "page_draft_remove",
    params: { site_id: 17, user_id: 7, page_id: undefined, slug: "sample" }
  },
  {
    name: "siteToolsOrphanedPages",
    call: (ctx) => page.siteToolsOrphanedPages(17, ctx),
    method: "site_tools_orphaned_pages",
    params: { site_id: 17 }
  },
  {
    name: "siteToolsWantedPages",
    call: (ctx) => page.siteToolsWantedPages(17, ctx),
    method: "site_tools_wanted_pages",
    params: { site_id: 17 }
  },
  {
    name: "siteToolsListDrafts",
    call: (ctx) => page.siteToolsListDrafts(17, ctx),
    method: "site_tools_list_drafts",
    params: { site_id: 17 }
  },
  {
    name: "pageWatchers",
    call: (ctx) => page.pageWatchers(17, 23, ctx),
    method: "page_watchers",
    params: { site_id: 17, page_id: 23 }
  },
  {
    name: "pageWhoRated",
    call: (ctx) => page.pageWhoRated(17, 23, ctx),
    method: "page_who_rated",
    params: { site_id: 17, page_id: 23 }
  },
  {
    name: "pageMetaTags",
    call: (ctx) => page.pageMetaTags(17, 23, ctx),
    method: "page_meta_tags",
    params: { site_id: 17, page_id: 23 }
  },
  {
    name: "wikidotSiteChangesFeed",
    call: (ctx) => page.wikidotSiteChangesFeed(17, ctx),
    method: "wikidot_site_changes_feed",
    params: { site_id: 17 }
  },
  {
    name: "pageMetaTagSet",
    call: (ctx) => page.pageMetaTagSet(17, 23, "og:title", "Title", true, ctx),
    method: "page_meta_tag_set",
    params: {
      site_id: 17,
      page_id: 23,
      name: "og:title",
      content: "Title",
      all_pages: true
    }
  },
  {
    name: "pageMetaTagDelete",
    call: (ctx) => page.pageMetaTagDelete(17, 23, "og:title", false, ctx),
    method: "page_meta_tag_delete",
    params: { site_id: 17, page_id: 23, name: "og:title", all_pages: false }
  },
  {
    name: "siteMetaTags",
    call: (ctx) => page.siteMetaTags(17, ctx),
    method: "site_meta_tags",
    params: { site_id: 17 }
  },
  {
    name: "siteMetaTagSet",
    call: (ctx) => page.siteMetaTagSet(17, "og:title", "Title", ctx),
    method: "site_meta_tag_set",
    params: { site_id: 17, name: "og:title", content: "Title" }
  },
  {
    name: "siteMetaTagDelete",
    call: (ctx) => page.siteMetaTagDelete(17, "og:title", ctx),
    method: "site_meta_tag_delete",
    params: { site_id: 17, name: "og:title" }
  },
  {
    name: "pageEditPermission",
    call: (ctx) => page.pageEditPermission(ctx),
    method: "page_edit_permission",
    params: {}
  },
  {
    name: "pageMovePermission",
    call: (ctx) => page.pageMovePermission(ctx),
    method: "page_move_permission",
    params: {}
  },
  {
    name: "pageDeletePermission",
    call: (ctx) => page.pageDeletePermission(ctx),
    method: "page_delete_permission",
    params: {}
  },
  {
    name: "wikidotPagePreview",
    call: (ctx) => page.wikidotPagePreview(17, "Title", "**text**", true, ctx),
    method: "wikidot_page_preview",
    params: {
      site_id: 17,
      title: "Title",
      wikitext: "**text**",
      syntax_only: true
    }
  },
  {
    name: "wikidotPageDiscussionCreate",
    call: (ctx) => page.wikidotPageDiscussionCreate(17, 23, ctx),
    method: "wikidot_page_discussion_create",
    params: { site_id: 17, page_id: 23 }
  },
  {
    name: "pageRevisionById",
    call: (ctx) => page.pageRevisionById(17, 41, true, false, ctx),
    method: "page_revision_get_by_id",
    params: {
      site_id: 17,
      revision_id: 41,
      details: { compiled_html: true, wikitext: false }
    }
  },
  {
    name: "pageRevisionDiff",
    call: (ctx) => page.pageRevisionDiff(17, 23, 1, 2, ctx),
    method: "page_revision_diff",
    params: {
      site_id: 17,
      page_id: 23,
      from_revision_number: 1,
      to_revision_number: 2
    }
  }
]

const requiredContextAdapters: AdapterCase[] = [
  {
    name: "pageDeletionDecide",
    call: (ctx) => page.pageDeletionDecide(23, 41, "approve", ctx),
    method: "page_deletion_decide",
    params: { page_id: 23, last_revision_id: 41, decision: "approve" }
  },
  {
    name: "wikidotLegacySetTags",
    call: (ctx) =>
      page.wikidotLegacySetTags(23, 41, 0, "fingerprint", 7, "192.0.2.7", ctx),
    method: "wikidot_legacy_set_tags",
    params: {
      page_id: 23,
      last_revision_id: 41,
      action_index: 0,
      action_fingerprint: "fingerprint",
      user_id: 7,
      ip_address: "192.0.2.7"
    }
  },
  {
    name: "pageVoteList",
    call: (ctx) => page.pageVoteList(23, ctx),
    method: "vote_list",
    params: {
      type: "Page",
      id: 23,
      deleted: false,
      disabled: false,
      start_id: 0,
      limit: 100
    }
  },
  {
    name: "pageVoteGet",
    call: (ctx) => page.pageVoteGet(23, 7, ctx),
    method: "vote_get",
    params: { page_id: 23, user_id: 7 }
  },
  {
    name: "pageVoteCast",
    call: (ctx) => page.pageVoteCast(23, 1, ctx),
    method: "vote_set",
    params: { page_id: 23, value: 1 }
  },
  {
    name: "pageVoteRemove",
    call: (ctx) => page.pageVoteRemove(23, ctx),
    method: "vote_remove",
    params: { page_id: 23 }
  },
  {
    name: "wikidotLegacyRate",
    call: (ctx) => page.wikidotLegacyRate(23, 41, 0, "fingerprint", ctx),
    method: "wikidot_legacy_rate",
    params: {
      page_id: 23,
      last_revision_id: 41,
      action_index: 0,
      action_fingerprint: "fingerprint"
    }
  },
  {
    name: "pageTheme",
    call: (ctx) => page.pageTheme(17, 23, 7, "192.0.2.7", { type: "inherit" }, ctx),
    method: "page_set_theme",
    params: {
      site_id: 17,
      page_id: 23,
      user_id: 7,
      ip_address: "192.0.2.7",
      theme: { type: "inherit" }
    }
  },
  {
    name: "pageParentUpdate",
    call: (ctx) => page.pageParentUpdate(17, 23, 7, ["parent"], ["old"], ctx),
    method: "parent_update",
    params: {
      site_id: 17,
      child: 23,
      user_id: 7,
      add: ["parent"],
      remove: ["old"]
    }
  },
  {
    name: "pageRestore",
    call: (ctx) => page.pageRestore(17, 23, 7, "192.0.2.7", "restore reason", ctx),
    method: "page_restore",
    params: {
      site_id: 17,
      page_id: 23,
      user_id: 7,
      ip_address: "192.0.2.7",
      revision_comments: "restore reason"
    }
  },
  {
    name: "pageLockHistory",
    call: (ctx) => page.pageLockHistory(23, ctx),
    method: "page_lock_get_history",
    params: { page: 23 }
  },
  {
    name: "pageLockRemove",
    call: (ctx) => page.pageLockRemove(23, "192.0.2.7", ctx),
    method: "page_lock_remove",
    params: { page: 23, ip_address: "192.0.2.7" }
  },
  {
    name: "pageLockWhitelistGet",
    call: (ctx) => page.pageLockWhitelistGet(23, ctx),
    method: "page_lock_whitelist_get",
    params: { page: 23 }
  },
  {
    name: "pageLockWhitelistSet",
    call: (ctx) => page.pageLockWhitelistSet(23, [7, 8], "192.0.2.7", ctx),
    method: "page_lock_whitelist_set",
    params: { page: 23, user_ids: [7, 8], ip_address: "192.0.2.7" }
  },
  {
    name: "pageLockReleaseGet",
    call: (ctx) => page.pageLockReleaseGet(23, ctx),
    method: "page_lock_release_get",
    params: { page: 23 }
  },
  {
    name: "pageLockReleaseGrant",
    call: (ctx) =>
      page.pageLockReleaseGrant(
        23,
        7,
        "2025-02-01T00:00:00.000Z",
        "release reason",
        "192.0.2.7",
        ctx
      ),
    method: "page_lock_release_grant",
    params: {
      page: 23,
      user_id: 7,
      expires_at: "2025-02-01T00:00:00.000Z",
      reason: "release reason",
      ip_address: "192.0.2.7"
    }
  },
  {
    name: "pageLockReleaseRevoke",
    call: (ctx) => page.pageLockReleaseRevoke(23, 41, "192.0.2.7", ctx),
    method: "page_lock_release_revoke",
    params: { page: 23, release_id: 41, ip_address: "192.0.2.7" }
  },
  {
    name: "pageHoldCreate",
    call: (ctx) => page.pageHoldCreate(23, "hold reason", "192.0.2.7", ctx),
    method: "page_hold_create",
    params: { page: 23, reason: "hold reason", ip_address: "192.0.2.7" }
  },
  {
    name: "pageHoldLift",
    call: (ctx) => page.pageHoldLift(23, "192.0.2.7", ctx),
    method: "page_hold_lift",
    params: { page: 23, ip_address: "192.0.2.7" }
  },
  {
    name: "pageHoldGet",
    call: (ctx) => page.pageHoldGet(23, ctx),
    method: "page_hold_get",
    params: { page: 23 }
  },
  {
    name: "pageHoldGetHistory",
    call: (ctx) => page.pageHoldGetHistory(23, ctx),
    method: "page_hold_get_history",
    params: { page: 23 }
  },
  {
    name: "pageSetRatingDisabled",
    call: (ctx) => page.pageSetRatingDisabled(17, 23, 7, true, "192.0.2.7", ctx),
    method: "page_set_rating_disabled",
    params: {
      site_id: 17,
      page_id: 23,
      user_id: 7,
      rating_disabled: true,
      ip_address: "192.0.2.7"
    }
  },
  {
    name: "pageSetRestrictions",
    call: (ctx) => page.pageSetRestrictions(17, 23, 7, true, false, "192.0.2.7", ctx),
    method: "page_set_restrictions",
    params: {
      site_id: 17,
      page_id: 23,
      user_id: 7,
      source_restricted: true,
      history_restricted: false,
      ip_address: "192.0.2.7"
    }
  },
  {
    name: "pageSetLicense",
    call: (ctx) => page.pageSetLicense(17, 23, 7, "cc-by-sa-4.0", "", "192.0.2.7", ctx),
    method: "page_set_license",
    params: {
      site_id: 17,
      page_id: 23,
      user_id: 7,
      license: "cc-by-sa-4.0",
      license_other: "",
      ip_address: "192.0.2.7"
    }
  }
]

describe("Deepwell page client coverage", () => {
  afterEach(() => {
    rpcClient.request = originalRequest
  })

  after(() => {
    hooks.deregister()
  })

  test("default-context adapters forward methods, payloads, and contexts", async () => {
    for (const adapter of simpleAdapters) {
      for (const ctx of [undefined, context] as const) {
        const response = { method: adapter.method }
        const calls: RecordedCall[] = []
        rpcClient.request = async (method, params, recordedContext) => {
          calls.push({ method, params, context: recordedContext })
          return response
        }
        assert.strictEqual(await adapter.call(ctx), response, adapter.name)
        assert.deepEqual(
          calls,
          [
            {
              method: adapter.method,
              params: adapter.params,
              context: ctx ?? {}
            }
          ],
          adapter.name
        )
      }
    }
  })

  test("required-context adapters forward methods, payloads, and contexts", async () => {
    for (const adapter of requiredContextAdapters) {
      const response = { method: adapter.method }
      const calls: RecordedCall[] = []
      rpcClient.request = async (method, params, recordedContext) => {
        calls.push({ method, params, context: recordedContext })
        return response
      }
      assert.strictEqual(await adapter.call(context), response, adapter.name)
      assert.deepEqual(
        calls,
        [{ method: adapter.method, params: adapter.params, context }],
        adapter.name
      )
    }
  })

  test("pageDelete checks permission and rejects unauthorized deletion", async () => {
    const calls: RecordedCall[] = []
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return {
        can_delete: false,
        staff_override: false,
        consensus: null
      }
    }

    await assert.rejects(
      page.pageDelete(
        {
          siteId: 17,
          pageId: 23,
          userId: 7,
          userIpAddr: "192.0.2.7",
          slug: "sample",
          lastRevisionId: 41,
          revisionComments: "delete"
        },
        context
      ),
      (error: unknown) => {
        assert.ok(error instanceof Error)
        assert.equal(error.message, "Page deletion is not authorized.")
        assert.equal(
          (error as Error & { code?: number }).code,
          DEEPWELL_PERMISSION_DENIED
        )
        return true
      }
    )
    assert.deepEqual(calls, [
      {
        method: "page_delete_permission",
        params: {},
        context: { ...context, siteId: 17, page: 23 }
      }
    ])
  })

  test("pageDelete forwards numeric and slug page references plus optional fields", async () => {
    const calls: RecordedCall[] = []
    const deletionResponse = { page_id: 23, revision_id: 42, revision_number: 3 }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      if (method === "page_delete_permission") {
        return { can_delete: true, staff_override: false, consensus: null }
      }
      if (method === "page_delete") return deletionResponse
      throw new Error(`Unexpected method ${method}`)
    }
    const requestContext = {
      sessionToken: "delete-session",
      siteId: 99,
      page: "old"
    }

    assert.strictEqual(
      await page.pageDelete(
        {
          siteId: 17,
          pageId: 23,
          userId: 7,
          userIpAddr: "192.0.2.7",
          slug: "sample",
          lastRevisionId: 41,
          revisionComments: "cleanup",
          deletionMessage: "spam"
        },
        requestContext
      ),
      deletionResponse
    )
    assert.strictEqual(
      await page.pageDelete(
        {
          siteId: 17,
          pageId: undefined,
          userId: 8,
          userIpAddr: "192.0.2.8",
          slug: "sample",
          lastRevisionId: 42,
          revisionComments: undefined,
          deletionMessage: undefined
        },
        requestContext
      ),
      deletionResponse
    )

    assert.deepEqual(calls, [
      {
        method: "page_delete_permission",
        params: {},
        context: { ...requestContext, siteId: 17, page: 23 }
      },
      {
        method: "page_delete",
        params: {
          site_id: 17,
          page: 23,
          user_id: 7,
          ip_address: "192.0.2.7",
          last_revision_id: 41,
          revision_comments: "cleanup",
          deletion_message: "spam"
        },
        context: requestContext
      },
      {
        method: "page_delete_permission",
        params: {},
        context: { ...requestContext, siteId: 17, page: "sample" }
      },
      {
        method: "page_delete",
        params: {
          site_id: 17,
          page: "sample",
          user_id: 8,
          ip_address: "192.0.2.8",
          last_revision_id: 42,
          revision_comments: ""
        },
        context: requestContext
      }
    ])
    assert.equal("deletion_message" in (calls[3]!.params as object), false)
  })

  test("pageEdit forwards create and edit payloads with layout normalization", async () => {
    const calls: RecordedCall[] = []
    const response = { revision_id: 41, revision_number: 2 }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }
    const baseInput = {
      siteId: 17,
      userId: 7,
      userIpAddr: "192.0.2.7",
      slug: "sample",
      lastRevisionId: 41,
      revisionComments: "edit",
      wikitext: "content",
      title: "Title",
      altTitle: "Alt title",
      tags: ["tag"]
    }

    assert.strictEqual(
      await page.pageEdit(
        {
          ...baseInput,
          pageId: undefined,
          layout: undefined,
          bypassFilter: undefined
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageEdit(
        {
          ...baseInput,
          pageId: 23,
          layout: Layout.WIKIDOT,
          bypassFilter: true
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageEdit(
        {
          ...baseInput,
          pageId: 23,
          layout: null,
          bypassFilter: false
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageEdit(
        {
          ...baseInput,
          pageId: undefined,
          layout: "custom" as unknown as LayoutType,
          bypassFilter: false
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageEdit(
        {
          ...baseInput,
          pageId: 23,
          layout: Layout.WIKIJUMP,
          bypassFilter: true
        },
        context
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_create",
        params: {
          site_id: 17,
          slug: "sample",
          user_id: 7,
          ip_address: "192.0.2.7",
          revision_comments: "edit",
          wikitext: "content",
          title: "Title",
          alt_title: "Alt title",
          tags: ["tag"],
          layout: undefined,
          bypass_filter: false
        },
        context
      },
      {
        method: "page_edit",
        params: {
          site_id: 17,
          slug: "sample",
          page: 23,
          last_revision_id: 41,
          user_id: 7,
          ip_address: "192.0.2.7",
          revision_comments: "edit",
          wikitext: "content",
          title: "Title",
          alt_title: "Alt title",
          tags: ["tag"],
          layout: "wikidot",
          bypass_filter: true
        },
        context
      },
      {
        method: "page_edit",
        params: {
          site_id: 17,
          slug: "sample",
          page: 23,
          last_revision_id: 41,
          user_id: 7,
          ip_address: "192.0.2.7",
          revision_comments: "edit",
          wikitext: "content",
          title: "Title",
          alt_title: "Alt title",
          tags: ["tag"],
          layout: null,
          bypass_filter: false
        },
        context
      },
      {
        method: "page_create",
        params: {
          site_id: 17,
          slug: "sample",
          user_id: 7,
          ip_address: "192.0.2.7",
          revision_comments: "edit",
          wikitext: "content",
          title: "Title",
          alt_title: "Alt title",
          tags: ["tag"],
          layout: null,
          bypass_filter: false
        },
        context
      },
      {
        method: "page_edit",
        params: {
          site_id: 17,
          slug: "sample",
          page: 23,
          last_revision_id: 41,
          user_id: 7,
          ip_address: "192.0.2.7",
          revision_comments: "edit",
          wikitext: "content",
          title: "Title",
          alt_title: "Alt title",
          tags: ["tag"],
          layout: "wikijump",
          bypass_filter: true
        },
        context
      }
    ])
  })

  test("wikidotSiteChangesModule includes optional identifiers only when defined", async () => {
    const calls: RecordedCall[] = []
    const response = { status: "ok", body: "html" }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(
      await page.wikidotSiteChangesModule(17, {
        page: "site-changes",
        perpage: "20",
        options: "options"
      }),
      response
    )
    assert.strictEqual(
      await page.wikidotSiteChangesModule(
        17,
        {
          page: "site-changes",
          pageId: "23",
          perpage: "50",
          categoryId: "7",
          options: "other"
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.wikidotSiteChangesModule(
        17,
        {
          page: "site-changes",
          pageId: "24",
          perpage: "10",
          options: "partial"
        },
        context
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "wikidot_site_changes_module",
        params: {
          site_id: 17,
          page: "site-changes",
          perpage: "20",
          options: "options"
        },
        context: {}
      },
      {
        method: "wikidot_site_changes_module",
        params: {
          site_id: 17,
          page: "site-changes",
          perpage: "50",
          options: "other",
          page_id: "23",
          category_id: "7"
        },
        context
      },
      {
        method: "wikidot_site_changes_module",
        params: {
          site_id: 17,
          page: "site-changes",
          perpage: "10",
          options: "partial",
          page_id: "24"
        },
        context
      }
    ])
    assert.equal("page_id" in (calls[0]!.params as object), false)
    assert.equal("category_id" in (calls[0]!.params as object), false)
    assert.equal("category_id" in (calls[2]!.params as object), false)
  })

  test("pageCreatePermission overrides only the page field in the request context", async () => {
    const calls: RecordedCall[] = []
    const response = { can_create: true }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }
    const input = { page: "new-page" }
    const explicitContext = {
      sessionToken: "create-session",
      siteId: 17,
      page: "old-page"
    }

    assert.strictEqual(await page.pageCreatePermission(input), response)
    assert.strictEqual(await page.pageCreatePermission(input, explicitContext), response)

    assert.deepEqual(calls, [
      {
        method: "page_create_permission",
        params: {},
        context: { page: "new-page" }
      },
      {
        method: "page_create_permission",
        params: {},
        context: { ...explicitContext, page: "new-page" }
      }
    ])
    assert.equal(explicitContext.page, "old-page")
  })

  test("pageHistory maps page revisions and clamps limits with defaults", async () => {
    const calls: RecordedCall[] = []
    const revisions = [
      pageRevisionFixture(101, 1, iso(1)),
      pageRevisionFixture(102, 2, iso(3))
    ]
    const response = revisions
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    const defaultResult = await page.pageHistory(17, 23, undefined, undefined)
    assert.deepEqual(defaultResult, [
      {
        ...revisions[0],
        history_kind: "page",
        history_row_id: "101",
        timeline_number: 1,
        page_revision_number: 1
      },
      {
        ...revisions[1],
        history_kind: "page",
        history_row_id: "102",
        timeline_number: 2,
        page_revision_number: 2
      }
    ])
    const explicitResult = await page.pageHistory(17, 23, 5, 1500, context)
    assert.deepEqual(explicitResult, defaultResult)
    const lowLimitResult = await page.pageHistory(17, 23, 5, -3, context)
    assert.deepEqual(lowLimitResult, defaultResult)

    assert.deepEqual(calls, [
      {
        method: "page_revision_range",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: -1,
          revision_direction: "before",
          limit: 20
        },
        context: {}
      },
      {
        method: "page_revision_range",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: 5,
          revision_direction: "before",
          limit: 1000
        },
        context
      },
      {
        method: "page_revision_range",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: 5,
          revision_direction: "before",
          limit: 1
        },
        context
      }
    ])
  })

  test("pageHistory returns an empty list without a page id", async () => {
    rpcClient.request = async () => {
      throw new Error("RPC should not be called without a page id")
    }
    assert.deepEqual(await page.pageHistory(17, undefined, 2, 5, context), [])
  })

  test("pageHistory merges file revisions, filters timeline numbers, and clamps limits", async () => {
    const calls: RecordedCall[] = []
    const pageRevisions = [
      pageRevisionFixture(101, 1, iso(1)),
      pageRevisionFixture(102, 2, iso(3))
    ]
    const fileRevisions = [fileRevisionFixture(201, 1, iso(2))]
    const pageCount = { revision_count: 2, first_revision: 1, last_revision: 2 }
    const fileHistory = { revision_count: 1, revisions: fileRevisions }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      if (method === "page_revision_range") return pageRevisions
      if (method === "page_revision_count") return pageCount
      if (method === "file_revision_page_history") return fileHistory
      throw new Error(`Unexpected method ${method}`)
    }

    const unlimited = await page.pageHistory(17, 23, undefined, 2, context, true)
    assert.deepEqual(
      unlimited.map((entry) => ({
        kind: entry.history_kind,
        row: entry.history_row_id,
        timeline: entry.timeline_number,
        revision: entry.page_revision_number
      })),
      [
        { kind: "page", row: "102", timeline: 2, revision: 2 },
        { kind: "file", row: "201", timeline: 1, revision: 1 }
      ]
    )
    assert.deepEqual(calls.slice(0, 3), [
      {
        method: "page_revision_range",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: -1,
          revision_direction: "before",
          limit: 2
        },
        context
      },
      {
        method: "page_revision_count",
        params: { site_id: 17, page: 23 },
        context
      },
      {
        method: "file_revision_page_history",
        params: { site_id: 17, page_id: 23, limit: 2 },
        context
      }
    ])

    calls.length = 0
    const negativeRevision = await page.pageHistory(17, 23, -1, 0, context, true)
    assert.deepEqual(
      negativeRevision.map((entry) => ({
        kind: entry.history_kind,
        row: entry.history_row_id,
        timeline: entry.timeline_number
      })),
      [{ kind: "page", row: "102", timeline: 2 }]
    )
    assert.equal(
      (calls[0]!.params as { limit: number }).limit,
      1,
      "negative revision selection clamps the requested limit"
    )

    calls.length = 0
    const boundedRevision = await page.pageHistory(17, 23, 1, 50, context, true)
    assert.deepEqual(
      boundedRevision.map((entry) => ({
        kind: entry.history_kind,
        row: entry.history_row_id,
        timeline: entry.timeline_number
      })),
      [
        { kind: "file", row: "201", timeline: 1 },
        { kind: "page", row: "101", timeline: 0 }
      ]
    )
    assert.deepEqual(calls, [
      {
        method: "page_revision_range",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: -1,
          revision_direction: "before",
          limit: 1000
        },
        context
      },
      {
        method: "page_revision_count",
        params: { site_id: 17, page: 23 },
        context
      },
      {
        method: "file_revision_page_history",
        params: { site_id: 17, page_id: 23, limit: 1000 },
        context
      }
    ])
  })

  test("pageMove forwards numeric and slug page references", async () => {
    const calls: RecordedCall[] = []
    const response = {
      old_slug: "sample",
      new_slug: "renamed",
      revision_id: 41,
      revision_number: 3,
      parser_errors: null
    }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(
      await page.pageMove(
        {
          siteId: 17,
          pageId: 23,
          userId: 7,
          userIpAddr: "192.0.2.7",
          slug: "sample",
          lastRevisionId: 41,
          newSlug: "renamed",
          revisionComments: "move reason"
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageMove(
        {
          siteId: 17,
          pageId: undefined,
          userId: 8,
          userIpAddr: "192.0.2.8",
          slug: "sample",
          lastRevisionId: 42,
          newSlug: "renamed",
          revisionComments: undefined
        },
        context
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_move",
        params: {
          site_id: 17,
          page: 23,
          new_slug: "renamed",
          user_id: 7,
          ip_address: "192.0.2.7",
          last_revision_id: 41,
          revision_comments: "move reason"
        },
        context
      },
      {
        method: "page_move",
        params: {
          site_id: 17,
          page: "sample",
          new_slug: "renamed",
          user_id: 8,
          ip_address: "192.0.2.8",
          last_revision_id: 42,
          revision_comments: undefined
        },
        context
      }
    ])
  })

  test("pageRevision applies defaults for revision number and detail flags", async () => {
    const calls: RecordedCall[] = []
    const response = { revision_id: 41 }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(
      await page.pageRevision(17, 23, undefined, undefined, undefined),
      response
    )
    assert.strictEqual(await page.pageRevision(17, 23, 4, true, true, context), response)
    assert.strictEqual(
      await page.pageRevision(17, 23, 0, false, false, context),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_revision_get",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: -1,
          details: { compiled_html: false, wikitext: false }
        },
        context: {}
      },
      {
        method: "page_revision_get",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: 4,
          details: { compiled_html: true, wikitext: true }
        },
        context
      },
      {
        method: "page_revision_get",
        params: {
          site_id: 17,
          page_id: 23,
          revision_number: 0,
          details: { compiled_html: false, wikitext: false }
        },
        context
      }
    ])
  })

  test("pageRevisionEdit forwards optional comments and detail defaults", async () => {
    const calls: RecordedCall[] = []
    const response = { revision_id: 41 }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(
      await page.pageRevisionEdit(
        {
          siteId: 17,
          pageId: 23,
          revisionId: 41,
          userId: 7,
          userIpAddr: "192.0.2.7",
          hidden: ["content"],
          comments: "edit reason"
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageRevisionEdit(
        {
          siteId: 17,
          pageId: 23,
          revisionId: 41,
          userId: 7,
          userIpAddr: "192.0.2.7",
          hidden: [],
          compiledHtml: true,
          wikitext: true
        },
        context
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_revision_edit",
        params: {
          site_id: 17,
          page_id: 23,
          revision_id: 41,
          user_id: 7,
          ip_address: "192.0.2.7",
          hidden: ["content"],
          comments: "edit reason",
          details: { compiled_html: false, wikitext: false }
        },
        context
      },
      {
        method: "page_revision_edit",
        params: {
          site_id: 17,
          page_id: 23,
          revision_id: 41,
          user_id: 7,
          ip_address: "192.0.2.7",
          hidden: [],
          comments: undefined,
          details: { compiled_html: true, wikitext: true }
        },
        context
      }
    ])
  })

  test("pageRollback forwards page references and default revision number", async () => {
    const calls: RecordedCall[] = []
    const response = { revision_id: 41, revision_number: 4 }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(
      await page.pageRollback(
        {
          siteId: 17,
          pageId: 23,
          userId: 7,
          userIpAddr: "192.0.2.7",
          slug: "sample",
          lastRevisionId: 41,
          revisionNumber: 4,
          revisionComments: "rollback reason"
        },
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageRollback(
        {
          siteId: 17,
          pageId: undefined,
          userId: 8,
          userIpAddr: "192.0.2.8",
          slug: "sample",
          lastRevisionId: 42,
          revisionNumber: undefined,
          revisionComments: undefined
        },
        context
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_rollback",
        params: {
          site_id: 17,
          page: 23,
          user_id: 7,
          ip_address: "192.0.2.7",
          last_revision_id: 41,
          revision_number: 4,
          revision_comments: "rollback reason"
        },
        context
      },
      {
        method: "page_rollback",
        params: {
          site_id: 17,
          page: "sample",
          user_id: 8,
          ip_address: "192.0.2.8",
          last_revision_id: 42,
          revision_number: -1,
          revision_comments: undefined
        },
        context
      }
    ])
  })

  test("pageLayout normalizes layout enum values and invalid values", async () => {
    const calls: RecordedCall[] = []
    const response = undefined
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }
    const layouts = [
      { input: undefined, expected: null },
      { input: null, expected: null },
      { input: Layout.WIKIDOT, expected: "wikidot" },
      { input: Layout.WIKIJUMP, expected: "wikijump" },
      { input: "custom" as unknown as LayoutType, expected: null }
    ]

    for (const entry of layouts) {
      assert.strictEqual(
        await page.pageLayout(17, 23, 7, "192.0.2.7", entry.input, context),
        response
      )
    }

    assert.deepEqual(
      calls,
      layouts.map((entry) => ({
        method: "page_set_layout",
        params: {
          site_id: 17,
          page_id: 23,
          user_id: 7,
          ip_address: "192.0.2.7",
          layout: entry.expected
        },
        context
      }))
    )
  })

  test("pageParentGet, pageParentTrace, and pageChildrenGet prefer numeric pages", async () => {
    const cases = [
      { fn: page.pageParentGet, method: "parent_get_all" },
      { fn: page.pageParentTrace, method: "parent_trace" },
      { fn: page.pageChildrenGet, method: "child_get_all" }
    ] as const

    for (const entry of cases) {
      const calls: RecordedCall[] = []
      const response = { method: entry.method }
      rpcClient.request = async (method, params, recordedContext) => {
        calls.push({ method, params, context: recordedContext })
        return response
      }
      assert.strictEqual(await entry.fn(17, 23, "sample", context), response)
      assert.strictEqual(await entry.fn(17, undefined, "sample", context), response)
      assert.deepEqual(calls, [
        { method: entry.method, params: { site_id: 17, page: 23 }, context },
        { method: entry.method, params: { site_id: 17, page: "sample" }, context }
      ])
    }
  })

  test("pageDeletedGet validates trusted site and page context", async () => {
    rpcClient.request = async () => {
      throw new Error("RPC should not be called with invalid deleted-page context")
    }
    const invalidContexts = [
      undefined,
      {},
      { siteId: 17 },
      { siteId: 17, page: 23 },
      { page: "deleted" }
    ] as RequestContext[]
    for (const invalid of invalidContexts) {
      await assert.rejects(
        page.pageDeletedGet(invalid),
        /Deleted page lookup requires trusted site and page context/u
      )
    }

    const calls: RecordedCall[] = []
    const response = [{ page_id: 23, slug: "deleted" }]
    const validContext = {
      sessionToken: "deleted-session",
      siteId: 17,
      page: "deleted"
    }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }
    assert.strictEqual(await page.pageDeletedGet(validContext), response)
    assert.deepEqual(calls, [
      {
        method: "page_get_deleted",
        params: { site_id: 17, slug: "deleted" },
        context: validContext
      }
    ])
  })

  test("pageScore validates trusted site and page context", async () => {
    rpcClient.request = async () => {
      throw new Error("RPC should not be called with invalid page-score context")
    }
    const invalidContexts = [
      undefined,
      {},
      { siteId: 17 },
      { page: "sample" }
    ] as RequestContext[]
    for (const invalid of invalidContexts) {
      await assert.rejects(
        page.pageScore(invalid),
        /Page score lookup requires trusted site and page context/u
      )
    }

    const calls: RecordedCall[] = []
    const response = { page_id: 23, score: 5, score_hidden: false }
    const validContext = { sessionToken: "score-session", siteId: 17, page: "sample" }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }
    assert.strictEqual(await page.pageScore(validContext), response)
    assert.deepEqual(calls, [
      {
        method: "page_get_score",
        params: { site_id: 17, page: "sample" },
        context: validContext
      }
    ])
  })

  test("pageLockCreate normalizes optional expiry and override flag", async () => {
    const calls: RecordedCall[] = []
    const response = undefined
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(
      await page.pageLockCreate(
        23,
        PageLockType.Wikidot,
        "protect",
        undefined,
        false,
        "192.0.2.7",
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageLockCreate(
        23,
        PageLockType.PermissionOnly,
        "override",
        "2025-03-01T00:00:00.000Z",
        true,
        "192.0.2.8",
        context
      ),
      response
    )
    assert.strictEqual(
      await page.pageLockCreate(
        23,
        PageLockType.AuthorOrPermissionOnly,
        "default override",
        undefined,
        undefined as unknown as boolean,
        "192.0.2.9",
        context
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_lock_create",
        params: {
          page: 23,
          lock_type: "wikidot",
          reason: "protect",
          expires_at: null,
          from_wikidot: false,
          override_existing: false,
          ip_address: "192.0.2.7"
        },
        context
      },
      {
        method: "page_lock_create",
        params: {
          page: 23,
          lock_type: "permission-only",
          reason: "override",
          expires_at: "2025-03-01T00:00:00.000Z",
          from_wikidot: false,
          override_existing: true,
          ip_address: "192.0.2.8"
        },
        context
      },
      {
        method: "page_lock_create",
        params: {
          page: 23,
          lock_type: "author-or-permission-only",
          reason: "default override",
          expires_at: null,
          from_wikidot: false,
          override_existing: false,
          ip_address: "192.0.2.9"
        },
        context
      }
    ])
  })

  test("pagePreviewHtmlView forwards optional request context", async () => {
    const calls: RecordedCall[] = []
    const response = {
      slug: "sample",
      title: "Title",
      preview_html: "<p>Preview</p>",
      has_explicit_preview: true
    }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(await page.pagePreviewHtmlView(17, "sample"), response)
    assert.strictEqual(await page.pagePreviewHtmlView(17, "sample", context), response)
    assert.deepEqual(calls, [
      {
        method: "page_preview_view",
        params: { site_id: 17, page: { slug: "sample" } },
        context: undefined
      },
      {
        method: "page_preview_view",
        params: { site_id: 17, page: { slug: "sample" } },
        context
      }
    ])
  })

  test("pageUndo forwards its input payload and context", async () => {
    const calls: RecordedCall[] = []
    const response = { page_id: 23, revision_id: 42, revision_number: 6 }
    const input = {
      site_id: 17,
      page: 23,
      revision_number: 5,
      revision_comments: "undo reason",
      user_id: 7,
      ip_address: "192.0.2.7"
    }
    rpcClient.request = async (method, params, recordedContext) => {
      calls.push({ method, params, context: recordedContext })
      return response
    }

    assert.strictEqual(await page.pageUndo(input, context), response)
    assert.deepEqual(calls, [{ method: "page_undo", params: input, context }])
    assert.strictEqual(calls[0]!.params, input)
  })
})
