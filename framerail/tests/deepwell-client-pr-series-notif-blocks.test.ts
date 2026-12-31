import assert from "node:assert/strict"
import { after, afterEach, test } from "node:test"
import { registerHooks } from "node:module"

import type { JSONRPCParams } from "json-rpc-2.0"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type RequestFn = (
  method: string,
  params: JSONRPCParams | undefined,
  context: unknown
) => Promise<unknown>

const hooks = registerNodeTestModuleHooks()
const deepwellStubUrl = `data:text/javascript,${encodeURIComponent(
  "export const client = { request: async () => { throw new Error('unconfigured test RPC') } }"
)}`
const deepwellHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$lib/server/deepwell") {
      return { url: deepwellStubUrl, shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})
const { client } = (await import(deepwellStubUrl)) as unknown as {
  client: { request: RequestFn }
}
const pagePullRequest = await import("../src/lib/server/deepwell/page-pull-request.ts")
const pageSeries = await import("../src/lib/server/deepwell/page-series.ts")
const notification = await import("../src/lib/server/deepwell/notification.ts")
const blocks = await import("../src/lib/server/deepwell/blocks.ts")

const originalClientRequest = client.request
const requestContext = {
  sessionToken: "test-session-token",
  siteId: 17,
  page: "example"
}
const result = { accepted: true }

afterEach(() => {
  client.request = originalClientRequest
})

after(() => {
  deepwellHooks.deregister()
  hooks.deregister()
})

async function assertRequest<T>(
  invoke: () => Promise<T>,
  method: string,
  params: JSONRPCParams | undefined,
  context = requestContext,
  response: T = result as T
) {
  const calls: { method: string; params: JSONRPCParams | undefined; context: unknown }[] =
    []
  client.request = async (calledMethod, calledParams, calledContext) => {
    calls.push({ method: calledMethod, params: calledParams, context: calledContext })
    return response as unknown
  }

  assert.strictEqual(await invoke(), response)
  assert.deepEqual(calls, [{ method, params, context }])
}

test("page pull request adapters normalize optional fields and forward every operation", async () => {
  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestCreate(
        {
          siteId: 17,
          pageId: 23,
          authorUserId: 41,
          title: "Proposal",
          proposedTitle: "Updated proposal",
          proposedWikitext: "Updated text"
        },
        requestContext
      ),
    "page_pull_request_create",
    {
      site_id: 17,
      page_id: 23,
      author_user_id: 41,
      title: "Proposal",
      description: "",
      proposed_title: "Updated proposal",
      proposed_wikitext: "Updated text",
      proposed_comments: "",
      discussion_thread_id: null
    }
  )

  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestCreate(
        {
          siteId: 17,
          pageId: 23,
          authorUserId: 41,
          title: "Proposal",
          description: "Reason",
          proposedTitle: "Updated proposal",
          proposedWikitext: "Updated text",
          proposedComments: "Please review",
          discussionThreadId: 99
        },
        requestContext
      ),
    "page_pull_request_create",
    {
      site_id: 17,
      page_id: 23,
      author_user_id: 41,
      title: "Proposal",
      description: "Reason",
      proposed_title: "Updated proposal",
      proposed_wikitext: "Updated text",
      proposed_comments: "Please review",
      discussion_thread_id: 99
    }
  )

  await assertRequest(
    () => pagePullRequest.pagePullRequestGet(17, 1001, requestContext),
    "page_pull_request_get",
    { site_id: 17, page_pull_request_id: 1001 }
  )

  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestList(
        {
          siteId: 17,
          pageId: 23,
          authorUserId: 41,
          status: "open",
          limit: 20,
          offset: 40
        },
        requestContext
      ),
    "page_pull_request_list",
    {
      site_id: 17,
      page_id: 23,
      author_user_id: 41,
      status: "open",
      limit: 20,
      offset: 40
    }
  )

  await assertRequest(
    () => pagePullRequest.pagePullRequestList({ siteId: 17 }, requestContext),
    "page_pull_request_list",
    {
      site_id: 17,
      page_id: undefined,
      author_user_id: undefined,
      status: undefined,
      limit: undefined,
      offset: undefined
    }
  )

  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestMerge(
        {
          siteId: 17,
          pagePullRequestId: 1001,
          reviewerUserId: 55,
          ipAddress: "192.0.2.10"
        },
        requestContext
      ),
    "page_pull_request_merge",
    {
      site_id: 17,
      page_pull_request_id: 1001,
      reviewer_user_id: 55,
      review_note: null,
      ip_address: "192.0.2.10"
    }
  )

  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestMerge(
        {
          siteId: 17,
          pagePullRequestId: 1001,
          reviewerUserId: 55,
          reviewNote: "Merged after review",
          ipAddress: "192.0.2.10"
        },
        requestContext
      ),
    "page_pull_request_merge",
    {
      site_id: 17,
      page_pull_request_id: 1001,
      reviewer_user_id: 55,
      review_note: "Merged after review",
      ip_address: "192.0.2.10"
    }
  )

  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestReject(
        {
          siteId: 17,
          pagePullRequestId: 1001,
          reviewerUserId: 55
        },
        requestContext
      ),
    "page_pull_request_reject",
    {
      site_id: 17,
      page_pull_request_id: 1001,
      reviewer_user_id: 55,
      review_note: null
    }
  )

  await assertRequest(
    () =>
      pagePullRequest.pagePullRequestReject(
        {
          siteId: 17,
          pagePullRequestId: 1001,
          reviewerUserId: 55,
          reviewNote: null
        },
        requestContext
      ),
    "page_pull_request_reject",
    {
      site_id: 17,
      page_pull_request_id: 1001,
      reviewer_user_id: 55,
      review_note: null
    }
  )

  await assertRequest(
    () => pagePullRequest.pagePullRequestClose(17, 1001, 55, requestContext),
    "page_pull_request_close",
    { site_id: 17, page_pull_request_id: 1001, actor_user_id: 55 }
  )
})

