import assert from "node:assert/strict"
import { after, test } from "node:test"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

const hooks = registerPageActionModuleHooks()
const {
  pageRevisionBlame,
  pageCheckEmptyPolicy,
  userPageHistory,
  pageDraftListUser,
  pageDraftDiscard,
  pageDraftConvertToPullRequest,
  pageSetVisibilityPolicy
} = await import("../src/lib/server/deepwell/page-history-and-policy.ts")
const {
  collectThemeSiteFileReferences,
  createSiteFilePresenceCache,
  resolveSiteFilePresence
} = await import("../src/lib/server/load/site-file-presence.ts")
const { siteSettingsExport, siteSettingsImport } =
  await import("../src/lib/server/deepwell/site-settings-transfer.ts")
const { commitPendingBlobUpload } =
  await import("../src/lib/server/deepwell/pending-blob-upload.ts")
const { registrationChallengeIssue, registrationChallengeVerify } =
  await import("../src/lib/server/deepwell/registration-challenge.ts")
const { client } = await import("../src/lib/server/deepwell/index.ts")
after(() => hooks.deregister())

type RequestCall = (
  method: string,
  params: unknown,
  context?: unknown
) => Promise<unknown>

const rpcClient = client as unknown as { request: RequestCall }

const withRequest = async <T>(request: RequestCall, operation: () => Promise<T>) => {
  const original = rpcClient.request
  rpcClient.request = request
  try {
    return await operation()
  } finally {
    rpcClient.request = original
  }
}

const context = { sessionToken: "session-17", siteId: 17, page: "home" }

test("page history helpers normalize defaults and forward their RPC payloads", async () => {
  const calls: { method: string; params: unknown; context?: unknown }[] = []
  const responseByMethod: Record<string, unknown> = {
    page_revision_blame: { revision_id: 41, lines: [] },
    page_check_empty_policy: true,
    user_page_history: { user_id: 7, total_count: 0, entries: [] },
    page_draft_list_user: [],
    page_draft_discard: true,
    page_draft_convert_to_pull_request: { pull_request_id: 53 },
    page_set_visibility_policy: "members-only"
  }
  const request: RequestCall = async (method, params, requestContext) => {
    calls.push({ method, params, context: requestContext })
    return responseByMethod[method]
  }

  await withRequest(request, async () => {
    await pageRevisionBlame(17, 23, undefined, context)
    await pageCheckEmptyPolicy({ siteId: 17, pageId: undefined, userId: 7, wikitext: "" })
    await pageCheckEmptyPolicy(
      {
        siteId: 17,
        pageId: 23,
        userId: 7,
        wikitext: "content",
        confirmEmpty: true
      },
      context
    )
    await userPageHistory({
      userId: 7,
      siteId: 17,
      includeDeleted: false,
      limit: 20,
      offset: 5
    })
    await userPageHistory({ userId: 8 })
    await pageDraftListUser(17, 7, true, context)
    await pageDraftListUser(17, 8)
    await pageDraftDiscard({ siteId: 17, userId: 7, pageId: null, slug: "draft" })
    await pageDraftDiscard(
      {
        siteId: 17,
        userId: 7,
        pageId: 23,
        slug: "draft",
        confirmDiscard: true
      },
      context
    )
    await pageDraftConvertToPullRequest({
      siteId: 17,
      userId: 7,
      pageId: 23,
      slug: "draft",
      title: "Draft"
    })
    await pageDraftConvertToPullRequest(
      {
        siteId: 17,
        userId: 7,
        pageId: 23,
        slug: "draft",
        title: "Draft",
        description: "details",
        discussionThreadId: 61,
        removeDraft: false
      },
      context
    )
    await pageSetVisibilityPolicy(
      {
        siteId: 17,
        pageId: 23,
        visibilityPolicy: "staff-only",
        userId: 7,
        ipAddress: "192.0.2.17"
      },
      context
    )
  })

  assert.deepEqual(calls, [
    {
      method: "page_revision_blame",
      params: { site_id: 17, page_id: 23, revision_number: undefined },
      context
    },
    {
      method: "page_check_empty_policy",
      params: {
        site_id: 17,
        page_id: null,
        user_id: 7,
        wikitext: "",
        confirm_empty: false
      },
      context: {}
    },
    {
      method: "page_check_empty_policy",
      params: {
        site_id: 17,
        page_id: 23,
        user_id: 7,
        wikitext: "content",
        confirm_empty: true
      },
      context
    },
    {
      method: "user_page_history",
      params: {
        user_id: 7,
        site_id: 17,
        include_deleted: false,
        limit: 20,
        offset: 5
      },
      context: {}
    },
    {
      method: "user_page_history",
      params: {
        user_id: 8,
        site_id: undefined,
        include_deleted: true,
        limit: undefined,
        offset: undefined
      },
      context: {}
    },
    {
      method: "page_draft_list_user",
      params: { site_id: 17, user_id: 7, include_expired: true },
      context
    },
    {
      method: "page_draft_list_user",
      params: { site_id: 17, user_id: 8, include_expired: false },
      context: {}
    },
    {
      method: "page_draft_discard",
      params: {
        site_id: 17,
        user_id: 7,
        page_id: null,
        slug: "draft",
        confirm_discard: false
      },
      context: {}
    },
    {
      method: "page_draft_discard",
      params: {
        site_id: 17,
        user_id: 7,
        page_id: 23,
        slug: "draft",
        confirm_discard: true
      },
      context
    },
    {
      method: "page_draft_convert_to_pull_request",
      params: {
        site_id: 17,
        user_id: 7,
        page_id: 23,
        slug: "draft",
        title: "Draft",
        description: "",
        discussion_thread_id: null,
        remove_draft: true
      },
      context: {}
    },
    {
      method: "page_draft_convert_to_pull_request",
      params: {
        site_id: 17,
        user_id: 7,
        page_id: 23,
        slug: "draft",
        title: "Draft",
        description: "details",
        discussion_thread_id: 61,
        remove_draft: false
      },
      context
    },
    {
      method: "page_set_visibility_policy",
      params: {
        site_id: 17,
        page_id: 23,
        visibility_policy: "staff-only",
        user_id: 7,
        ip_address: "192.0.2.17"
      },
      context
    }
  ])
})

