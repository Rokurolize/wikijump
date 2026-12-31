import assert from "node:assert/strict"
import { after, before, describe, test } from "node:test"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

type RpcCall = {
  method: string
  params: unknown
  context: unknown
}

type Action = (event: unknown) => Promise<unknown>

type Actions = {
  pageLockCreateAction: Action
  pageLockRemoveAction: Action
  pageLockHistoryAction: Action
  pageLockWhitelistGetAction: Action
  pageLockWhitelistSetAction: Action
  pageRatingDisabledSetAction: Action
  pageRestrictionsSetAction: Action
  pageLockReleaseGetAction: Action
  pageLockReleaseGrantAction: Action
  pageLockReleaseRevokeAction: Action
  pageHoldCreateAction: Action
  pageHoldLiftAction: Action
  pageHoldGetAction: Action
  pageHoldGetHistoryAction: Action
  pageLicenseSetAction: Action
}

describe("page lock actions", () => {
  let hooks: ReturnType<typeof registerPageActionModuleHooks>
  let actions: Actions
  let client: {
    request: (
      method: string,
      params: unknown,
      requestContext?: Record<string, unknown>
    ) => Promise<unknown>
  }

  before(async () => {
    const superformsStub = `data:text/javascript,${encodeURIComponent(`
      export const fail = (status, data) => ({ status, data })
      export const withFiles = (value) => value
      export const valibot = (schema) => schema
      export const superValidate = async (request) => {
        let body
        try {
          body = await request.clone().json()
        } catch {
          return { valid: false, data: {} }
        }
        if (body?.__invalid) return { valid: false, data: body }
        return {
          valid: true,
          data: {
            ...body,
            lockType: body.lockType ?? "permission-only",
            overrideExisting: body.overrideExisting ?? false
          }
        }
      }
    `)}`
    hooks = registerPageActionModuleHooks(superformsStub)
    ;({ client } = (await import("../src/lib/server/deepwell/index.ts")) as unknown as {
      client: typeof client
    })
    actions =
      (await import("../src/lib/server/load/page/page-lock-actions.ts")) as unknown as Actions
  })

  after(() => hooks.deregister())

  const eventFor = (body: unknown, sessionToken: string | null = "session-token") => ({
    request: new Request("https://wikijump.test/article?/action", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "X-Wikijump-Site-Id": "17",
        "X-Wikijump-Site-Slug": "test"
      },
      body: JSON.stringify(body)
    }),
    params: { slug: "article" },
    getClientAddress: () => "192.0.2.44",
    cookies: { get: () => sessionToken },
    locals: {
      requestContext: {
        siteId: 17,
        page: "article",
        ...(sessionToken === null ? {} : { sessionToken })
      }
    }
  })

  const withClientRequest = async (
    request: (
      method: string,
      params: unknown,
      requestContext?: Record<string, unknown>
    ) => Promise<unknown>,
    operation: () => Promise<unknown>
  ) => {
    const originalRequest = client.request
    client.request = request
    try {
      return await operation()
    } finally {
      client.request = originalRequest
    }
  }

  test("successful actions pass validated arguments and return their results", async () => {
    const calls: RpcCall[] = []
    const results: Record<string, unknown> = {
      page_lock_get_history: [{ page_lock_id: 1 }],
      page_lock_whitelist_get: [11, 12],
      page_lock_whitelist_set: [11, 12, 13],
      page_lock_release_get: [{ page_lock_release_id: 2 }],
      page_lock_release_grant: { page_lock_release_id: 3 },
      page_lock_release_revoke: { page_lock_release_id: 3, revoked_at: "now" },
      page_hold_create: { page_hold_id: 4 },
      page_hold_lift: { page_hold_id: 4, lifted_at: "now" },
      page_hold_get: { page_hold_id: 4 },
      page_hold_get_history: [{ page_hold_id: 4 }]
    }

    await withClientRequest(
      async (method, params, context) => {
        calls.push({ method, params, context })
        if (method === "session_get") return { user_id: 314 }
        return results[method]
      },
      async () => {
        const createBody = {
          siteId: 17,
          pageId: 42,
          lockType: "author-or-permission-only",
          reason: "maintenance",
          expiresAt: "2027-01-02T00:00:00Z",
          overrideExisting: true
        }
        const created = await actions.pageLockCreateAction(eventFor(createBody))
        assert.deepEqual(created, {
          form: { valid: true, data: createBody }
        })

        assert.deepEqual(
          await actions.pageLockRemoveAction(eventFor({ siteId: 17, pageId: 42 })),
          {}
        )
        assert.deepEqual(
          await actions.pageLockHistoryAction(eventFor({ siteId: 17, pageId: 42 })),
          { res: results.page_lock_get_history }
        )
        assert.deepEqual(
          await actions.pageLockWhitelistGetAction(eventFor({ siteId: 17, pageId: 42 })),
          { res: results.page_lock_whitelist_get }
        )
        assert.deepEqual(
          await actions.pageLockWhitelistSetAction(
            eventFor({ siteId: 17, pageId: 42, userIds: [11, 12] })
          ),
          { res: results.page_lock_whitelist_set }
        )
        assert.deepEqual(
          await actions.pageRatingDisabledSetAction(
            eventFor({ siteId: 17, pageId: 42, ratingDisabled: true })
          ),
          { ratingDisabled: true }
        )
        assert.deepEqual(
          await actions.pageRestrictionsSetAction(
            eventFor({
              siteId: 17,
              pageId: 42,
              sourceRestricted: true,
              historyRestricted: false
            })
          ),
          { sourceRestricted: true, historyRestricted: false }
        )
        assert.deepEqual(
          await actions.pageLockReleaseGetAction(eventFor({ siteId: 17, pageId: 42 })),
          { res: results.page_lock_release_get }
        )
        assert.deepEqual(
          await actions.pageLockReleaseGrantAction(
            eventFor({
              siteId: 17,
              pageId: 42,
              userId: 91,
              expiresAt: "2027-01-03T00:00:00Z",
              reason: "review"
            })
          ),
          { res: results.page_lock_release_grant }
        )
        assert.deepEqual(
          await actions.pageLockReleaseRevokeAction(
            eventFor({ siteId: 17, pageId: 42, releaseId: 3 })
          ),
          { res: results.page_lock_release_revoke }
        )
        assert.deepEqual(
          await actions.pageHoldCreateAction(
            eventFor({ siteId: 17, pageId: 42, reason: "investigation" })
          ),
          { res: results.page_hold_create }
        )
        assert.deepEqual(
          await actions.pageHoldLiftAction(eventFor({ siteId: 17, pageId: 42 })),
          { res: results.page_hold_lift }
        )
        assert.deepEqual(
          await actions.pageHoldGetAction(eventFor({ siteId: 17, pageId: 42 })),
          { res: results.page_hold_get }
        )
        assert.deepEqual(
          await actions.pageHoldGetHistoryAction(eventFor({ siteId: 17, pageId: 42 })),
          { res: results.page_hold_get_history }
        )
        assert.deepEqual(
          await actions.pageLicenseSetAction(
            eventFor({
              siteId: 17,
              pageId: 42,
              license: "CC BY-SA 3.0",
              licenseOther: null
            })
          ),
          { license: "CC BY-SA 3.0", licenseOther: null }
        )
      }
    )

    const context = { siteId: 17, page: "article", sessionToken: "session-token" }
    assert.deepEqual(calls, [
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_lock_create",
        params: {
          page: 42,
          lock_type: "author-or-permission-only",
          reason: "maintenance",
          expires_at: "2027-01-02T00:00:00Z",
          from_wikidot: false,
          override_existing: true,
          ip_address: "192.0.2.44"
        },
        context
      },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_lock_remove",
        params: { page: 42, ip_address: "192.0.2.44" },
        context
      },
      { method: "page_lock_get_history", params: { page: 42 }, context },
      { method: "page_lock_whitelist_get", params: { page: 42 }, context },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_lock_whitelist_set",
        params: { page: 42, user_ids: [11, 12], ip_address: "192.0.2.44" },
        context
      },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_set_rating_disabled",
        params: {
          site_id: 17,
          page_id: 42,
          user_id: 314,
          rating_disabled: true,
          ip_address: "192.0.2.44"
        },
        context
      },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_set_restrictions",
        params: {
          site_id: 17,
          page_id: 42,
          user_id: 314,
          source_restricted: true,
          history_restricted: false,
          ip_address: "192.0.2.44"
        },
        context
      },
      { method: "page_lock_release_get", params: { page: 42 }, context },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_lock_release_grant",
        params: {
          page: 42,
          user_id: 91,
          expires_at: "2027-01-03T00:00:00Z",
          reason: "review",
          ip_address: "192.0.2.44"
        },
        context
      },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_lock_release_revoke",
        params: { page: 42, release_id: 3, ip_address: "192.0.2.44" },
        context
      },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_hold_create",
        params: { page: 42, reason: "investigation", ip_address: "192.0.2.44" },
        context
      },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_hold_lift",
        params: { page: 42, ip_address: "192.0.2.44" },
        context
      },
      { method: "page_hold_get", params: { page: 42 }, context },
      { method: "page_hold_get_history", params: { page: 42 }, context },
      { method: "session_get", params: ["session-token"], context: undefined },
      {
        method: "page_set_license",
        params: {
          site_id: 17,
          page_id: 42,
          user_id: 314,
          license: "CC BY-SA 3.0",
          license_other: null,
          ip_address: "192.0.2.44"
        },
        context
      }
    ])
  })

  test("create validates malformed forms and applies schema defaults", async () => {
    const invalid = await actions.pageLockCreateAction(
      eventFor({ siteId: 17, pageId: 42, reason: "missing", __invalid: true })
    )
    assert.equal((invalid as { status: number }).status, 400)

    const calls: RpcCall[] = []
    await withClientRequest(
      async (method, params, context) => {
        calls.push({ method, params, context })
        if (method === "session_get") return { user_id: 314 }
        return undefined
      },
      async () => {
        const result = await actions.pageLockCreateAction(
          eventFor({ siteId: 17, pageId: 42, reason: "defaults" })
        )
        assert.deepEqual(result, {
          form: {
            valid: true,
            data: {
              siteId: 17,
              pageId: 42,
              reason: "defaults",
              lockType: "permission-only",
              overrideExisting: false
            }
          }
        })
      }
    )
    assert.deepEqual(calls[1], {
      method: "page_lock_create",
      params: {
        page: 42,
        lock_type: "permission-only",
        reason: "defaults",
        expires_at: null,
        from_wikidot: false,
        override_existing: false,
        ip_address: "192.0.2.44"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    })
  })

  test("all actions convert Deepwell failures into action failures", async () => {
    const actionBodies: [Action, unknown][] = [
      [
        actions.pageLockCreateAction,
        {
          siteId: 17,
          pageId: 42,
          reason: "failure",
          lockType: "permission-only"
        }
      ],
      [actions.pageLockRemoveAction, { siteId: 17, pageId: 42 }],
      [actions.pageLockHistoryAction, { siteId: 17, pageId: 42 }],
      [actions.pageLockWhitelistGetAction, { siteId: 17, pageId: 42 }],
      [actions.pageLockWhitelistSetAction, { siteId: 17, pageId: 42, userIds: [1] }],
      [
        actions.pageRatingDisabledSetAction,
        { siteId: 17, pageId: 42, ratingDisabled: false }
      ],
      [
        actions.pageRestrictionsSetAction,
        { siteId: 17, pageId: 42, sourceRestricted: false, historyRestricted: true }
      ],
      [actions.pageLockReleaseGetAction, { siteId: 17, pageId: 42 }],
      [
        actions.pageLockReleaseGrantAction,
        { siteId: 17, pageId: 42, userId: 91, expiresAt: "2027-01-03T00:00:00Z" }
      ],
      [actions.pageLockReleaseRevokeAction, { siteId: 17, pageId: 42, releaseId: 3 }],
      [actions.pageHoldCreateAction, { siteId: 17, pageId: 42, reason: "failure" }],
      [actions.pageHoldLiftAction, { siteId: 17, pageId: 42 }],
      [actions.pageHoldGetAction, { siteId: 17, pageId: 42 }],
      [actions.pageHoldGetHistoryAction, { siteId: 17, pageId: 42 }],
      [
        actions.pageLicenseSetAction,
        { siteId: 17, pageId: 42, license: null, licenseOther: "custom" }
      ]
    ]

    await withClientRequest(
      async (method) => {
        if (method === "session_get") return { user_id: 314 }
        throw new Error("deepwell unavailable")
      },
      async () => {
        for (const [action, body] of actionBodies) {
          const failure = await action(eventFor(body))
          assert.equal((failure as { status: number }).status, 500)
          const data = (failure as { data: unknown }).data as Record<string, unknown>
          assert.equal(data.message, "deepwell unavailable")
          if (action === actions.pageLockCreateAction) {
            assert.deepEqual(data.form, {
              valid: true,
              data: {
                siteId: 17,
                pageId: 42,
                reason: "failure",
                lockType: "permission-only",
                overrideExisting: false
              }
            })
          }
        }
      }
    )
  })

  test("missing sessions and invalid JSON are rejected before mutation", async () => {
    const calls: string[] = []
    await withClientRequest(
      async (method) => {
        calls.push(method)
        if (method === "session_get") return { user_id: 314 }
        throw new Error("mutation should not run")
      },
      async () => {
        const missingSession = await actions.pageLockRemoveAction(
          eventFor({ siteId: 17, pageId: 42 }, null)
        )
        assert.equal((missingSession as { status: number }).status, 401)

        const malformed = await actions.pageHoldGetAction({
          ...eventFor({ siteId: 17, pageId: 42 }),
          request: new Request("https://wikijump.test/article?/action", {
            method: "POST",
            headers: {
              "content-type": "application/json",
              "X-Wikijump-Site-Id": "17",
              "X-Wikijump-Site-Slug": "test"
            },
            body: "not-json"
          })
        })
        assert.equal((malformed as { status: number }).status, 400)
      }
    )
    assert.deepEqual(calls, [])
  })
})