test("page series adapters map create, membership, navigation, and deletion calls", async () => {
  await assertRequest(
    () =>
      pageSeries.pageSeriesCreate(
        { siteId: 17, slug: "guide", title: "Guide", createdByUserId: 41 },
        requestContext
      ),
    "page_series_create",
    {
      site_id: 17,
      slug: "guide",
      title: "Guide",
      description: "",
      created_by_user_id: 41
    }
  )

  await assertRequest(
    () =>
      pageSeries.pageSeriesCreate(
        {
          siteId: 17,
          slug: "guide",
          title: "Guide",
          description: "A sequence of pages",
          createdByUserId: 41
        },
        requestContext
      ),
    "page_series_create",
    {
      site_id: 17,
      slug: "guide",
      title: "Guide",
      description: "A sequence of pages",
      created_by_user_id: 41
    }
  )

  await assertRequest(
    () => pageSeries.pageSeriesGet(17, "guide", requestContext),
    "page_series_get",
    { site_id: 17, slug: "guide" }
  )
  await assertRequest(
    () => pageSeries.pageSeriesList(17, requestContext),
    "page_series_list",
    { site_id: 17 }
  )
  await assertRequest(
    () =>
      pageSeries.pageSeriesAppendPage(
        { siteId: 17, pageSeriesId: 7, pageId: 23, userId: 41 },
        requestContext
      ),
    "page_series_append_page",
    {
      site_id: 17,
      page_series_id: 7,
      page_id: 23,
      label: null,
      user_id: 41
    }
  )
  await assertRequest(
    () =>
      pageSeries.pageSeriesAppendPage(
        { siteId: 17, pageSeriesId: 7, pageId: 23, label: "Introduction", userId: 41 },
        requestContext
      ),
    "page_series_append_page",
    {
      site_id: 17,
      page_series_id: 7,
      page_id: 23,
      label: "Introduction",
      user_id: 41
    }
  )
  await assertRequest(
    () => pageSeries.pageSeriesReorder(17, 7, [23, 24, 25], requestContext),
    "page_series_reorder",
    { site_id: 17, page_series_id: 7, ordered_page_ids: [23, 24, 25] }
  )
  await assertRequest(
    () => pageSeries.pageSeriesRemovePage(17, 7, 24, requestContext),
    "page_series_remove_page",
    { site_id: 17, page_series_id: 7, page_id: 24 }
  )
  await assertRequest(
    () => pageSeries.pageSeriesNavigation(17, 24, requestContext),
    "page_series_navigation",
    { site_id: 17, page_id: 24 }
  )
  await assertRequest(
    () => pageSeries.pageSeriesDelete(17, 7, requestContext),
    "page_series_delete",
    { site_id: 17, page_series_id: 7 }
  )
})