test("theme site-file references accept local assets, deduplicate, and reject unrelated URLs", () => {
  const site = { slug: "example-site", from_wikidot: true }
  assert.deepEqual(
    collectThemeSiteFileReferences(
      {
        type: "custom",
        css: [
          "url(https://example-site.wdfiles.com/local--files/theme/main.css)",
          "@import 'https://example-site.wdfiles.com/local--files/theme/main.css'",
          "url(https://example-site.wdfiles.com/local--files/theme/icon.svg)",
          "url(https://other-site.wdfiles.com/local--files/theme/other.css)",
          "url(https://www.wikidot.com/local--files/theme/no.css)"
        ].join("\n")
      },
      site
    ),
    [
      { page: "theme", name: "main.css" },
      { page: "theme", name: "icon.svg" }
    ]
  )
  assert.deepEqual(
    collectThemeSiteFileReferences(
      {
        type: "external",
        url: "https://example-site.wdfiles.com/local--files/theme/main.css"
      },
      site
    ),
    [{ page: "theme", name: "main.css" }]
  )
  assert.deepEqual(
    collectThemeSiteFileReferences({ type: "external", url: 42 }, site),
    []
  )
  assert.deepEqual(collectThemeSiteFileReferences(null, site), [])
})

test("site-file presence resolves pages concurrently and reuses successful and failed cache entries", async () => {
  const calls: { method: string; params: unknown; context?: unknown }[] = []
  const cache = createSiteFilePresenceCache()
  const request: RequestCall = async (method, params, requestContext) => {
    calls.push({ method, params, context: requestContext })
    if (method === "page_get") {
      const page = (params as { page: string }).page
      if (page === "missing") return null
      if (page === "broken") throw new Error("page unavailable")
      return { page_id: page === "assets" ? 101 : "not-a-number" }
    }
    if (method === "page_get_files") {
      assert.deepEqual(params, { site_id: 17, page_id: 101, deleted: false })
      return [{ name: "main.css" }, { name: "logo.svg" }]
    }
    throw new Error(`Unexpected method ${method}`)
  }
  const references = [
    { page: "assets", name: "main.css" },
    { page: "assets", name: "missing.svg" },
    { page: "missing", name: "anything" },
    { page: "broken", name: "anything" },
    { page: "invalid-id", name: "anything" }
  ] as const

  const first = await withRequest(request, () =>
    resolveSiteFilePresence(references, { siteId: 17, requestContext: context, cache })
  )
  assert.deepEqual(first, new Set(["assets\0main.css"]))
  assert.deepEqual(
    calls.map(({ method, params }) => ({ method, params })),
    [
      {
        method: "page_get",
        params: {
          site_id: 17,
          page: "assets",
          details: { compiled_html: false, wikitext: false }
        }
      },
      {
        method: "page_get",
        params: {
          site_id: 17,
          page: "missing",
          details: { compiled_html: false, wikitext: false }
        }
      },
      {
        method: "page_get",
        params: {
          site_id: 17,
          page: "broken",
          details: { compiled_html: false, wikitext: false }
        }
      },
      {
        method: "page_get",
        params: {
          site_id: 17,
          page: "invalid-id",
          details: { compiled_html: false, wikitext: false }
        }
      },
      { method: "page_get_files", params: { site_id: 17, page_id: 101, deleted: false } }
    ]
  )

  calls.length = 0
  const second = await withRequest(request, () =>
    resolveSiteFilePresence(
      [
        { page: "assets", name: "logo.svg" },
        { page: "broken", name: "anything" }
      ],
      { siteId: 17, cache }
    )
  )
  assert.deepEqual(second, new Set(["assets\0logo.svg"]))
  assert.equal(calls.length, 0)

  calls.length = 0
  const uncachedEmptyReference = await withRequest(request, () =>
    resolveSiteFilePresence([{ page: "", name: "" }], { siteId: 17 })
  )
  assert.deepEqual(uncachedEmptyReference, new Set())
  assert.equal(calls.length, 1)
})

