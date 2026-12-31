import assert from "node:assert/strict"
import { after, test } from "node:test"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

const hooks = registerPageActionModuleHooks()

const { client } = (await import("../src/lib/server/deepwell/index.ts")) as unknown as {
  client: {
    request: (
      method: string,
      params: unknown,
      requestContext?: Record<string, unknown>
    ) => Promise<unknown>
  }
}
const {
  pageEditLockAcquireAction,
  pageEditLockForceAcquireAction,
  pageEditLockRenewAction,
  pageEditLockReleaseAction,
  pageEditDraftGetAction,
  pageEditDraftDiscardAction,
  pageEditDraftSynchronizeAction
} =
  (await import("../src/lib/server/load/page/page-edit-lock-actions.ts")) as unknown as {
    pageEditLockAcquireAction: (event: unknown) => Promise<unknown>
    pageEditLockForceAcquireAction: (event: unknown) => Promise<unknown>
    pageEditLockRenewAction: (event: unknown) => Promise<unknown>
    pageEditLockReleaseAction: (event: unknown) => Promise<unknown>
    pageEditDraftGetAction: (event: unknown) => Promise<unknown>
    pageEditDraftDiscardAction: (event: unknown) => Promise<unknown>
    pageEditDraftSynchronizeAction: (event: unknown) => Promise<unknown>
  }
const {
  membershipJoinAction,
  membershipPasswordAction,
  membershipApplicationAction,
  membershipEmailInvitationAction
} =
  (await import("../src/lib/server/load/page/page-membership-actions.ts")) as unknown as {
    membershipJoinAction: (event: unknown) => Promise<unknown>
    membershipPasswordAction: (event: unknown) => Promise<unknown>
    membershipApplicationAction: (event: unknown) => Promise<unknown>
    membershipEmailInvitationAction: (event: unknown) => Promise<unknown>
  }

after(() => hooks.deregister())

type EventOptions = {
  body?: unknown
  sessionToken?: string | null
  params?: Record<string, string>
  page?: string | number
  siteId?: number
}