test("notification adapters preserve filters, identifiers, and empty RPC parameters", async () => {
  await assertRequest(
    () => notification.notificationList({}, requestContext),
    "notification_list",
    { unread_only: false, kind: undefined, limit: undefined, offset: undefined }
  )
  await assertRequest(
    () =>
      notification.notificationList(
        { unreadOnly: true, kind: "forum_mention", limit: 25, offset: 50 },
        requestContext
      ),
    "notification_list",
    { unread_only: true, kind: "forum_mention", limit: 25, offset: 50 }
  )
  await assertRequest(
    () => notification.notificationList(undefined, requestContext),
    "notification_list",
    { unread_only: false, kind: undefined, limit: undefined, offset: undefined }
  )
  await assertRequest(
    () => notification.notificationUnreadCount(requestContext),
    "notification_unread_count",
    undefined
  )
  await assertRequest(
    () => notification.notificationGet(901, requestContext),
    "notification_get",
    { notification_id: 901 }
  )
  await assertRequest(
    () => notification.notificationMarkRead(901, requestContext),
    "notification_mark_read",
    { notification_id: 901 }
  )
  await assertRequest(
    () => notification.notificationMarkUnread(901, requestContext),
    "notification_mark_unread",
    { notification_id: 901 }
  )
  await assertRequest(
    () => notification.notificationMarkAllRead(requestContext),
    "notification_mark_all_read",
    undefined
  )
  await assertRequest(
    () => notification.notificationDelete(901, requestContext),
    "notification_delete",
    { notification_id: 901 }
  )
  await assertRequest(
    () => notification.notificationPendingApplications(requestContext),
    "notification_pending_applications",
    undefined
  )
})

test("block adapters map lookup and single or batch ban mutations", async () => {
  await assertRequest(() => blocks.siteBanGet(17, 41, requestContext), "site_ban_get", {
    site_id: 17,
    user_id: 41
  })
  await assertRequest(() => blocks.userDisplayName(41, requestContext), "user_get", {
    user: 41
  })

  await assertRequest(
    () =>
      blocks.siteBanSet(
        {
          siteId: 17,
          userId: 41,
          publicReason: "spam",
          privateReason: "Repeated spam",
          bannedUntil: null,
          createdBy: 7,
          ipAddress: "192.0.2.20"
        },
        requestContext
      ),
    "site_ban_set",
    {
      site_id: 17,
      user_id: 41,
      metadata: {
        banned_until: null,
        public_reason: "spam",
        private_reason: "Repeated spam"
      },
      created_by: 7,
      ip_address: "192.0.2.20"
    }
  )

  await assertRequest(
    () =>
      blocks.siteBanSetBatch(
        {
          siteId: 17,
          userIds: [41, 42],
          publicReason: "abuse",
          privateReason: "Coordinated abuse",
          bannedUntil: "2030-01-01T00:00:00Z",
          createdBy: 7,
          ipAddress: "192.0.2.20"
        },
        requestContext
      ),
    "site_ban_set_batch",
    {
      site_id: 17,
      user_ids: [41, 42],
      metadata: {
        banned_until: "2030-01-01T00:00:00Z",
        public_reason: "abuse",
        private_reason: "Coordinated abuse"
      },
      created_by: 7,
      ip_address: "192.0.2.20"
    }
  )

  await assertRequest(
    () =>
      blocks.siteBanRemove(
        {
          siteId: 17,
          userId: 41,
          reason: "Appeal accepted",
          removedBy: 7,
          ipAddress: "192.0.2.20"
        },
        requestContext
      ),
    "site_ban_remove",
    {
      site_id: 17,
      user_id: 41,
      removed_by: 7,
      reason: "Appeal accepted",
      ip_address: "192.0.2.20"
    }
  )
})