test("site settings transfer validates hexadecimal data and filters string categories", async () => {
  const calls: { method: string; params: unknown; context?: unknown }[] = []
  const request: RequestCall = async (method, params, requestContext) => {
    calls.push({ method, params, context: requestContext })
    if (method === "site_settings_export") {
      return { document: "00ff10", categories: ["appearance", 5, "permissions"] }
    }
    if (method === "site_settings_import") {
      return {
        snapshot: "cafe",
        applied_categories: ["appearance", null, "permissions"],
        failed_category: 9,
        failed_field: "logo",
        error: null
      }
    }
    throw new Error(`Unexpected method ${method}`)
  }
  await withRequest(request, async () => {
    const exported = await siteSettingsExport(17, ["appearance"], "192.0.2.17", context)
    assert.deepEqual([...exported.document], [0, 255, 16])
    assert.deepEqual(exported.categories, ["appearance", "permissions"])

    const imported = await siteSettingsImport(
      17,
      new Uint8Array([0xab, 0xcd]),
      undefined,
      "192.0.2.17",
      context
    )
    assert.deepEqual([...imported.snapshot], [0xca, 0xfe])
    assert.deepEqual(imported.applied_categories, ["appearance", "permissions"])
    assert.equal(imported.failed_category, null)
    assert.equal(imported.failed_field, "logo")
    assert.equal(imported.error, null)
  })
  assert.deepEqual(calls, [
    {
      method: "site_settings_export",
      params: { site: 17, categories: ["appearance"], ip_address: "192.0.2.17" },
      context
    },
    {
      method: "site_settings_import",
      params: {
        site: 17,
        document: "abcd",
        categories: undefined,
        ip_address: "192.0.2.17"
      },
      context
    }
  ])
})

test("site settings transfer accepts empty hexadecimal data and normalizes optional result fields", async () => {
  await withRequest(
    async (method) => {
      if (method === "site_settings_export") {
        return { document: "", categories: null }
      }
      return {
        snapshot: "",
        applied_categories: undefined,
        failed_category: "appearance",
        failed_field: null,
        error: "could not apply"
      }
    },
    async () => {
      const exported = await siteSettingsExport(17, undefined, "192.0.2.17")
      assert.deepEqual([...exported.document], [])
      assert.deepEqual(exported.categories, [])

      const imported = await siteSettingsImport(17, new Uint8Array(), [], "192.0.2.17")
      assert.deepEqual([...imported.snapshot], [])
      assert.deepEqual(imported.applied_categories, [])
      assert.equal(imported.failed_category, "appearance")
      assert.equal(imported.failed_field, null)
      assert.equal(imported.error, "could not apply")
    }
  )
})

