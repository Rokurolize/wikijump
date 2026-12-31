import assert from "node:assert/strict"
import { createRequire, registerHooks } from "node:module"
import { after, afterEach, beforeEach, describe, test } from "node:test"
import { pathToFileURL } from "node:url"

import type { JSONRPCParams } from "json-rpc-2.0"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

type ActionResult = {
  status?: number
  data?: Record<string, unknown>
  form?: { valid?: boolean; data?: Record<string, unknown> }
  res?: unknown
}

type Action = (event: unknown) => Promise<ActionResult>

type RelationActionsModule = {
  pageParentSetAction: Action
  pageParentGetAction: Action
  pageParentTraceAction: Action
  pageChildrenGetAction: Action
  pageBacklinksAction: Action
  pageChildrenTreeAction: Action
  pageVoteListAction: Action
  pageVoteCurrentAction: Action
  pageWatchersAction: Action
  pageVoteCastAction: Action
  pageVoteRemoveAction: Action
  pageScoreAction: Action
  wikidotLegacyRateAction: Action
  wikidotLegacySetTagsAction: Action
}

type RevisionActionsModule = {
  pageHistoryAction: Action
  pageRevisionAction: Action
  pageRevisionDiffAction: Action
  pageRevisionEditAction: Action
  pageRollbackAction: Action
  pageDeletedGetAction: Action
  pageRestoreAction: Action
}

type RpcCall = {
  method: string
  params: JSONRPCParams
  context: unknown
}

type RpcHandler = (call: RpcCall) => unknown

type RpcResponses = Record<string, unknown | RpcHandler>

type EventOptions = {
  sessionToken?: string | null
  requestContext?: Record<string, unknown>
  params?: Record<string, string>
  siteId?: number
  getClientAddress?: () => string
}

const SITE_ID = 17
const SESSION_TOKEN = "coverage-session"
const SESSION_USER_ID = 91
const CLIENT_ADDRESS = "192.0.2.91"

const require = createRequire(import.meta.url)
const valibotUrl = pathToFileURL(require.resolve("valibot")).href
const superformsStubUrl = `data:text/javascript,${encodeURIComponent(
  [
    `import { safeParse } from "${valibotUrl}"`,
    `const numberFields = new Set(["siteId", "pageId", "lastRevisionId"])`,
    `const arrayFields = new Set(["addParents", "removeParents"])`,
    "const toData = (formData) => {",
    "  const data = {}",
    "  for (const name of new Set(formData.keys())) {",
    "    const values = formData.getAll(name).map(String)",
    "    if (arrayFields.has(name)) {",
    "      data[name] = values",
    "    } else {",
    "      const value = values[values.length - 1]",
    "      data[name] = numberFields.has(name) ? Number(value) : value",
    "    }",
    "  }",
    "  return data",
    "}",
    "export const superValidate = async (request, schema) => {",
    "  const data = toData(await request.formData())",
    "  const result = safeParse(schema, data)",
    "  return result.success ? { valid: true, data: result.output } : { valid: false, data }",
    "}",
    "export const fail = (status, data) => ({ status, data })",
    "export const withFiles = (value) => value",
    "export const valibot = (schema) => schema"
  ].join("\n")
)}`

const hooks = registerPageActionModuleHooks(superformsStubUrl)
const pageModuleUrl = new URL("../src/lib/server/deepwell/page.ts", import.meta.url).href
const pageHistoryOverrideUrl = `data:text/javascript,${encodeURIComponent(
  [
    `import * as actual from "${pageModuleUrl}"`,
    `export * from "${pageModuleUrl}"`,
    "export const pageHistory = (...args) => {",
    "  const override = globalThis.__wjCoveragePageHistory",
    "  return typeof override === 'function' ? override(...args) : actual.pageHistory(...args)",
    "}"
  ].join("\n")
)}`
const pageHistoryHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (
      specifier === "$lib/server/deepwell/page" &&
      context.parentURL?.includes("/src/lib/server/load/page/page-revision-actions.ts")
    ) {
      return { url: pageHistoryOverrideUrl, shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})

const relationActionsUrl = new URL(
  "../src/lib/server/load/page/page-relation-actions.ts?coverage=1",
  import.meta.url
).href
const revisionActionsUrl = new URL(
  "../src/lib/server/load/page/page-revision-actions.ts?coverage=1",
  import.meta.url
).href
const relationActions = (await import(
  relationActionsUrl
)) as unknown as RelationActionsModule
const revisionActions = (await import(
  revisionActionsUrl
)) as unknown as RevisionActionsModule
const { client } = (await import("../src/lib/server/deepwell/index.ts")) as unknown as {
  client: {
    request: (
      method: string,
      params: JSONRPCParams,
      context?: unknown
    ) => Promise<unknown>
  }
}

const originalClientRequest = client.request.bind(client)
const globalState = globalThis as unknown as {
  __wjCoveragePageHistory?: (...args: unknown[]) => unknown
}

