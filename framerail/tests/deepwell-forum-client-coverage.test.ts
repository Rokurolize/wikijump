import assert from "node:assert/strict"
import { after, afterEach, describe, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type RequestCall = (method: string, params: unknown, context: unknown) => Promise<unknown>

interface RecordedCall {
  method: string
  params: unknown
  context: unknown
}

const hooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const forum = await import("../src/lib/server/deepwell/forum.ts")

const rpcClient = client as unknown as { request: RequestCall }
const originalClientRequest = rpcClient.request
const requestContext = {
  sessionToken: "test-session-token",
  siteId: 17,
  page: "forum"
}

describe("Deepwell forum client adapters", () => {
  afterEach(() => {
    rpcClient.request = originalClientRequest
  })

  after(() => {
    hooks.deregister()
  })

  const assertRequest = async <T>(
    invoke: () => Promise<T>,
    method: string,
    params: unknown,
    context: unknown,
    response: T
  ) => {
    const calls: RecordedCall[] = []
    rpcClient.request = async (calledMethod, calledParams, calledContext) => {
      calls.push({ method: calledMethod, params: calledParams, context: calledContext })
      return response
    }

    assert.strictEqual(await invoke(), response)
    assert.deepEqual(calls, [{ method, params, context }])
  }

  test("thread, post source, module, and structure adapters forward defaults and explicit context", async () => {
    const backlinks = { forum_thread_id: 31, pages: [] }
    await assertRequest(
      () => forum.forumThreadBacklinks(17, 31),
      "forum_thread_backlinks",
      { site_id: 17, forum_thread_id: 31 },
      {},
      backlinks
    )
    await assertRequest(
      () => forum.forumThreadBacklinks(17, 31, requestContext),
      "forum_thread_backlinks",
      { site_id: 17, forum_thread_id: 31 },
      requestContext,
      backlinks
    )

    const source = {
      forum_post_id: 41,
      revision_id: 8,
      title: "Post",
      content: "wikitext"
    }
    await assertRequest(
      () => forum.forumPostSourceGet(17, 41),
      "forum_post_source_get",
      { site_id: 17, forum_post_id: 41 },
      {},
      source
    )
    await assertRequest(
      () => forum.forumPostSourceGet(17, 41, requestContext),
      "forum_post_source_get",
      { site_id: 17, forum_post_id: 41 },
      requestContext,
      source
    )
    const missingSource = null
    await assertRequest(
      () => forum.forumPostSourceGet(17, 999, requestContext),
      "forum_post_source_get",
      { site_id: 17, forum_post_id: 999 },
      requestContext,
      missingSource
    )

    const moduleOutput = {
      status: "ok",
      body: "<div>forum</div>",
      thread_id: 31,
      js_include: ["forum.js"]
    }
    await assertRequest(
      () => forum.wikidotForumModule(17, "forum/thread", { thread_id: "31" }),
      "wikidot_forum_module",
      {
        site_id: 17,
        module_name: "forum/thread",
        parameters: { thread_id: "31" }
      },
      {},
      moduleOutput
    )
    await assertRequest(
      () =>
        forum.wikidotForumModule(17, "forum/thread", { thread_id: "31" }, requestContext),
      "wikidot_forum_module",
      {
        site_id: 17,
        module_name: "forum/thread",
        parameters: { thread_id: "31" }
      },
      requestContext,
      moduleOutput
    )

    const structure = [
      {
        forum_group_id: 1,
        name: "General",
        description: "Discussion",
        sort_index: 0,
        visible: true,
        active_lock: null,
        categories: []
      }
    ]
    await assertRequest(
      () => forum.forumStructureGet(17),
      "forum_structure_get",
      { site_id: 17 },
      {},
      structure
    )
    await assertRequest(
      () => forum.forumStructureGet(17, requestContext),
      "forum_structure_get",
      { site_id: 17 },
      requestContext,
      structure
    )
  })

  test("forum post creation normalizes staff defaults and preserves optional fields", async () => {
    const response = {
      forum_post_id: 51,
      collapsible_recommendation: {
        word_count: 1200,
        word_limit: 1000,
        has_collapsible: true,
        recommend_collapsible: true
      }
    }

    await assertRequest(
      () =>
        forum.forumPostCreate({
          siteId: 17,
          threadId: 31,
          parentPostId: null,
          title: "Reply",
          source: "text"
        }),
      "forum_post_create",
      {
        site_id: 17,
        forum_thread_id: 31,
        parent_post_id: null,
        title: "Reply",
        wikitext: "text",
        guest_name: undefined,
        guest_email_md5: undefined,
        is_staff_post: false,
        staff_reply_status: "open"
      },
      {},
      response
    )

    await assertRequest(
      () =>
        forum.forumPostCreate(
          {
            siteId: 17,
            threadId: 31,
            parentPostId: 41,
            title: "Staff reply",
            source: "staff text",
            guestName: "Guest",
            guestEmailMd5: "0123456789abcdef0123456789abcdef",
            isStaffPost: true,
            staffReplyStatus: "protected"
          },
          requestContext
        ),
      "forum_post_create",
      {
        site_id: 17,
        forum_thread_id: 31,
        parent_post_id: 41,
        title: "Staff reply",
        wikitext: "staff text",
        guest_name: "Guest",
        guest_email_md5: "0123456789abcdef0123456789abcdef",
        is_staff_post: true,
        staff_reply_status: "protected"
      },
      requestContext,
      response
    )

    await assertRequest(
      () =>
        forum.forumPostCreate({
          siteId: 17,
          threadId: 31,
          parentPostId: null,
          title: "Closed staff reply",
          source: "closed text",
          isStaffPost: true,
          staffReplyStatus: "closed"
        }),
      "forum_post_create",
      {
        site_id: 17,
        forum_thread_id: 31,
        parent_post_id: null,
        title: "Closed staff reply",
        wikitext: "closed text",
        guest_name: undefined,
        guest_email_md5: undefined,
        is_staff_post: true,
        staff_reply_status: "closed"
      },
      {},
      response
    )
  })

  test("staff status update, feed, and necropost adapters cover defaults and explicit values", async () => {
    const staffStatus = {
      forum_post_id: 41,
      is_staff_post: true,
      staff_reply_status: "open"
    }
    await assertRequest(
      () =>
        forum.forumPostSetStaffStatus({
          siteId: 17,
          forumPostId: 41,
          isStaffPost: true
        }),
      "forum_post_set_staff_status",
      {
        site_id: 17,
        forum_post_id: 41,
        is_staff_post: true,
        staff_reply_status: "open"
      },
      {},
      staffStatus
    )
    await assertRequest(
      () =>
        forum.forumPostSetStaffStatus(
          {
            siteId: 17,
            forumPostId: 41,
            isStaffPost: false,
            staffReplyStatus: "closed"
          },
          requestContext
        ),
      "forum_post_set_staff_status",
      {
        site_id: 17,
        forum_post_id: 41,
        is_staff_post: false,
        staff_reply_status: "closed"
      },
      requestContext,
      { forum_post_id: 41, is_staff_post: false, staff_reply_status: "closed" }
    )

    const feedOutput = {
      scope: "site" as const,
      site_name: "Site",
      site_description: "Description",
      items: []
    }
    await assertRequest(
      () => forum.wikidotForumFeed(17, "threads"),
      "wikidot_forum_feed",
      {
        site_id: 17,
        kind: "threads",
        category_id: undefined,
        thread_id: undefined
      },
      {},
      feedOutput
    )
    await assertRequest(
      () => forum.wikidotForumFeed(17, "threads", requestContext),
      "wikidot_forum_feed",
      {
        site_id: 17,
        kind: "threads",
        category_id: undefined,
        thread_id: undefined
      },
      requestContext,
      feedOutput
    )
    await assertRequest(
      () => forum.wikidotForumFeed(17, "posts", requestContext, { categoryId: 5 }),
      "wikidot_forum_feed",
      {
        site_id: 17,
        kind: "posts",
        category_id: 5,
        thread_id: undefined
      },
      requestContext,
      feedOutput
    )
    await assertRequest(
      () =>
        forum.wikidotForumFeed(17, "posts", requestContext, {
          categoryId: 5,
          threadId: 31
        }),
      "wikidot_forum_feed",
      {
        site_id: 17,
        kind: "posts",
        category_id: 5,
        thread_id: 31
      },
      requestContext,
      feedOutput
    )
    await assertRequest(
      () => forum.wikidotForumFeed(17, "threads", undefined, { threadId: 31 }),
      "wikidot_forum_feed",
      {
        site_id: 17,
        kind: "threads",
        category_id: undefined,
        thread_id: 31
      },
      {},
      feedOutput
    )

    const necropost = {
      status: "warn" as const,
      threshold_days: 30,
      days_since_last_post: 45,
      last_post_at: "2026-01-01T00:00:00Z"
    }
    await assertRequest(
      () => forum.forumThreadNecropostCheck(17, 31),
      "forum_thread_necropost_check",
      { site_id: 17, forum_thread_id: 31 },
      {},
      necropost
    )
    await assertRequest(
      () => forum.forumThreadNecropostCheck(17, 31, requestContext),
      "forum_thread_necropost_check",
      { site_id: 17, forum_thread_id: 31 },
      requestContext,
      necropost
    )
    const noNecropost = {
      status: "none" as const,
      threshold_days: null,
      days_since_last_post: null,
      last_post_at: null
    }
    await assertRequest(
      () => forum.forumThreadNecropostCheck(17, 32, requestContext),
      "forum_thread_necropost_check",
      { site_id: 17, forum_thread_id: 32 },
      requestContext,
      noNecropost
    )
  })

  test("forum lock adapters forward create and remove payloads with explicit and default context", async () => {
    const lock = {
      forum_category_lock_id: 61,
      reason: "Contest",
      lock_type: "category",
      expires_at: null
    }
    await assertRequest(
      () =>
        forum.forumCategoryLockCreate({
          siteId: 17,
          forumCategoryId: 7,
          reason: "Contest",
          lockType: "category",
          ipAddress: "192.0.2.17"
        }),
      "forum_category_lock_create",
      {
        forum_category_id: 7,
        reason: "Contest",
        lock_type: "category",
        from_wikidot: false,
        ip_address: "192.0.2.17"
      },
      {},
      lock
    )
    await assertRequest(
      () =>
        forum.forumCategoryLockCreate(
          {
            siteId: 17,
            forumCategoryId: 7,
            reason: "Contest",
            lockType: "category",
            ipAddress: "192.0.2.17"
          },
          requestContext
        ),
      "forum_category_lock_create",
      {
        forum_category_id: 7,
        reason: "Contest",
        lock_type: "category",
        from_wikidot: false,
        ip_address: "192.0.2.17"
      },
      requestContext,
      lock
    )

    const removedCategoryLock = null
    await assertRequest(
      () =>
        forum.forumCategoryLockRemove({
          siteId: 17,
          forumCategoryId: 7,
          ipAddress: "192.0.2.17"
        }),
      "forum_category_lock_remove",
      { forum_category_id: 7, ip_address: "192.0.2.17" },
      {},
      removedCategoryLock
    )
    await assertRequest(
      () =>
        forum.forumCategoryLockRemove(
          { siteId: 17, forumCategoryId: 7, ipAddress: "192.0.2.17" },
          requestContext
        ),
      "forum_category_lock_remove",
      { forum_category_id: 7, ip_address: "192.0.2.17" },
      requestContext,
      removedCategoryLock
    )

    const groupLock = {
      forum_group_lock_id: 71,
      reason: "Maintenance",
      lock_type: "group",
      expires_at: "2027-01-01T00:00:00Z"
    }
    await assertRequest(
      () =>
        forum.forumGroupLockCreate({
          siteId: 17,
          forumGroupId: 3,
          reason: "Maintenance",
          lockType: "group",
          ipAddress: "192.0.2.17"
        }),
      "forum_group_lock_create",
      {
        forum_group_id: 3,
        reason: "Maintenance",
        lock_type: "group",
        from_wikidot: false,
        ip_address: "192.0.2.17"
      },
      {},
      groupLock
    )
    await assertRequest(
      () =>
        forum.forumGroupLockCreate(
          {
            siteId: 17,
            forumGroupId: 3,
            reason: "Maintenance",
            lockType: "group",
            ipAddress: "192.0.2.17"
          },
          requestContext
        ),
      "forum_group_lock_create",
      {
        forum_group_id: 3,
        reason: "Maintenance",
        lock_type: "group",
        from_wikidot: false,
        ip_address: "192.0.2.17"
      },
      requestContext,
      groupLock
    )

    await assertRequest(
      () =>
        forum.forumGroupLockRemove({
          siteId: 17,
          forumGroupId: 3,
          ipAddress: "192.0.2.17"
        }),
      "forum_group_lock_remove",
      { forum_group_id: 3, ip_address: "192.0.2.17" },
      {},
      groupLock
    )
    await assertRequest(
      () =>
        forum.forumGroupLockRemove(
          { siteId: 17, forumGroupId: 3, ipAddress: "192.0.2.17" },
          requestContext
        ),
      "forum_group_lock_remove",
      { forum_group_id: 3, ip_address: "192.0.2.17" },
      requestContext,
      groupLock
    )
  })

  test("post deletion, pinned author, collapsible, and thread list adapters cover optionals", async () => {
    const deletion = { forum_post_id: 41, deleted_at: "2027-01-01T00:00:00Z" }
    await assertRequest(
      () => forum.forumPostDelete(17, 41),
      "forum_post_delete",
      { site_id: 17, forum_post_id: 41 },
      {},
      deletion
    )
    await assertRequest(
      () => forum.forumPostDelete(17, 41, requestContext),
      "forum_post_delete",
      { site_id: 17, forum_post_id: 41 },
      requestContext,
      deletion
    )
    const hardDeletion = { forum_post_id: 42, deleted_at: null }
    await assertRequest(
      () => forum.forumPostDelete(17, 42, requestContext),
      "forum_post_delete",
      { site_id: 17, forum_post_id: 42 },
      requestContext,
      hardDeletion
    )

    const pinned = { forum_thread_id: 31, pinned_author_post_id: 41 }
    await assertRequest(
      () =>
        forum.forumPostSetPinnedAuthor({
          siteId: 17,
          forumThreadId: 31,
          forumPostId: 41,
          ipAddress: "192.0.2.17"
        }),
      "forum_post_set_pinned_author",
      {
        site_id: 17,
        forum_thread_id: 31,
        forum_post_id: 41,
        ip_address: "192.0.2.17"
      },
      {},
      pinned
    )
    await assertRequest(
      () =>
        forum.forumPostSetPinnedAuthor(
          {
            siteId: 17,
            forumThreadId: 31,
            forumPostId: null,
            ipAddress: "192.0.2.17"
          },
          requestContext
        ),
      "forum_post_set_pinned_author",
      {
        site_id: 17,
        forum_thread_id: 31,
        forum_post_id: null,
        ip_address: "192.0.2.17"
      },
      requestContext,
      { forum_thread_id: 31, pinned_author_post_id: null }
    )

    const recommendation = {
      word_count: 1200,
      word_limit: 1000,
      has_collapsible: true,
      recommend_collapsible: true
    }
    await assertRequest(
      () => forum.forumPostCheckCollapsible(17, "long wikitext"),
      "forum_post_check_collapsible",
      { site_id: 17, wikitext: "long wikitext" },
      {},
      recommendation
    )
    await assertRequest(
      () => forum.forumPostCheckCollapsible(17, "long wikitext", requestContext),
      "forum_post_check_collapsible",
      { site_id: 17, wikitext: "long wikitext" },
      requestContext,
      recommendation
    )

    const threadList = { threads: [], total_count: 0 }
    await assertRequest(
      () => forum.forumThreadList({ siteId: 17 }),
      "forum_thread_list",
      {
        site_id: 17,
        category_ids: undefined,
        exclude_category_ids: undefined,
        created_by: undefined,
        sticky: undefined,
        has_page: undefined,
        order: undefined,
        limit: undefined,
        offset: undefined,
        include_hidden_groups: undefined
      },
      {},
      threadList
    )
    await assertRequest(
      () =>
        forum.forumThreadList(
          {
            siteId: 17,
            categoryIds: [5, 6],
            excludeCategoryIds: [9],
            createdBy: 7,
            sticky: true,
            hasPage: false,
            order: "sticky_updated_at_desc",
            limit: 25,
            offset: 50,
            includeHiddenGroups: true
          },
          requestContext
        ),
      "forum_thread_list",
      {
        site_id: 17,
        category_ids: [5, 6],
        exclude_category_ids: [9],
        created_by: 7,
        sticky: true,
        has_page: false,
        order: "sticky_updated_at_desc",
        limit: 25,
        offset: 50,
        include_hidden_groups: true
      },
      requestContext,
      threadList
    )
  })
})