test("site settings transfer rejects malformed export and import hexadecimal responses", async () => {
  const original = rpcClient.request
  for (const response of [{ document: "abc" }, { document: "zz" }, { document: 12 }]) {
    rpcClient.request = async () => response
    await assert.rejects(
      siteSettingsExport(17, undefined, "192.0.2.17"),
      /invalid hexadecimal site settings export data/u
    )
  }
  for (const response of [{ snapshot: "abc" }, { snapshot: "zz" }, { snapshot: null }]) {
    rpcClient.request = async () => response
    await assert.rejects(
      siteSettingsImport(17, new Uint8Array([1]), [], "192.0.2.17"),
      /invalid hexadecimal site settings snapshot data/u
    )
  }
  rpcClient.request = original
})

test("pending blob upload commits successfully without cancellation", async () => {
  const calls: string[] = []
  const result = await commitPendingBlobUpload({
    start: async () => {
      calls.push("start")
      return { pending_blob_id: "pending-1", presign_url: "https://upload.test/1" }
    },
    upload: async (url) => {
      calls.push(`upload:${url}`)
    },
    commit: async (id) => {
      calls.push(`commit:${id}`)
      return { file_id: 41 }
    },
    cancel: async (id) => {
      calls.push(`cancel:${id}`)
    }
  })
  assert.deepEqual(result, { file_id: 41 })
  assert.deepEqual(calls, ["start", "upload:https://upload.test/1", "commit:pending-1"])
})

test("pending blob upload cancels after upload or commit failures and preserves the original error", async () => {
  for (const phase of ["upload", "commit"] as const) {
    const originalError = new Error(`${phase} failed`)
    const calls: string[] = []
    const error = await assert.rejects(
      commitPendingBlobUpload({
        start: async () => ({
          pending_blob_id: `pending-${phase}`,
          presign_url: "https://upload.test"
        }),
        upload: async () => {
          calls.push("upload")
          if (phase === "upload") throw originalError
        },
        commit: async () => {
          calls.push("commit")
          if (phase === "commit") throw originalError
          return true
        },
        cancel: async (id) => {
          calls.push(`cancel:${id}`)
        }
      }),
      (candidate: unknown) => candidate === originalError
    )
    assert.equal(error, undefined)
    assert.deepEqual(
      calls,
      phase === "upload"
        ? ["upload", "cancel:pending-upload"]
        : ["upload", "commit", "cancel:pending-commit"]
    )
  }
})

test("pending blob upload does not cancel when start fails and keeps the failure when cancellation fails", async () => {
  const startError = new Error("start failed")
  let cancelCalls = 0
  await assert.rejects(
    commitPendingBlobUpload({
      start: async () => {
        throw startError
      },
      upload: async () => undefined,
      commit: async () => true,
      cancel: async () => {
        cancelCalls += 1
      }
    }),
    (error: unknown) => error === startError
  )
  assert.equal(cancelCalls, 0)

  const commitError = new Error("commit failed")
  const originalError = console.error
  const logs: unknown[][] = []
  console.error = (...args: unknown[]) => logs.push(args)
  try {
    await assert.rejects(
      commitPendingBlobUpload({
        start: async () => ({
          pending_blob_id: "pending-log",
          presign_url: "https://upload.test"
        }),
        upload: async () => undefined,
        commit: async () => {
          throw commitError
        },
        cancel: async () => {
          throw new Error("cancel failed")
        }
      }),
      (error: unknown) => error === commitError
    )
  } finally {
    console.error = originalError
  }
  assert.deepEqual(logs, [["Unable to cancel a failed pending blob upload"]])
})

test("registration challenge helpers forward their inputs and return Deepwell responses", async () => {
  const calls: { method: string; params: unknown }[] = []
  const issue = {
    token: "challenge",
    operation: "add",
    left_operand: 2,
    right_operand: 3,
    expires_at: "soon"
  }
  const verified = { proof_token: "proof", expires_at: "later" }
  await withRequest(
    async (method, params) => {
      calls.push({ method, params })
      return method === "registration_challenge_issue" ? issue : verified
    },
    async () => {
      assert.equal(await registrationChallengeIssue("192.0.2.17"), issue)
      assert.equal(
        await registrationChallengeVerify("challenge", "5", "192.0.2.17"),
        verified
      )
    }
  )
  assert.deepEqual(calls, [
    {
      method: "registration_challenge_issue",
      params: { ip_address: "192.0.2.17" }
    },
    {
      method: "registration_challenge_verify",
      params: { token: "challenge", response: "5", ip_address: "192.0.2.17" }
    }
  ])
})