const eventFor = ({
  body,
  sessionToken = "session-token",
  params = { slug: "article" },
  page = "article",
  siteId = 17
}: EventOptions = {}) => ({
  request: new Request("https://wikijump.test/article?/action", {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "X-Wikijump-Site-Id": String(siteId),
      "X-Wikijump-Site-Slug": "test"
    },
    ...(body === undefined ? {} : { body: JSON.stringify(body) })
  }),
  params,
  getClientAddress: () => "192.0.2.44",
  cookies: { get: () => sessionToken },
  locals: {
    requestContext: {
      siteId,
      page,
      ...(sessionToken === undefined || sessionToken === null ? {} : { sessionToken })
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

const authenticatedRpc =
  (calls: { method: string; params: unknown; context: unknown }[], result: unknown) =>
  async (method: string, params: unknown, context?: Record<string, unknown>) => {
    calls.push({ method, params, context })
    if (method === "session_get") return { user_id: 314 }
    return result
  }

const validLockBody = {
  mode: "section",
  sectionIndex: 2
}
const validMembershipBody = {
  pageId: 42,
  lastRevisionId: 9,
  actionIndex: 1,
  actionFingerprint: "fingerprint"
}

test("edit lock actions validate input and preserve the page context in RPC calls", async () => {
  const calls: { method: string; params: unknown; context: unknown }[] = []
  const result = { grant: { lock_id: 7 }, conflicts: [] }

  await withClientRequest(authenticatedRpc(calls, result), async () => {
    assert.deepEqual(await pageEditLockAcquireAction(eventFor({ body: validLockBody })), {
      res: result
    })
    assert.deepEqual(
      await pageEditLockForceAcquireAction(
        eventFor({ body: { mode: "page", sectionIndex: null } })
      ),
      { res: result }
    )
  })

  assert.deepEqual(calls, [
    {
      method: "session_get",
      params: ["session-token"],
      context: undefined
    },
    {
      method: "page_edit_lock_acquire",
      params: { page: "article", mode: "section", section_index: 2 },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    {
      method: "session_get",
      params: ["session-token"],
      context: undefined
    },
    {
      method: "page_edit_lock_force_acquire",
      params: { page: "article", mode: "page", section_index: undefined },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    }
  ])

  const malformed = await pageEditLockAcquireAction(
    eventFor({ body: { mode: "invalid", sectionIndex: 2 } })
  )
  assert.equal((malformed as { status: number }).status, 400)

  const unauthenticated = await pageEditLockAcquireAction(
    eventFor({ body: validLockBody, sessionToken: null })
  )
  assert.equal((unauthenticated as { status: number }).status, 401)

  const fallbackCalls: { method: string; params: unknown }[] = []
  await withClientRequest(
    async (method, params) => {
      fallbackCalls.push({ method, params })
      if (method === "session_get") return { user_id: 314 }
      return result
    },
    () => pageEditLockAcquireAction(eventFor({ body: validLockBody, params: {} }))
  )
  assert.deepEqual(fallbackCalls[1], {
    method: "page_edit_lock_acquire",
    params: { page: "", mode: "section", section_index: 2 }
  })
})

test("renew and release actions send lock credentials and convert backend failures", async () => {
  const calls: { method: string; params: unknown; context: unknown }[] = []
  const renewal = {
    lock_id: 7,
    lock_secret: "rotated",
    base_revision_id: 11,
    lock_recreated: false,
    expires_at: "2026-12-31T00:00:00Z"
  }

  await withClientRequest(authenticatedRpc(calls, renewal), async () => {
    assert.deepEqual(
      await pageEditLockRenewAction(
        eventFor({
          body: {
            lockId: 7,
            lockSecret: "secret",
            mode: "append"
          }
        })
      ),
      { res: renewal }
    )
    assert.deepEqual(
      await pageEditLockReleaseAction(
        eventFor({ body: { lockId: 7, lockSecret: "secret" } })
      ),
      { res: renewal }
    )
  })

  assert.deepEqual(calls, [
    {
      method: "session_get",
      params: ["session-token"],
      context: undefined
    },
    {
      method: "page_edit_lock_renew",
      params: {
        page: "article",
        lock_id: 7,
        lock_secret: "secret",
        mode: "append",
        section_index: undefined
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    {
      method: "session_get",
      params: ["session-token"],
      context: undefined
    },
    {
      method: "page_edit_lock_release",
      params: { page: "article", lock_id: 7, lock_secret: "secret" },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    }
  ])

  const failingRequest = async (method: string) => {
    if (method === "session_get") return { user_id: 314 }
    throw Object.assign(new Error("lock conflict"), { code: 4304 })
  }
  const failure = await withClientRequest(failingRequest, () =>
    pageEditLockRenewAction(
      eventFor({ body: { lockId: 7, lockSecret: "secret", mode: "page" } })
    )
  )
  assert.equal((failure as { status: number }).status, 409)
  assert.deepEqual((failure as { data: unknown }).data, {
    message: "lock conflict",
    code: 4304
  })

  const releaseFailure = await withClientRequest(failingRequest, () =>
    pageEditLockReleaseAction(
      eventFor({ body: { lockId: 7, lockSecret: "secret" }, params: {} })
    )
  )
  assert.equal((releaseFailure as { status: number }).status, 409)

  const fallbackCalls: { method: string; params: unknown }[] = []
  await withClientRequest(
    async (method, params) => {
      fallbackCalls.push({ method, params })
      if (method === "session_get") return { user_id: 314 }
      return renewal
    },
    () =>
      pageEditLockRenewAction(
        eventFor({
          body: {
            lockId: 7,
            lockSecret: "secret",
            mode: "append"
          },
          params: {}
        })
      )
  )
  assert.deepEqual(fallbackCalls[1], {
    method: "page_edit_lock_renew",
    params: {
      page: "",
      lock_id: 7,
      lock_secret: "secret",
      mode: "append",
      section_index: undefined
    }
  })
})

test("draft actions use the authenticated identity and synchronize with or without a lease", async () => {
  const calls: { method: string; params: unknown; context: unknown }[] = []
  await withClientRequest(authenticatedRpc(calls, { saved: true }), async () => {
    assert.deepEqual(await pageEditDraftGetAction(eventFor({ body: { pageId: 42 } })), {
      res: { saved: true }
    })
    assert.deepEqual(await pageEditDraftDiscardAction(eventFor({ body: {} })), {
      res: { saved: true }
    })
    assert.deepEqual(
      await pageEditDraftSynchronizeAction(
        eventFor({
          body: {
            pageId: 42,
            mode: "section",
            sectionIndex: null,
            title: "Title",
            wikitext: "Text",
            comments: "Comment"
          }
        })
      ),
      { res: { saved_draft: true } }
    )
    assert.deepEqual(
      await pageEditDraftSynchronizeAction(
        eventFor({
          body: {
            mode: "page",
            title: "Title 2",
            wikitext: "Text 2",
            comments: "Comment 2",
            lockId: 7,
            lockSecret: "secret"
          }
        })
      ),
      { res: { saved: true } }
    )
  })

  assert.deepEqual(calls, [
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "page_draft_get",
      params: { site_id: 17, user_id: 314, page_id: 42, slug: "article" },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "page_draft_remove",
      params: { site_id: 17, user_id: 314, page_id: undefined, slug: "article" },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "page_draft_save",
      params: {
        site_id: 17,
        user_id: 314,
        page_id: 42,
        slug: "article",
        title: "Title",
        wikitext: "Text",
        comments: "Comment"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "page_draft_save",
      params: {
        site_id: 17,
        user_id: 314,
        page_id: undefined,
        slug: "article",
        title: "Title 2",
        wikitext: "Text 2",
        comments: "Comment 2"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    {
      method: "page_edit_lock_renew",
      params: {
        page: "article",
        lock_id: 7,
        lock_secret: "secret",
        mode: "page",
        section_index: undefined
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    }
  ])

  const invalid = await pageEditDraftSynchronizeAction(
    eventFor({ body: { mode: "page", title: "Title", wikitext: "Text" } })
  )
  assert.equal((invalid as { status: number }).status, 400)

  const partialLease = await withClientRequest(
    authenticatedRpc(calls, { saved: true }),
    () =>
      pageEditDraftSynchronizeAction(
        eventFor({
          body: {
            mode: "page",
            title: "Title 3",
            wikitext: "Text 3",
            comments: "Comment 3",
            lockId: 8
          },
          params: {}
        })
      )
  )
  assert.deepEqual(partialLease, { res: { saved_draft: true } })

  const completeLease = await withClientRequest(
    authenticatedRpc(calls, { saved: true }),
    () =>
      pageEditDraftSynchronizeAction(
        eventFor({
          body: {
            mode: "page",
            title: "Title 4",
            wikitext: "Text 4",
            comments: "Comment 4",
            lockId: 9,
            lockSecret: "secret"
          },
          params: {}
        })
      )
  )
  assert.deepEqual(completeLease, { res: { saved: true } })

  const failingRequest = async (method: string) => {
    if (method === "session_get") return { user_id: 314 }
    throw new Error("draft backend unavailable")
  }
  for (const action of [pageEditDraftGetAction, pageEditDraftDiscardAction]) {
    const failure = await withClientRequest(failingRequest, () =>
      action(eventFor({ body: {} }))
    )
    assert.equal((failure as { status: number }).status, 500)
    assert.deepEqual((failure as { data: unknown }).data, {
      message: "draft backend unavailable"
    })
  }
})

test("membership actions pass validated values, client address, and actor context to Deepwell", async () => {
  const calls: { method: string; params: unknown; context: unknown }[] = []
  const outcomes = {
    membership_join: "joined",
    membership_password_submit: "wrong_password",
    membership_application_submit: "submitted",
    membership_email_invitation_accept: {
      status: "accepted",
      site_name: "Test",
      site_slug: "test"
    }
  }

  await withClientRequest(
    async (method, params, context) => {
      calls.push({ method, params, context })
      if (method === "session_get") return { user_id: 314 }
      return outcomes[method as keyof typeof outcomes]
    },
    async () => {
      assert.deepEqual(
        await membershipJoinAction(eventFor({ body: validMembershipBody })),
        { res: "joined" }
      )
      assert.deepEqual(
        await membershipPasswordAction(
          eventFor({ body: { ...validMembershipBody, password: "pw" } })
        ),
        { res: "wrong_password" }
      )
      assert.deepEqual(
        await membershipApplicationAction(
          eventFor({ body: { ...validMembershipBody, comment: "Please join" } })
        ),
        { res: "submitted" }
      )
      assert.deepEqual(
        await membershipEmailInvitationAction(
          eventFor({
            body: validMembershipBody,
            params: { slug: "article", extra: "/hash/opaque-token" }
          })
        ),
        { res: outcomes.membership_email_invitation_accept }
      )
    }
  )

  assert.deepEqual(calls, [
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "membership_join",
      params: {
        page_id: 42,
        last_revision_id: 9,
        action_index: 1,
        action_fingerprint: "fingerprint",
        ip_address: "192.0.2.44"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "membership_password_submit",
      params: {
        page_id: 42,
        last_revision_id: 9,
        action_index: 1,
        action_fingerprint: "fingerprint",
        password: "pw",
        ip_address: "192.0.2.44"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "membership_application_submit",
      params: {
        page_id: 42,
        last_revision_id: 9,
        action_index: 1,
        action_fingerprint: "fingerprint",
        comment: "Please join"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    },
    { method: "session_get", params: ["session-token"], context: undefined },
    {
      method: "membership_email_invitation_accept",
      params: {
        page_id: 42,
        last_revision_id: 9,
        action_index: 1,
        action_fingerprint: "fingerprint",
        hash: "opaque-token",
        ip_address: "192.0.2.44"
      },
      context: { siteId: 17, page: "article", sessionToken: "session-token" }
    }
  ])
})

test("membership actions reject invalid bodies and missing sessions before mutation", async () => {
  let mutations = 0
  const request = async (method: string) => {
    if (method !== "session_get") mutations += 1
    return { user_id: 314 }
  }

  await withClientRequest(request, async () => {
    const invalidBodies = [
      [membershipJoinAction, { ...validMembershipBody, actionIndex: -1 }],
      [membershipPasswordAction, { ...validMembershipBody, password: 7 }],
      [membershipApplicationAction, { ...validMembershipBody, comment: undefined }],
      [membershipEmailInvitationAction, { ...validMembershipBody, pageId: "42" }]
    ] as const
    for (const [action, body] of invalidBodies) {
      const failure = await action(eventFor({ body }))
      assert.equal((failure as { status: number }).status, 400)
    }

    const missingSession = await membershipJoinAction(
      eventFor({ body: validMembershipBody, sessionToken: null })
    )
    assert.equal((missingSession as { status: number }).status, 401)
  })

  assert.equal(mutations, 0)

  const backendFailure = await withClientRequest(
    async (method) => {
      if (method === "session_get") return { user_id: 314 }
      throw new Error("membership backend unavailable")
    },
    () =>
      membershipApplicationAction(
        eventFor({ body: { ...validMembershipBody, comment: "x" } })
      )
  )
  assert.equal((backendFailure as { status: number }).status, 500)
  assert.deepEqual((backendFailure as { data: unknown }).data, {
    message: "membership backend unavailable"
  })
})

test("email invitation route parsing is case-insensitive and uses the last matching hash segment", async () => {
  const hashes: unknown[] = []
  await withClientRequest(
    async (method, params) => {
      if (method === "session_get") return { user_id: 314 }
      hashes.push((params as { hash: string }).hash)
      return { status: "unavailable" }
    },
    async () => {
      const body = { ...validMembershipBody }
      await membershipEmailInvitationAction(
        eventFor({ body, params: { slug: "article", extra: "/HASH/first/hash/last" } })
      )
      await membershipEmailInvitationAction(
        eventFor({ body, params: { slug: "article" } })
      )
    }
  )
  assert.deepEqual(hashes, ["last", ""])
})
