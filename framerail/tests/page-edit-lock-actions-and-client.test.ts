import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, before, describe, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"
import type { SsrModuleExport } from "./test-types.ts"

registerNodeTestModuleHooks()
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$lib/server/deepwell/page") {
      return {
        url: `data:text/javascript,${encodeURIComponent(`
          import { client } from "$lib/server/deepwell";
          export const pageDraftSave = (input, context) => client.request("page_draft_save", {
            site_id: input.siteId, user_id: input.userId, page_id: input.pageId,
            slug: input.slug, title: input.title, wikitext: input.wikitext, comments: input.comments
          }, context);
          export const pageDraftGet = (input, context) => client.request("page_draft_get", {
            site_id: input.siteId, user_id: input.userId, page_id: input.pageId, slug: input.slug
          }, context);
          export const pageDraftRemove = (input, context) => client.request("page_draft_remove", {
            site_id: input.siteId, user_id: input.userId, page_id: input.pageId, slug: input.slug
          }, context);
        `)}`,
        shortCircuit: true
      }
    }
    return nextResolve(specifier, context)
  }
})

const actions = await import("../src/lib/server/load/page/page-edit-lock-actions.ts")
const lock = await import("../src/lib/server/deepwell/page-edit-lock.ts")
const { client } = await import("../src/lib/server/deepwell/index.ts")

const SITE_ID = 17
const SESSION_TOKEN = "page-edit-lock-test-session"
const SESSION = {
  session_token: SESSION_TOKEN,
  user_id: 91,
  created_at: "2026-12-01T00:00:00Z",
  expires_at: "2026-12-02T00:00:00Z",
  ip_address: "192.0.2.91",
  user_agent: "page edit lock tests",
  restricted: false
}

type RpcCall = {
  method: string
  params: unknown
  context: unknown
}

const event = (
  body: unknown,
  {
    slug = "main",
    sessionToken = SESSION_TOKEN,
    requestContext = { siteId: SITE_ID, page: "main", sessionToken },
    raw = false,
    params = { slug }
  }: {
    slug?: string
    sessionToken?: string | null
    requestContext?: unknown
    raw?: boolean
    params?: Record<string, string>
  } = {}
): SsrModuleExport => ({
  request: new Request(`https://wikijump.test/${slug}`, {
    method: "POST",
    body: raw ? String(body) : JSON.stringify(body),
    headers: {
      "content-type": "application/json",
      "X-Wikijump-Site-Id": String(SITE_ID),
      "X-Wikijump-Site-Slug": "test"
    }
  }),
  params,
  cookies: { get: () => sessionToken },
  locals: { requestContext }
})

const actionStatus = (value: unknown): number => (value as { status: number }).status