after(() => {
  client.request = originalClientRequest
  pageHistoryHooks.deregister()
  hooks.deregister()
})

const installedSession = () => ({
  session_token: SESSION_TOKEN,
  user_id: SESSION_USER_ID,
  created_at: "2026-01-01T00:00:00Z",
  expires_at: "2026-01-02T00:00:00Z",
  ip_address: CLIENT_ADDRESS,
  user_agent: "coverage test",
  restricted: false
})

const eventEnvelope = (request: Request, options: EventOptions) => {
  const {
    sessionToken,
    requestContext,
    params = { slug: "main" },
    siteId = SITE_ID,
    getClientAddress = () => CLIENT_ADDRESS
  } = options
  return {
    request,
    getClientAddress,
    params,
    locals: {
      requestContext:
        requestContext ??
        (sessionToken ? { siteId, page: "main", sessionToken } : { siteId, page: "main" })
    }
  }
}

const requestHeaders = (siteId: number) => ({
  "X-Wikijump-Site-Id": String(siteId),
  "X-Wikijump-Site-Slug": "test"
})

const jsonEvent = (action: string, body: unknown, options: EventOptions = {}) => {
  const siteId = options.siteId ?? SITE_ID
  const request = new Request(`https://wikijump.test/main?/${action}`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      ...requestHeaders(siteId)
    },
    body: JSON.stringify(body)
  })
  return eventEnvelope(request, options)
}

const formEvent = (
  action: string,
  fields: Record<string, string | number | string[]>,
  options: EventOptions = {}
) => {
  const data = new FormData()
  for (const [name, value] of Object.entries(fields)) {
    if (Array.isArray(value)) {
      for (const entry of value) data.append(name, entry)
    } else {
      data.set(name, String(value))
    }
  }
  const siteId = options.siteId ?? SITE_ID
  const request = new Request(`https://wikijump.test/main?/${action}`, {
    method: "POST",
    headers: requestHeaders(siteId),
    body: data
  })
  return eventEnvelope(request, options)
}

let calls: RpcCall[] = []

const setRpc = (handler: RpcHandler) => {
  client.request = async (method, params, context) => {
    const call = { method, params, context }
    calls.push(call)
    return handler(call)
  }
}

const rpc =
  (responses: RpcResponses): RpcHandler =>
  (call) => {
    if (call.method === "session_get" && !Object.hasOwn(responses, "session_get")) {
      return installedSession()
    }
    if (Object.hasOwn(responses, call.method)) {
      const response = responses[call.method]
      return typeof response === "function" ? (response as RpcHandler)(call) : response
    }
    throw new Error(`Unexpected Deepwell method ${call.method}`)
  }

const failureResponses = (method: string, message = `${method} failed`) => ({
  [method]: () => {
    throw new Error(message)
  }
})