describe("page edit lock actions and Deepwell client", () => {
  const calls: RpcCall[] = []
  let originalRequest: typeof client.request

  before(() => {
    originalRequest = client.request.bind(client)
  })

  after(() => {
    client.request = originalRequest
  })

  const mockRpc = (overrides: Record<string, unknown> = {}) => {
    calls.length = 0
    client.request = async (method, params, context) => {
      calls.push({ method, params, context })
      if (method === "session_get") return SESSION
      if (method in overrides) {
        const result = overrides[method]
        if (result instanceof Error) throw result
        return result
      }
      throw new Error(`Unexpected RPC method ${method}`)
    }
  }

  test("acquire and force acquire validate input and forward the routed slug", async () => {
    const output = {
      grant: {
        lock_id: 12,
        lock_secret: "secret",
        base_revision_id: 4,
        expires_at: "2026-12-01T01:00:00Z"
      },
      conflicts: []
    }
    mockRpc({ page_edit_lock_acquire: output, page_edit_lock_force_acquire: output })

    assert.deepEqual(
      await actions.pageEditLockAcquireAction(
        event({ mode: "section", sectionIndex: null })
      ),
      { res: output }
    )
    assert.deepEqual(
      await actions.pageEditLockForceAcquireAction(
        event({ mode: "append", sectionIndex: 2 })
      ),
      { res: output }
    )
    assert.deepEqual(
      calls.map(({ method, params, context }) => ({ method, params, context })),
      [
        { method: "session_get", params: [SESSION_TOKEN], context: undefined },
        {
          method: "page_edit_lock_acquire",
          params: { page: "main", mode: "section", section_index: undefined },
          context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
        },
        { method: "session_get", params: [SESSION_TOKEN], context: undefined },
        {
          method: "page_edit_lock_force_acquire",
          params: { page: "main", mode: "append", section_index: 2 },
          context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
        }
      ]
    )

    mockRpc({ page_edit_lock_acquire: output })
    await actions.pageEditLockAcquireAction(event({ mode: "page" }, { params: {} }))
    assert.equal((calls.at(-1)?.params as Record<string, unknown>).page, "")
  })

  test("acquire accepts a numeric page selector only in the client helper", async () => {
    const output = { grant: null, conflicts: [] }
    mockRpc({ page_edit_lock_acquire: output })
    const requestContext = { siteId: SITE_ID, page: 42 }

    assert.deepEqual(
      await lock.pageEditLockAcquire(
        { pageId: 42, slug: "ignored", mode: "page", sectionIndex: undefined },
        requestContext
      ),
      output
    )
    assert.deepEqual(calls[0], {
      method: "page_edit_lock_acquire",
      params: { page: 42, mode: "page", section_index: undefined },
      context: requestContext
    })
  })

  test("renew and release actions forward credentials and return RPC results", async () => {
    const renewed = {
      lock_id: 12,
      lock_secret: "secret-2",
      base_revision_id: null,
      lock_recreated: true,
      expires_at: "2026-12-01T01:00:00Z"
    }
    mockRpc({ page_edit_lock_renew: renewed, page_edit_lock_release: false })

    assert.deepEqual(
      await actions.pageEditLockRenewAction(
        event({ lockId: 12, lockSecret: "secret", mode: "page", sectionIndex: 3 })
      ),
      { res: renewed }
    )
    assert.deepEqual(
      await actions.pageEditLockReleaseAction(
        event({ lockId: 12, lockSecret: "secret" })
      ),
      { res: false }
    )
    assert.deepEqual(calls.slice(1), [
      {
        method: "page_edit_lock_renew",
        params: {
          page: "main",
          lock_id: 12,
          lock_secret: "secret",
          mode: "page",
          section_index: 3
        },
        context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
      },
      { method: "session_get", params: [SESSION_TOKEN], context: undefined },
      {
        method: "page_edit_lock_release",
        params: { page: "main", lock_id: 12, lock_secret: "secret" },
        context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
      }
    ])

    mockRpc({ page_edit_lock_release: true })
    await actions.pageEditLockReleaseAction(
      event({ lockId: 12, lockSecret: "secret" }, { params: {} })
    )
    assert.equal((calls.at(-1)?.params as Record<string, unknown>).page, "")

    mockRpc({ page_edit_lock_renew: renewed })
    await actions.pageEditLockRenewAction(
      event({ lockId: 12, lockSecret: "secret", mode: "page" }, { params: {} })
    )
    assert.equal((calls.at(-1)?.params as Record<string, unknown>).page, "")
  })

  test("draft get and discard use the authenticated identity and page context", async () => {
    const draft = { slug: "main", title: "Draft", wikitext: "text", comments: "note" }
    mockRpc({ page_draft_get: draft, page_draft_remove: true })

    assert.deepEqual(await actions.pageEditDraftGetAction(event({ pageId: 42 })), {
      res: draft
    })
    assert.deepEqual(
      await actions.pageEditDraftDiscardAction(event({}, { params: {} })),
      { res: true }
    )
    assert.deepEqual(calls, [
      { method: "session_get", params: [SESSION_TOKEN], context: undefined },
      {
        method: "page_draft_get",
        params: { site_id: SITE_ID, user_id: 91, page_id: 42, slug: "main" },
        context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
      },
      { method: "session_get", params: [SESSION_TOKEN], context: undefined },
      {
        method: "page_draft_remove",
        params: { site_id: SITE_ID, user_id: 91, page_id: undefined, slug: "" },
        context: { siteId: SITE_ID, page: undefined, sessionToken: SESSION_TOKEN }
      }
    ])

    mockRpc({ page_draft_get: new Error("get failed") })
    const failedGet = await actions.pageEditDraftGetAction(event({}))
    assert.equal(actionStatus(failedGet), 500)
  })

  test("draft synchronize saves and renews when both lock credentials are present", async () => {
    const renewed = {
      lock_id: 12,
      lock_secret: "secret-2",
      base_revision_id: 4,
      lock_recreated: false,
      expires_at: "2026-12-01T01:00:00Z"
    }
    mockRpc({ page_draft_save: true, page_edit_lock_renew: renewed })

    assert.deepEqual(
      await actions.pageEditDraftSynchronizeAction(
        event({
          pageId: 42,
          lockId: 12,
          lockSecret: "secret",
          mode: "section",
          sectionIndex: null,
          title: "Title",
          wikitext: "Text",
          comments: "Comment"
        })
      ),
      { res: renewed }
    )
    assert.deepEqual(calls.slice(1), [
      {
        method: "page_draft_save",
        params: {
          site_id: SITE_ID,
          user_id: 91,
          page_id: 42,
          slug: "main",
          title: "Title",
          wikitext: "Text",
          comments: "Comment"
        },
        context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
      },
      {
        method: "page_edit_lock_renew",
        params: {
          page: "main",
          lock_id: 12,
          lock_secret: "secret",
          mode: "section",
          section_index: undefined
        },
        context: { siteId: SITE_ID, page: "main", sessionToken: SESSION_TOKEN }
      }
    ])

    mockRpc({ page_draft_save: true, page_edit_lock_renew: renewed })
    await actions.pageEditDraftSynchronizeAction(
      event(
        {
          lockId: 12,
          lockSecret: "secret",
          mode: "page",
          title: "Title",
          wikitext: "Text",
          comments: "Comment"
        },
        { params: {} }
      )
    )
    assert.equal((calls.at(-1)?.params as Record<string, unknown>).page, "")
  })

  test("draft synchronize returns saved_draft without a complete lock", async () => {
    mockRpc({ page_draft_save: true, page_edit_lock_renew: "must not renew" })

    assert.deepEqual(
      await actions.pageEditDraftSynchronizeAction(
        event({
          mode: "page",
          lockId: 12,
          title: "Title",
          wikitext: "Text",
          comments: "Comment"
        })
      ),
      { res: { saved_draft: true } }
    )
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "page_draft_save"]
    )
  })

  test("invalid action payloads and endpoint errors become action failures", async () => {
    mockRpc()
    const invalid = await actions.pageEditLockAcquireAction(
      event("not-json", { raw: true })
    )
    assert.equal(actionStatus(invalid), 400)

    const malformed = await actions.pageEditLockRenewAction(
      event({ lockId: "wrong", lockSecret: "secret", mode: "page" })
    )
    assert.equal(actionStatus(malformed), 400)

    mockRpc({ page_edit_lock_release: new Error("release failed") })
    const failedRelease = await actions.pageEditLockReleaseAction(
      event({ lockId: 12, lockSecret: "secret" })
    )
    assert.equal(actionStatus(failedRelease), 500)

    mockRpc({ page_draft_remove: new Error("discard failed") })
    const failedDiscard = await actions.pageEditDraftDiscardAction(event({}))
    assert.equal(actionStatus(failedDiscard), 500)

    mockRpc({ page_draft_save: new Error("save failed") })
    const failedSynchronize = await actions.pageEditDraftSynchronizeAction(
      event({ mode: "page", title: "Title", wikitext: "Text", comments: "Comment" })
    )
    assert.equal(actionStatus(failedSynchronize), 500)

    const unauthenticated = await actions.pageEditLockAcquireAction(
      event(
        { mode: "page" },
        {
          sessionToken: null,
          requestContext: { siteId: SITE_ID, page: "main" },
          params: {}
        }
      )
    )
    assert.equal(actionStatus(unauthenticated), 401)
  })

  test("pageSave includes and omits an edit lease and normalizes bypassFilter", async () => {
    const saved = {
      revision_id: 7,
      revision_number: 3,
      lock_recreated: false
    }
    mockRpc({ page_edit: saved })
    const context = { siteId: SITE_ID, page: "main" }

    assert.deepEqual(
      await lock.pageSave(
        {
          siteId: SITE_ID,
          pageId: undefined,
          slug: "main",
          userId: 91,
          userIpAddr: "192.0.2.91",
          lastRevisionId: 6,
          revisionComments: "comment",
          wikitext: "text",
          title: "title",
          altTitle: undefined,
          tags: ["tag"],
          lease: {
            lockId: 12,
            lockSecret: "secret",
            mode: "append",
            sectionIndex: 1
          },
          bypassFilter: true
        },
        context
      ),
      saved
    )
    assert.deepEqual(calls[0], {
      method: "page_edit",
      params: {
        site_id: SITE_ID,
        page: "main",
        last_revision_id: 6,
        revision_comments: "comment",
        user_id: 91,
        ip_address: "192.0.2.91",
        wikitext: "text",
        title: "title",
        alt_title: undefined,
        tags: ["tag"],
        lease: {
          lock_id: 12,
          lock_secret: "secret",
          mode: "append",
          section_index: 1
        },
        bypass_filter: true
      },
      context
    })

    await lock.pageSave(
      {
        siteId: SITE_ID,
        pageId: 42,
        slug: "ignored",
        userId: 91,
        userIpAddr: "192.0.2.91",
        lastRevisionId: 6,
        revisionComments: "comment",
        wikitext: "text",
        title: "title",
        tags: [],
        bypassFilter: false
      },
      context
    )
    const secondSaveParams = calls[1].params as Record<string, unknown>
    assert.equal(secondSaveParams.page, 42)
    assert.equal(secondSaveParams.bypass_filter, false)
    assert.equal(secondSaveParams.lease, undefined)
  })

  test("lock renew and release helpers select page IDs when available", async () => {
    mockRpc({ page_edit_lock_renew: { lock_id: 1 }, page_edit_lock_release: true })
    const context = { siteId: SITE_ID }

    await lock.pageEditLockRenew(
      {
        pageId: 42,
        slug: "ignored",
        lockId: 1,
        lockSecret: "secret",
        mode: "page",
        sectionIndex: 0
      },
      context
    )
    await lock.pageEditLockRelease(
      { pageId: 42, slug: "ignored", lockId: 1, lockSecret: "secret" },
      context
    )
    assert.deepEqual(
      calls.map(({ method, params }) => ({ method, params })),
      [
        {
          method: "page_edit_lock_renew",
          params: {
            page: 42,
            lock_id: 1,
            lock_secret: "secret",
            mode: "page",
            section_index: 0
          }
        },
        {
          method: "page_edit_lock_release",
          params: { page: 42, lock_id: 1, lock_secret: "secret" }
        }
      ]
    )
  })

  test("secondsUntil clamps expired leases and rounds future leases", () => {
    const originalNow = Date.now
    Date.now = () => Date.parse("2026-12-01T00:00:00Z")
    try {
      assert.equal(lock.secondsUntil("2026-11-30T23:59:59Z"), 0)
      assert.equal(lock.secondsUntil("2026-12-01T00:00:01.6Z"), 2)
    } finally {
      Date.now = originalNow
    }
  })

  test("wikidotSectionRange recognizes heading syntax and section boundaries", () => {
    const text = "intro\n+ One\nbody\n++* Two\r\nchild\n+++ Three\nend\n+ Four\nlast"
    assert.deepEqual(lock.wikidotSectionRange(text, 0), {
      rangeStart: 1,
      rangeEnd: 6,
      text: "+ One\nbody\n++* Two\nchild\n+++ Three\nend"
    })
    assert.deepEqual(lock.wikidotSectionRange(text, 1), {
      rangeStart: 3,
      rangeEnd: 6,
      text: "++* Two\nchild\n+++ Three\nend"
    })
    assert.deepEqual(lock.wikidotSectionRange(text, 2), {
      rangeStart: 5,
      rangeEnd: 6,
      text: "+++ Three\nend"
    })
    assert.deepEqual(lock.wikidotSectionRange(text, 3), {
      rangeStart: 7,
      rangeEnd: 8,
      text: "+ Four\nlast"
    })
    assert.equal(lock.wikidotSectionRange(text, -1), null)
    assert.equal(lock.wikidotSectionRange(text, 4), null)
  })

  test("wikidotSectionRange rejects malformed headings and handles an empty section", () => {
    const malformed = ["plain", "+NoSpace", "******* too many"].join("\n")
    assert.equal(lock.wikidotSectionRange(malformed, 0), null)
    assert.deepEqual(lock.wikidotSectionRange("+*\nbody", 0), {
      rangeStart: 0,
      rangeEnd: 1,
      text: "+*\nbody"
    })
    assert.deepEqual(lock.wikidotSectionRange("+\nbody", 0), {
      rangeStart: 0,
      rangeEnd: 1,
      text: "+\nbody"
    })
  })
})