describe("page relation and revision actions coverage", () => {
  beforeEach(() => {
    calls = []
    client.request = originalClientRequest
  })

  afterEach(() => {
    delete globalState.__wjCoveragePageHistory
    client.request = originalClientRequest
  })

  test("pageParentSetAction validates forms, forwards parent changes, and surfaces failures", async () => {
    setRpc(rpc({ parent_update: { added: [101], removed: [true] } }))

    const invalid = await relationActions.pageParentSetAction(
      formEvent("parentSet", { siteId: SITE_ID, comments: "missing page id" })
    )
    assert.equal(invalid.status, 400)
    assert.equal(calls.length, 0)

    const handled = await relationActions.pageParentSetAction(
      formEvent(
        "parentSet",
        {
          siteId: SITE_ID,
          pageId: 42,
          addParents: ["alpha", "beta"],
          removeParents: ["old"]
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.equal(handled.form?.valid, true)
    assert.deepEqual(handled.res, { added: [101], removed: [true] })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "parent_update"]
    )
    assert.deepEqual(calls[1].params, {
      site_id: SITE_ID,
      child: 42,
      user_id: SESSION_USER_ID,
      add: ["alpha", "beta"],
      remove: ["old"]
    })

    calls = []
    setRpc(rpc(failureResponses("parent_update", "parent update rejected")))
    const failed = await relationActions.pageParentSetAction(
      formEvent(
        "parentSet",
        { siteId: SITE_ID, pageId: 42 },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.equal(failed.status, 500)
    assert.equal(failed.data?.message, "parent update rejected")
    assert.equal(failed.data?.form !== undefined, true)
  })

  test("pageParentGetAction and pageParentTraceAction forward the page reference", async () => {
    setRpc(
      rpc({
        parent_get_all: ["Parent One"],
        parent_trace: { parents: ["Parent One"], cycle: false }
      })
    )

    const parents = await relationActions.pageParentGetAction(
      jsonEvent("parentGet", { siteId: SITE_ID, pageId: 42, slug: "main" })
    )
    assert.deepEqual(parents.res, ["Parent One"])
    assert.deepEqual(calls[0].params, { site_id: SITE_ID, page: 42 })

    const trace = await relationActions.pageParentTraceAction(
      jsonEvent("parentTrace", { siteId: SITE_ID, slug: "main" })
    )
    assert.deepEqual(trace.res, { parents: ["Parent One"], cycle: false })
    assert.deepEqual(calls[1].params, { site_id: SITE_ID, page: "main" })

    calls = []
    setRpc(rpc(failureResponses("parent_get_all")))
    const failedParents = await relationActions.pageParentGetAction(
      jsonEvent("parentGet", { siteId: SITE_ID, slug: "main" })
    )
    assert.equal(failedParents.status, 500)

    calls = []
    setRpc(rpc(failureResponses("parent_trace")))
    const failedTrace = await relationActions.pageParentTraceAction(
      jsonEvent("parentTrace", { siteId: SITE_ID, slug: "main" })
    )
    assert.equal(failedTrace.status, 500)
  })

  test("pageChildrenGetAction forwards the page reference and surfaces failures", async () => {
    setRpc(rpc({ child_get_all: { children: ["Child One"] } }))

    const result = await relationActions.pageChildrenGetAction(
      jsonEvent("childrenGet", { siteId: SITE_ID, pageId: 42, slug: "main" })
    )
    assert.deepEqual(result.res, { children: ["Child One"] })
    assert.deepEqual(calls[0].params, { site_id: SITE_ID, page: 42 })

    calls = []
    setRpc(rpc(failureResponses("child_get_all")))
    const failed = await relationActions.pageChildrenGetAction(
      jsonEvent("childrenGet", { siteId: SITE_ID, slug: "main" })
    )
    assert.equal(failed.status, 500)
  })

  test("pageBacklinksAction and pageChildrenTreeAction use the route slug fallback", async () => {
    setRpc(
      rpc({
        page_backlinks_view: [{ slug: "linker", title: "Linker" }],
        page_children_tree_view: {
          root_page_id: 42,
          root_slug: "main",
          root_title: "Main",
          children: [],
          rendered_html: ""
        }
      })
    )

    const backlinks = await relationActions.pageBacklinksAction(
      jsonEvent("backlinks", {}, { params: { slug: "fixture" } })
    )
    assert.deepEqual(backlinks.res, [{ slug: "linker", title: "Linker" }])
    assert.deepEqual(calls[0].params, { site_id: SITE_ID, page: "fixture" })

    const backlinksFallback = await relationActions.pageBacklinksAction(
      jsonEvent("backlinks", {}, { params: {} })
    )
    assert.deepEqual(backlinksFallback.res, [{ slug: "linker", title: "Linker" }])
    assert.deepEqual(calls[1].params, { site_id: SITE_ID, page: "" })

    const tree = await relationActions.pageChildrenTreeAction(
      jsonEvent("childrenTree", {}, { params: { slug: "fixture" } })
    )
    assert.deepEqual(tree.res, {
      root_page_id: 42,
      root_slug: "main",
      root_title: "Main",
      children: [],
      rendered_html: ""
    })
    assert.deepEqual(calls[2].params, { site_id: SITE_ID, page: "fixture" })

    const treeFallback = await relationActions.pageChildrenTreeAction(
      jsonEvent("childrenTree", {}, { params: {} })
    )
    assert.deepEqual(treeFallback.res, tree.res)
    assert.deepEqual(calls[3].params, { site_id: SITE_ID, page: "" })

    calls = []
    setRpc(rpc(failureResponses("page_backlinks_view")))
    const failedBacklinks = await relationActions.pageBacklinksAction(
      jsonEvent("backlinks", {}, { params: { slug: "fixture" } })
    )
    assert.equal(failedBacklinks.status, 500)

    calls = []
    setRpc(rpc(failureResponses("page_children_tree_view")))
    const failedTree = await relationActions.pageChildrenTreeAction(
      jsonEvent("childrenTree", {}, { params: { slug: "fixture" } })
    )
    assert.equal(failedTree.status, 500)
  })

  test("pageVoteListAction checks files before listing votes and surfaces failures", async () => {
    const votes = [{ user_id: 3, value: 1 }]
    setRpc(
      rpc({
        page_get_files: [],
        vote_list: votes
      })
    )

    const result = await relationActions.pageVoteListAction(
      jsonEvent("voteGet", { siteId: SITE_ID, pageId: 42 })
    )
    assert.deepEqual(result.res, votes)
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["page_get_files", "vote_list"]
    )
    assert.deepEqual(calls[0].params, {
      site_id: SITE_ID,
      page_id: 42,
      deleted: false
    })
    assert.deepEqual(calls[1].params, {
      type: "Page",
      id: 42,
      deleted: false,
      disabled: false,
      start_id: 0,
      limit: 100
    })

    calls = []
    setRpc(rpc(failureResponses("page_get_files")))
    const failed = await relationActions.pageVoteListAction(
      jsonEvent("voteGet", { siteId: SITE_ID, pageId: 42 })
    )
    assert.equal(failed.status, 500)
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["page_get_files"]
    )
  })

  test("pageVoteCurrentAction returns null without an actor and reads the authenticated vote", async () => {
    const anonymous = await relationActions.pageVoteCurrentAction(
      jsonEvent("voteCurrent", { siteId: SITE_ID, pageId: 42 })
    )
    assert.deepEqual(anonymous, { res: null })
    assert.equal(calls.length, 0)

    const currentVote = { user_id: SESSION_USER_ID, value: 1 }
    setRpc(rpc({ vote_get: currentVote }))
    const authenticated = await relationActions.pageVoteCurrentAction(
      jsonEvent(
        "voteCurrent",
        { siteId: SITE_ID, pageId: 42 },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.deepEqual(authenticated.res, currentVote)
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "vote_get"]
    )
    assert.deepEqual(calls[1].params, {
      page_id: 42,
      user_id: SESSION_USER_ID
    })

    calls = []
    setRpc(rpc({ session_get: null }))
    const expired = await relationActions.pageVoteCurrentAction(
      jsonEvent(
        "voteCurrent",
        { siteId: SITE_ID, pageId: 42 },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.deepEqual(expired, { res: null })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get"]
    )

    calls = []
    setRpc(rpc(failureResponses("vote_get")))
    const failed = await relationActions.pageVoteCurrentAction(
      jsonEvent(
        "voteCurrent",
        { siteId: SITE_ID, pageId: 42 },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.equal(failed.status, 500)
  })

  test("pageWatchersAction lists watchers and surfaces failures", async () => {
    const watchers = [{ "user-id": 5, "user-name": "Watcher" }]
    setRpc(rpc({ page_watchers: watchers }))
    const result = await relationActions.pageWatchersAction(
      jsonEvent("watchers", { pageId: 42 })
    )
    assert.deepEqual(result.res, watchers)
    assert.deepEqual(calls[0].params, { site_id: SITE_ID, page_id: 42 })

    calls = []
    setRpc(rpc(failureResponses("page_watchers")))
    const failed = await relationActions.pageWatchersAction(
      jsonEvent("watchers", { pageId: 42 })
    )
    assert.equal(failed.status, 500)
  })

  test("pageVoteCastAction and pageVoteRemoveAction persist votes with session actors", async () => {
    setRpc(
      rpc({
        vote_set: { page_id: 42, value: 1, score: 1 },
        vote_remove: { page_id: 42, value: null, score: 0 }
      })
    )

    const cast = await relationActions.pageVoteCastAction(
      jsonEvent("voteCast", { pageId: 42, value: 1 }, { sessionToken: SESSION_TOKEN })
    )
    assert.deepEqual(cast.res, { page_id: 42, value: 1, score: 1 })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "vote_set"]
    )
    assert.deepEqual(calls[1].params, { page_id: 42, value: 1 })

    const removed = await relationActions.pageVoteRemoveAction(
      jsonEvent("voteCancel", { pageId: 42 }, { sessionToken: SESSION_TOKEN })
    )
    assert.deepEqual(removed.res, { page_id: 42, value: null, score: 0 })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "vote_set", "session_get", "vote_remove"]
    )
    assert.deepEqual(calls[3].params, { page_id: 42 })

    calls = []
    const missingSession = await relationActions.pageVoteCastAction(
      jsonEvent("voteCast", { pageId: 42, value: 1 })
    )
    assert.equal(missingSession.status, 401)
    assert.equal(calls.length, 0)

    const failedRemove = await relationActions.pageVoteRemoveAction(
      jsonEvent("voteCancel", { pageId: 42 })
    )
    assert.equal(failedRemove.status, 401)

    calls = []
    setRpc(rpc(failureResponses("vote_set")))
    const failedCast = await relationActions.pageVoteCastAction(
      jsonEvent("voteCast", { pageId: 42, value: 1 }, { sessionToken: SESSION_TOKEN })
    )
    assert.equal(failedCast.status, 500)
  })

  test("pageScoreAction reads the trusted page score and surfaces failures", async () => {
    setRpc(rpc({ page_get_score: { page_id: 42, score: 7 } }))
    const result = await relationActions.pageScoreAction(jsonEvent("score", {}))
    assert.deepEqual(result.res, { page_id: 42, score: 7 })
    assert.deepEqual(calls[0].params, { site_id: SITE_ID, page: "main" })

    calls = []
    setRpc(rpc(failureResponses("page_get_score")))
    const failed = await relationActions.pageScoreAction(jsonEvent("score", {}))
    assert.equal(failed.status, 500)
  })

  test("wikidotLegacyRateAction and wikidotLegacySetTagsAction derive actor and address", async () => {
    const fingerprint = "0123456789abcdef0123456789abcdef"
    setRpc(
      rpc({
        wikidot_legacy_rate: { page_id: 42, score: 1 },
        wikidot_legacy_set_tags: { revision_id: 100 }
      })
    )
    let addressCalls = 0
    const address = () => {
      addressCalls += 1
      return "203.0.113.7"
    }

    const rate = await relationActions.wikidotLegacyRateAction(
      jsonEvent(
        "legacyRate",
        {
          pageId: 42,
          lastRevisionId: 90,
          actionIndex: 3,
          actionFingerprint: fingerprint
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.deepEqual(rate.res, { page_id: 42, score: 1 })
    assert.deepEqual(calls[1].params, {
      page_id: 42,
      last_revision_id: 90,
      action_index: 3,
      action_fingerprint: fingerprint
    })

    const setTags = await relationActions.wikidotLegacySetTagsAction(
      jsonEvent(
        "legacySetTags",
        {
          pageId: 42,
          lastRevisionId: 90,
          actionIndex: 3,
          actionFingerprint: fingerprint
        },
        { sessionToken: SESSION_TOKEN, getClientAddress: address }
      )
    )
    assert.deepEqual(setTags.res, { revision_id: 100 })
    assert.equal(addressCalls, 1)
    assert.deepEqual(calls[3].params, {
      page_id: 42,
      last_revision_id: 90,
      action_index: 3,
      action_fingerprint: fingerprint,
      user_id: SESSION_USER_ID,
      ip_address: "203.0.113.7"
    })

    calls = []
    const rejectedRate = await relationActions.wikidotLegacyRateAction(
      jsonEvent(
        "legacyRate",
        {
          pageId: 42,
          lastRevisionId: 90,
          actionIndex: -1,
          actionFingerprint: fingerprint
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.equal(rejectedRate.status, 400)
    assert.equal(calls.length, 0)

    setRpc(rpc(failureResponses("wikidot_legacy_rate")))
    const failedRate = await relationActions.wikidotLegacyRateAction(
      jsonEvent(
        "legacyRate",
        {
          pageId: 42,
          lastRevisionId: 90,
          actionIndex: 3,
          actionFingerprint: fingerprint
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.equal(failedRate.status, 500)

    calls = []
    setRpc(rpc(failureResponses("wikidot_legacy_set_tags")))
    const failedTags = await relationActions.wikidotLegacySetTagsAction(
      jsonEvent(
        "legacySetTags",
        {
          pageId: 42,
          lastRevisionId: 90,
          actionIndex: 3,
          actionFingerprint: fingerprint
        },
        { sessionToken: SESSION_TOKEN, getClientAddress: address }
      )
    )
    assert.equal(failedTags.status, 500)
    assert.equal(addressCalls, 2)
  })

  test("pageHistoryAction normalizes, filters, paginates, and includes file revisions", async () => {
    const pageRows = [
      {
        revision_id: 101,
        revision_number: 2,
        revision_type: "regular",
        changes: ["wikitext"],
        created_at: "2026-01-02T00:00:00Z",
        page_id: 42,
        site_id: SITE_ID,
        user_id: SESSION_USER_ID,
        author: null,
        comments: null
      },
      {
        revision_id: 100,
        revision_number: 1,
        revision_type: "create",
        changes: [],
        created_at: "2026-01-01T00:00:00Z",
        page_id: 42,
        site_id: SITE_ID,
        user_id: SESSION_USER_ID,
        author: null,
        comments: null
      }
    ]
    const fileRows = [
      {
        revision_id: 201,
        revision_number: 1,
        revision_type: "create",
        changes: ["files"],
        created_at: "2026-01-01T12:00:00Z",
        page_id: 42,
        site_id: SITE_ID,
        user_id: SESSION_USER_ID,
        author: null,
        comments: "uploaded",
        file_id: 77
      }
    ]
    setRpc(
      rpc({
        page_revision_range: pageRows,
        page_revision_count: {
          revision_count: 2,
          first_revision: 1,
          last_revision: 2
        },
        file_revision_page_history: {
          revision_count: 1,
          revisions: fileRows
        }
      })
    )

    const defaults = await revisionActions.pageHistoryAction(
      jsonEvent("history", { siteId: SITE_ID, pageId: 42 })
    )
    const defaultRes = defaults.res as {
      entries: Record<string, unknown>[]
      total: number
      page: number
      perPage: number
      totalPages: number
    }
    assert.equal(defaultRes.entries.length, 2)
    assert.deepEqual(
      [defaultRes.total, defaultRes.page, defaultRes.perPage, defaultRes.totalPages],
      [2, 1, 20, 1]
    )
    assert.deepEqual(
      {
        history_kind: defaultRes.entries[0].history_kind,
        history_row_id: defaultRes.entries[0].history_row_id,
        timeline_number: defaultRes.entries[0].timeline_number,
        page_revision_number: defaultRes.entries[0].page_revision_number
      },
      {
        history_kind: "page",
        history_row_id: "101",
        timeline_number: 2,
        page_revision_number: 2
      }
    )
    assert.deepEqual(calls[0].params, {
      site_id: SITE_ID,
      page_id: 42,
      revision_number: -1,
      revision_direction: "before",
      limit: 1000
    })

    calls = []
    const filtered = await revisionActions.pageHistoryAction(
      jsonEvent("history", {
        siteId: SITE_ID,
        pageId: 42,
        includeFileRevisions: false,
        types: ["source"],
        page: 1,
        perPage: 1
      })
    )
    const filteredRes = filtered.res as {
      entries: { revision_number: number }[]
      total: number
      page: number
      perPage: number
      totalPages: number
    }
    assert.equal(filteredRes.entries.length, 1)
    assert.equal(filteredRes.entries[0].revision_number, 2)
    assert.deepEqual(
      [filteredRes.total, filteredRes.page, filteredRes.perPage, filteredRes.totalPages],
      [1, 1, 1, 1]
    )

    calls = []
    const excludedFiles = await revisionActions.pageHistoryAction(
      jsonEvent("history", {
        siteId: SITE_ID,
        pageId: 42,
        includeFileRevisions: true,
        types: ["source"]
      })
    )
    assert.equal((excludedFiles.res as { total: number }).total, 1)
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["page_revision_range"]
    )

    calls = []
    const includedFiles = await revisionActions.pageHistoryAction(
      jsonEvent("history", {
        siteId: SITE_ID,
        pageId: 42,
        includeFileRevisions: true,
        types: ["all"]
      })
    )
    const includedRes = includedFiles.res as {
      entries: {
        history_kind: string
        timeline_number: number
        page_revision_number: number | null
      }[]
      total: number
    }
    assert.equal(includedRes.total, 3)
    assert.deepEqual(
      includedRes.entries.map((entry) => entry.history_kind),
      ["page", "file", "page"]
    )
    assert.deepEqual(
      includedRes.entries.map((entry) => entry.timeline_number),
      [2, 1, 0]
    )
    assert.deepEqual(
      includedRes.entries.map((entry) => entry.page_revision_number),
      [2, 1, 1]
    )
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["page_revision_range", "page_revision_count", "file_revision_page_history"]
    )

    calls = []
    setRpc(rpc(failureResponses("page_revision_range")))
    const failed = await revisionActions.pageHistoryAction(
      jsonEvent("history", { siteId: SITE_ID, pageId: 42 })
    )
    assert.equal(failed.status, 500)
  })

  test("pageHistoryAction fills missing history metadata from raw revisions", async () => {
    globalState.__wjCoveragePageHistory = () => [
      {
        revision_id: 103,
        revision_number: 3,
        revision_type: "regular",
        changes: ["wikitext"],
        created_at: "2026-01-03T00:00:00Z"
      },
      {
        revision_id: 104,
        revision_number: 4,
        revision_type: "create",
        history_kind: "file",
        changes: ["files"],
        created_at: "2026-01-04T00:00:00Z"
      }
    ]

    const result = await revisionActions.pageHistoryAction(
      jsonEvent("history", { siteId: SITE_ID, pageId: 42 })
    )
    const res = result.res as {
      entries: Record<string, unknown>[]
      total: number
    }
    assert.equal(res.total, 2)
    assert.deepEqual(
      res.entries.map((entry) => ({
        history_kind: entry.history_kind,
        history_row_id: entry.history_row_id,
        timeline_number: entry.timeline_number,
        page_revision_number: entry.page_revision_number
      })),
      [
        {
          history_kind: "page",
          history_row_id: "103",
          timeline_number: 3,
          page_revision_number: 3
        },
        {
          history_kind: "file",
          history_row_id: "104",
          timeline_number: 4,
          page_revision_number: null
        }
      ]
    )
    assert.equal(calls.length, 0)
  })

  test("pageRevisionAction defaults and forwards revision detail flags", async () => {
    setRpc(
      rpc({
        page_revision_get: { revision_id: 101, revision_number: 2 }
      })
    )

    const defaults = await revisionActions.pageRevisionAction(
      jsonEvent("revision", {
        siteId: SITE_ID,
        pageId: 42,
        revisionNumber: 2
      })
    )
    assert.deepEqual(defaults.res, {
      revision_id: 101,
      revision_number: 2
    })
    assert.deepEqual(calls[0].params, {
      site_id: SITE_ID,
      page_id: 42,
      revision_number: 2,
      details: { compiled_html: true, wikitext: true }
    })

    const explicit = await revisionActions.pageRevisionAction(
      jsonEvent("revision", {
        siteId: SITE_ID,
        pageId: 42,
        revisionNumber: 2,
        compiledHtml: false,
        wikitext: false
      })
    )
    assert.deepEqual(explicit.res, defaults.res)
    assert.deepEqual(calls[1].params, {
      site_id: SITE_ID,
      page_id: 42,
      revision_number: 2,
      details: { compiled_html: false, wikitext: false }
    })

    calls = []
    setRpc(rpc(failureResponses("page_revision_get")))
    const failed = await revisionActions.pageRevisionAction(
      jsonEvent("revision", {
        siteId: SITE_ID,
        pageId: 42,
        revisionNumber: 2
      })
    )
    assert.equal(failed.status, 500)
  })

  test("pageRevisionDiffAction forwards the revision range and surfaces failures", async () => {
    const diff = {
      site_id: SITE_ID,
      page_id: 42,
      from_revision_number: 1,
      to_revision_number: 2,
      lines: []
    }
    setRpc(rpc({ page_revision_diff: diff }))
    const result = await revisionActions.pageRevisionDiffAction(
      jsonEvent("revisionDiff", {
        siteId: SITE_ID,
        pageId: 42,
        fromRevisionNumber: 1,
        toRevisionNumber: 2
      })
    )
    assert.deepEqual(result.res, diff)
    assert.deepEqual(calls[0].params, {
      site_id: SITE_ID,
      page_id: 42,
      from_revision_number: 1,
      to_revision_number: 2
    })

    calls = []
    setRpc(rpc(failureResponses("page_revision_diff")))
    const failed = await revisionActions.pageRevisionDiffAction(
      jsonEvent("revisionDiff", {
        siteId: SITE_ID,
        pageId: 42,
        fromRevisionNumber: 1,
        toRevisionNumber: 2
      })
    )
    assert.equal(failed.status, 500)
  })

  test("pageRevisionEditAction resolves provided, existing, empty, and missing hidden fields", async () => {
    setRpc(
      rpc({
        session_get: installedSession,
        page_revision_get_by_id: { hidden: ["wikitext"] },
        page_revision_edit: { revision_id: 9001 }
      })
    )
    let addressCalls = 0
    const address = () => {
      addressCalls += 1
      return "203.0.113.9"
    }

    const provided = await revisionActions.pageRevisionEditAction(
      jsonEvent(
        "revisionEdit",
        {
          siteId: SITE_ID,
          pageId: 42,
          revisionId: 9001,
          comments: "moderated",
          hidden: ["summary"]
        },
        { sessionToken: SESSION_TOKEN, getClientAddress: address }
      )
    )
    assert.deepEqual(provided.res, { revision_id: 9001 })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "page_revision_edit"]
    )
    assert.deepEqual(calls[1].params, {
      site_id: SITE_ID,
      page_id: 42,
      revision_id: 9001,
      user_id: SESSION_USER_ID,
      ip_address: "203.0.113.9",
      hidden: ["summary"],
      comments: "moderated",
      details: { compiled_html: false, wikitext: false }
    })
    assert.equal(addressCalls, 1)

    calls = []
    const preserved = await revisionActions.pageRevisionEditAction(
      jsonEvent(
        "revisionEdit",
        {
          siteId: SITE_ID,
          pageId: 42,
          revisionId: 9001,
          comments: "moderated"
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.deepEqual(preserved.res, { revision_id: 9001 })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "page_revision_get_by_id", "page_revision_edit"]
    )
    assert.deepEqual(calls[1].params, {
      site_id: SITE_ID,
      revision_id: 9001,
      details: { compiled_html: false, wikitext: false }
    })
    assert.deepEqual((calls[2].params as { hidden: string[] }).hidden, ["wikitext"])

    calls = []
    setRpc(
      rpc({
        page_revision_get_by_id: {},
        page_revision_edit: { revision_id: 9001 }
      })
    )
    const emptyExisting = await revisionActions.pageRevisionEditAction(
      jsonEvent(
        "revisionEdit",
        {
          siteId: SITE_ID,
          pageId: 42,
          revisionId: 9001,
          comments: "moderated"
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.deepEqual(emptyExisting.res, { revision_id: 9001 })
    assert.deepEqual((calls[2].params as { hidden: string[] }).hidden, [])

    calls = []
    setRpc(
      rpc({
        page_revision_get_by_id: null,
        page_revision_edit: { revision_id: 9001 }
      })
    )
    const missingExisting = await revisionActions.pageRevisionEditAction(
      jsonEvent(
        "revisionEdit",
        {
          siteId: SITE_ID,
          pageId: 42,
          revisionId: 9001,
          comments: "moderated"
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.deepEqual(missingExisting.res, { revision_id: 9001 })
    assert.deepEqual((calls[2].params as { hidden: string[] }).hidden, [])

    calls = []
    setRpc(rpc(failureResponses("page_revision_get_by_id")))
    const failed = await revisionActions.pageRevisionEditAction(
      jsonEvent(
        "revisionEdit",
        {
          siteId: SITE_ID,
          pageId: 42,
          revisionId: 9001,
          comments: "moderated"
        },
        { sessionToken: SESSION_TOKEN }
      )
    )
    assert.equal(failed.status, 500)
  })

  test("pageRollbackAction forwards route slug and optional comments", async () => {
    setRpc(
      rpc({
        page_rollback: { revision_id: 102, revision_number: 3 }
      })
    )
    let addressCalls = 0
    const address = () => {
      addressCalls += 1
      return "203.0.113.11"
    }

    const withValues = await revisionActions.pageRollbackAction(
      jsonEvent(
        "rollback",
        {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 101,
          revisionNumber: 2,
          comments: "rollback reason"
        },
        {
          sessionToken: SESSION_TOKEN,
          params: { slug: "fixture" },
          getClientAddress: address
        }
      )
    )
    assert.deepEqual(withValues.res, { revision_id: 102, revision_number: 3 })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "page_rollback"]
    )
    assert.deepEqual(calls[1].params, {
      site_id: SITE_ID,
      page: 42,
      user_id: SESSION_USER_ID,
      ip_address: "203.0.113.11",
      last_revision_id: 101,
      revision_number: 2,
      revision_comments: "rollback reason"
    })
    assert.equal(addressCalls, 1)

    calls = []
    const fallback = await revisionActions.pageRollbackAction(
      jsonEvent(
        "rollback",
        {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 101,
          revisionNumber: 2
        },
        { sessionToken: SESSION_TOKEN, params: {} }
      )
    )
    assert.deepEqual(fallback.res, {
      revision_id: 102,
      revision_number: 3
    })
    assert.deepEqual(
      (calls[1].params as { revision_comments: string }).revision_comments,
      ""
    )

    calls = []
    setRpc(rpc(failureResponses("page_rollback")))
    const failed = await revisionActions.pageRollbackAction(
      jsonEvent(
        "rollback",
        {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 101,
          revisionNumber: 2
        },
        { sessionToken: SESSION_TOKEN, params: { slug: "fixture" } }
      )
    )
    assert.equal(failed.status, 500)
  })

  test("pageDeletedGetAction reads deleted pages for the trusted context", async () => {
    const deleted = [
      {
        page_id: 42,
        site_id: SITE_ID,
        slug: "main",
        title: "Main"
      }
    ]
    setRpc(rpc({ page_get_deleted: deleted }))
    const result = await revisionActions.pageDeletedGetAction(
      jsonEvent("deletedGet", {}, { sessionToken: SESSION_TOKEN })
    )
    assert.deepEqual(result.res, deleted)
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "page_get_deleted"]
    )
    assert.deepEqual(calls[1].params, { site_id: SITE_ID, slug: "main" })

    calls = []
    const unauthenticated = await revisionActions.pageDeletedGetAction(
      jsonEvent("deletedGet", {})
    )
    assert.equal(unauthenticated.status, 401)
    assert.equal(calls.length, 0)

    calls = []
    setRpc(rpc(failureResponses("page_get_deleted")))
    const failed = await revisionActions.pageDeletedGetAction(
      jsonEvent("deletedGet", {}, { sessionToken: SESSION_TOKEN })
    )
    assert.equal(failed.status, 500)
  })

  test("pageRestoreAction validates restore forms and restores pages", async () => {
    setRpc(
      rpc({
        page_restore: {
          slug: "main",
          revision_id: 99,
          revision_number: 10,
          parser_errors: []
        }
      })
    )
    let addressCalls = 0
    const address = () => {
      addressCalls += 1
      return "203.0.113.13"
    }

    const invalid = await revisionActions.pageRestoreAction(
      formEvent(
        "restore",
        { siteId: SITE_ID, pageId: 42, comments: "restore it" },
        { sessionToken: SESSION_TOKEN, getClientAddress: address }
      )
    )
    assert.equal(invalid.status, 400)
    assert.equal(addressCalls, 0)
    assert.equal(calls.length, 0)

    const restored = await revisionActions.pageRestoreAction(
      formEvent(
        "restore",
        {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 98,
          comments: "restore it"
        },
        { sessionToken: SESSION_TOKEN, getClientAddress: address }
      )
    )
    assert.equal(restored.form?.valid, true)
    assert.deepEqual(restored.res, {
      slug: "main",
      revision_id: 99,
      revision_number: 10,
      parser_errors: []
    })
    assert.equal(addressCalls, 1)
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "page_restore"]
    )
    assert.deepEqual(calls[1].params, {
      site_id: SITE_ID,
      page_id: 42,
      user_id: SESSION_USER_ID,
      ip_address: "203.0.113.13",
      revision_comments: "restore it"
    })

    calls = []
    setRpc(rpc(failureResponses("page_restore")))
    const failed = await revisionActions.pageRestoreAction(
      formEvent(
        "restore",
        {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 98,
          comments: "restore it"
        },
        { sessionToken: SESSION_TOKEN, getClientAddress: address }
      )
    )
    assert.equal(failed.status, 500)
    assert.equal(failed.data?.message, "page_restore failed")
    assert.equal(failed.data?.form !== undefined, true)
    assert.equal(addressCalls, 2)
  })
})
