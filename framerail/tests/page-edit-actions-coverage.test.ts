import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, afterEach, before, beforeEach, describe, test } from "node:test"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

const SITE_ID = 17
const SESSION_TOKEN = "coverage-session"

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`
const superformsModuleUrl = new URL(
  "../node_modules/sveltekit-superforms/dist/superValidate.js",
  import.meta.url
).href
const valibotAdapterUrl = new URL(
  "../node_modules/sveltekit-superforms/dist/adapters/valibot.js",
  import.meta.url
).href
const superformsUrl = dataModule(`export * from ${JSON.stringify(superformsModuleUrl)}`)
const adaptersUrl = dataModule(`export * from ${JSON.stringify(valibotAdapterUrl)}`)

type RpcCall = {
  method: string
  params: JSONRPCParams
  context: unknown
}

const moduleHooks = registerPageActionModuleHooks()
const overrideHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "sveltekit-superforms") {
      return { url: superformsUrl, shortCircuit: true }
    }
    if (specifier === "sveltekit-superforms/adapters") {
      return { url: adaptersUrl, shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})

const { client } = await import("../src/lib/server/deepwell/index.ts")
const actions =
  (await import("../src/lib/server/load/page/page-edit-actions.ts")) as unknown as SsrModuleExport

let originalClientRequest: typeof client.request
let rpcCalls: RpcCall[] = []
let savedFramerailEnv: string | undefined

const sessionData = () => ({
  session_token: SESSION_TOKEN,
  user_id: 91,
  created_at: "2026-08-10T00:00:00Z",
  expires_at: "2026-08-11T00:00:00Z",
  ip_address: "192.0.2.91",
  user_agent: "page edit actions coverage test",
  restricted: false
})

const foundPage = {
  type: "found",
  data: {
    page: { page_id: 42, latest_revision_id: 9, slug: "fixture" },
    page_revision: { revision_id: 9 }
  }
}

const superformJson = (fields: Record<string, string | number>) => {
  const keys = Object.keys(fields)
  const template: Record<string, number> = {}
  keys.forEach((key, index) => {
    template[key] = index + 1
  })
  return JSON.stringify([template, ...keys.map((key) => fields[key])])
}

describe("page edit actions coverage", () => {
  before(() => {
    originalClientRequest = client.request.bind(client)
  })

  after(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    overrideHooks.deregister()
    moduleHooks.deregister()
  })

  beforeEach(() => {
    rpcCalls = []
    savedFramerailEnv = process.env.FRAMERAIL_ENV
  })

  afterEach(() => {
    if (client) client.request = originalClientRequest
    if (savedFramerailEnv === undefined) {
      delete process.env.FRAMERAIL_ENV
    } else {
      process.env.FRAMERAIL_ENV = savedFramerailEnv
    }
  })

  const installRpc = (
    handler: (method: string, params: JSONRPCParams, context: unknown) => unknown
  ) => {
    rpcCalls = []
    client.request = async (method, params, context) => {
      rpcCalls.push({ method, params, context })
      return await handler(method, params, context)
    }
  }

  const callParams = (call: RpcCall) => call.params as Record<string, unknown>

  const lastCall = (method: string) => {
    const matching = rpcCalls.filter((call) => call.method === method)
    assert.ok(matching.length > 0, `expected ${method} RPC`)
    return matching[matching.length - 1]
  }

  type EventOptions = {
    action?: string
    siteId?: number
    siteSlug?: string
    sessionToken?: string | null
    page?: string
    params?: Record<string, string>
    requestContext?: unknown
    clientAddress?: string | null
  }

  const makeEvent = ({
    request,
    siteId = SITE_ID,
    sessionToken = SESSION_TOKEN,
    page = "fixture",
    params = { slug: "fixture" },
    requestContext,
    clientAddress = "192.0.2.91"
  }: EventOptions & {
    request: { formData: () => Promise<FormData>; headers: Headers }
  }) => {
    const context =
      requestContext !== undefined
        ? requestContext
        : {
            siteId,
            page,
            ...(sessionToken === null ? {} : { sessionToken })
          }
    return {
      request,
      getClientAddress: () => clientAddress ?? undefined,
      params,
      cookies: { get: () => sessionToken ?? undefined },
      locals: context === null ? {} : { requestContext: context }
    }
  }

  const jsonEvent = ({
    action = "action",
    siteId = SITE_ID,
    siteSlug = "test",
    rawBody,
    body = {},
    ...eventOptions
  }: EventOptions & { body?: unknown; rawBody?: string } = {}) => {
    const request = new Request(`https://wikijump.test/fixture?/${action}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "X-Wikijump-Site-Id": String(siteId),
        "X-Wikijump-Site-Slug": siteSlug
      },
      body: rawBody ?? JSON.stringify(body)
    })
    return makeEvent({ request, siteId, ...eventOptions })
  }

  const formEvent = ({
    action = "edit",
    fields = {},
    siteId = SITE_ID,
    siteSlug = "test",
    ...eventOptions
  }: EventOptions & { fields?: Record<string, string> } = {}) => {
    const formData = new FormData()
    for (const [key, value] of Object.entries(fields)) {
      formData.set(key, value)
    }
    const request = new Request(`https://wikijump.test/fixture?/${action}`, {
      method: "POST",
      headers: {
        "X-Wikijump-Site-Id": String(siteId),
        "X-Wikijump-Site-Slug": siteSlug
      },
      body: formData
    })
    return makeEvent({ request, siteId, ...eventOptions })
  }

  const urlencodedEvent = ({
    action = "action",
    fields = {},
    siteId = SITE_ID,
    siteSlug = "test",
    ...eventOptions
  }: EventOptions & { fields?: Record<string, string> } = {}) => {
    const request = new Request(`https://wikijump.test/fixture?/${action}`, {
      method: "POST",
      headers: {
        "content-type": "application/x-www-form-urlencoded",
        "X-Wikijump-Site-Id": String(siteId),
        "X-Wikijump-Site-Slug": siteSlug
      },
      body: new URLSearchParams(fields).toString()
    })
    return makeEvent({ request, siteId, ...eventOptions })
  }

  const fakeFormRequest = (formData: FormData) => ({
    headers: new Headers({
      "X-Wikijump-Site-Id": String(SITE_ID),
      "X-Wikijump-Site-Slug": "test"
    }),
    formData: async () => formData
  })

  const baseEditFields = (overrides: Record<string, string> = {}) => ({
    siteId: String(SITE_ID),
    pageId: "42",
    lastRevisionId: "9",
    title: "Fixture title",
    altTitle: "Fixture alternate title",
    wikitext: "Fixture source",
    tags: "alpha  beta ",
    comments: "Fixture comment",
    ...overrides
  })

  test("permission actions use the routed slug and fallback to an empty page", async () => {
    installRpc((method) => {
      if (method === "page_create_permission") return { can_create: true }
      if (method === "page_edit_permission") return { can_edit: true }
      if (method === "page_move_permission") return { can_move: true }
      if (method === "page_delete_permission") return { can_delete: true }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const createWithSlug = await actions.pageCreatePermissionAction(
      jsonEvent({ action: "createPermission", params: { slug: "new-page" } })
    )
    assert.deepEqual(createWithSlug, { res: { can_create: true } })
    assert.equal(
      (lastCall("page_create_permission").context as Record<string, unknown>).page,
      "new-page"
    )

    const createWithoutSlug = await actions.pageCreatePermissionAction(
      jsonEvent({ action: "createPermission", params: {} })
    )
    assert.deepEqual(createWithoutSlug, { res: { can_create: true } })
    assert.equal(
      (lastCall("page_create_permission").context as Record<string, unknown>).page,
      ""
    )

    assert.deepEqual(
      await actions.pageEditPermissionAction(jsonEvent({ action: "editPermission" })),
      { res: { can_edit: true } }
    )
    assert.deepEqual(
      await actions.pageMovePermissionAction(jsonEvent({ action: "movePermission" })),
      { res: { can_move: true } }
    )
    assert.deepEqual(
      await actions.pageDeletePermissionAction(jsonEvent({ action: "deletePermission" })),
      { res: { can_delete: true } }
    )
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      [
        "page_create_permission",
        "page_create_permission",
        "page_edit_permission",
        "page_move_permission",
        "page_delete_permission"
      ]
    )
  })

  test("permission actions mark local authoring mutations", async () => {
    process.env.FRAMERAIL_ENV = "local"
    installRpc((method) => {
      assert.equal(method, "page_create_permission")
      return { can_create: true }
    })

    const result = await actions.pageCreatePermissionAction(
      jsonEvent({
        action: "createPermission",
        siteId: SITE_ID,
        siteSlug: "scpaiueouiuiuiui",
        sessionToken: null,
        params: {},
        requestContext: { siteId: SITE_ID, page: "fixture" }
      })
    )

    assert.deepEqual(result, { res: { can_create: true } })
    const context = lastCall("page_create_permission").context as Record<string, unknown>
    assert.equal(context.localPageMutationActor, true)
    assert.equal(context.page, "")
  })

  test("permission action RPC failures are mapped to action errors", async () => {
    installRpc(() => {
      throw new Error("permission RPC failed")
    })

    const events = [
      () => actions.pageCreatePermissionAction(jsonEvent()),
      () => actions.pageEditPermissionAction(jsonEvent()),
      () => actions.pageMovePermissionAction(jsonEvent()),
      () => actions.pageDeletePermissionAction(jsonEvent())
    ]
    for (const invoke of events) {
      const result = await invoke()
      assert.equal(result.status, 500)
      assert.equal(result.data.message, "permission RPC failed")
    }
    assert.equal(rpcCalls.length, 4)
  })

  test("deletion decisions require consensus before deciding", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_delete_permission") {
        return { can_delete: false, consensus: { author_count: 2 } }
      }
      if (method === "page_deletion_decide") {
        return { can_delete: true, consensus: { approved: true } }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageDeletionDecisionAction(
      jsonEvent({
        action: "deletionDecision",
        body: {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 9,
          decision: "approve"
        }
      })
    )

    assert.deepEqual(result.res, { can_delete: true, consensus: { approved: true } })
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_delete_permission", "page_deletion_decide"]
    )
    assert.deepEqual(callParams(lastCall("page_deletion_decide")), {
      page_id: 42,
      last_revision_id: 9,
      decision: "approve"
    })
  })

  test("deletion decisions deny requests without consensus data", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_delete_permission") return { consensus: null }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageDeletionDecisionAction(
      jsonEvent({
        action: "deletionDecision",
        body: {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 9,
          decision: "withdraw"
        }
      })
    )

    assert.equal(result.status, 403)
    assert.equal(result.data.message, "Permission denied.")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_delete_permission"]
    )
  })

  test("deletion decisions reject malformed, unauthenticated and cross-site requests", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })

    const malformed = await actions.pageDeletionDecisionAction(
      jsonEvent({ action: "deletionDecision", rawBody: "{" })
    )
    assert.equal(malformed.status, 400)

    const invalidDecision = await actions.pageDeletionDecisionAction(
      jsonEvent({
        action: "deletionDecision",
        body: {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 9,
          decision: "override"
        }
      })
    )
    assert.equal(invalidDecision.status, 400)

    const anonymous = await actions.pageDeletionDecisionAction(
      jsonEvent({
        action: "deletionDecision",
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" },
        body: {
          siteId: SITE_ID,
          pageId: 42,
          lastRevisionId: 9,
          decision: "approve"
        }
      })
    )
    assert.equal(anonymous.status, 401)

    const wrongSite = await actions.pageDeletionDecisionAction(
      jsonEvent({
        action: "deletionDecision",
        body: {
          siteId: SITE_ID + 1,
          pageId: 42,
          lastRevisionId: 9,
          decision: "approve"
        }
      })
    )
    assert.equal(wrongSite.status, 403)
    assert.equal(rpcCalls.length, 0)
  })

  test("preview action returns body and styles with routed slug fallback", async () => {
    installRpc((method, params) => {
      assert.equal(method, "wikidot_page_preview")
      return {
        body: `<p>${String(callParams({ method, params, context: undefined }).title)}</p>`,
        styles: ["preview.css"],
        legacy_actions: [],
        membership_actions: []
      }
    })

    const first = await actions.pagePreviewAction(
      jsonEvent({
        action: "preview",
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" },
        params: { slug: "fixture" },
        body: { siteId: SITE_ID, title: "First", wikitext: "Source" }
      })
    )
    assert.deepEqual(first, {
      res: { body: "<p>First</p>", styles: ["preview.css"] }
    })

    const second = await actions.pagePreviewAction(
      jsonEvent({
        action: "preview",
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" },
        params: {},
        body: { siteId: SITE_ID, title: "Second", wikitext: "Source" }
      })
    )
    assert.deepEqual(second, {
      res: { body: "<p>Second</p>", styles: ["preview.css"] }
    })

    assert.equal((rpcCalls[0].context as Record<string, unknown>).page, "fixture")
    assert.equal((rpcCalls[1].context as Record<string, unknown>).page, "")
    assert.equal(callParams(rpcCalls[0]).syntax_only, false)
  })

  test("preview action rejects invalid payloads and maps backend failures", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })
    const invalid = await actions.pagePreviewAction(
      jsonEvent({
        action: "preview",
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" },
        body: { siteId: SITE_ID, title: "Missing source" }
      })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    installRpc(() => {
      throw new Error("preview failed")
    })
    const failed = await actions.pagePreviewAction(
      jsonEvent({
        action: "preview",
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" },
        body: { siteId: SITE_ID, title: "Title", wikitext: "Source" }
      })
    )
    assert.equal(failed.status, 500)
    assert.equal(failed.data.message, "preview failed")
  })

  test("edit action rejects invalid form payloads before Deepwell", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })
    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ pageId: "not-a-number", layout: "invalid" })
      })
    )
    assert.equal(result.status, 400)
    assert.equal(rpcCalls.length, 0)
  })

  test("edit action submits metadata, layout and filter bypass to page_edit", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") {
        return { revision_id: 10, revision_number: 3, parser_errors: null }
      }
      if (method === "page_redirect_status") return { effective: true }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ layout: "wikidot", bypassFilter: "true" }),
        params: { slug: "fixture" }
      })
    )

    assert.equal(result.res.revision_id, 10)
    assert.equal(result.redirectEffective, true)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_redirect_status"]
    )
    const editParams = callParams(lastCall("page_edit"))
    assert.deepEqual(editParams.tags, ["alpha", "beta"])
    assert.equal(editParams.layout, "wikidot")
    assert.equal(editParams.bypass_filter, true)
    assert.equal(editParams.user_id, 91)
    assert.equal(editParams.page, 42)
    assert.equal(editParams.slug, "fixture")
    assert.deepEqual(callParams(lastCall("page_redirect_status")), {
      site_id: SITE_ID,
      page: "fixture"
    })
  })

  test("edit action uses the result slug and handles false redirect status", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") {
        return { revision_id: 11, revision_number: 4, slug: "assigned-slug" }
      }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ bypassFilter: "false" }),
        params: { slug: "fixture" }
      })
    )

    assert.equal(result.res.slug, "assigned-slug")
    assert.equal(result.redirectEffective, false)
    assert.equal(callParams(lastCall("page_edit")).bypass_filter, false)
    assert.equal(callParams(lastCall("page_redirect_status")).page, "assigned-slug")
  })

  test("edit action uses an empty route slug when params are absent", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") {
        return { revision_id: 12, revision_number: 5, slug: "assigned-again" }
      }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields(),
        params: {}
      })
    )

    assert.equal(result.redirectEffective, false)
    assert.equal(callParams(lastCall("page_edit")).slug, "")
    assert.equal(callParams(lastCall("page_redirect_status")).page, "assigned-again")
  })

  test("edit action tolerates a redirect lookup failure", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return { revision_id: 13 }
      if (method === "page_redirect_status") {
        throw new Error("redirect lookup failed")
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({ fields: baseEditFields(), params: { slug: "fixture" } })
    )

    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_redirect_status"]
    )
  })

  test("edit action returns false redirect for a null edit result without a slug", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return null
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({ fields: baseEditFields(), params: {} })
    )

    assert.equal(result.res, null)
    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit"]
    )
  })

  test("edit action maps missing page edit actors to an authentication error", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields(),
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" }
      })
    )

    assert.equal(result.status, 401)
    assert.equal(result.data.message, "Authentication required.")
    assert.equal(rpcCalls.length, 0)
  })

  test("edit action passes through a missing client address without a lease", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return { revision_id: 14 }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ lockId: "123" }),
        params: { slug: "fixture" },
        clientAddress: null
      })
    )

    assert.equal(result.redirectEffective, false)
    assert.equal(callParams(lastCall("page_edit")).ip_address, undefined)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_redirect_status"]
    )
  })

  test("edit action ignores incomplete lock credentials", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return { revision_id: 15 }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const lockIdOnly = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ lockId: "123" }),
        params: { slug: "fixture" }
      })
    )
    const lockSecretOnly = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ lockSecret: "secret-only" }),
        params: { slug: "fixture" }
      })
    )

    assert.equal(lockIdOnly.redirectEffective, false)
    assert.equal(lockSecretOnly.redirectEffective, false)
    assert.equal(rpcCalls.filter(({ method }) => method === "page_edit").length, 2)
    assert.equal(
      rpcCalls.some(({ method }) => method === "page_draft_remove"),
      false
    )
  })

  test("edit action creates a page, removes its draft and binds its parent", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_create") {
        return { page_id: 73, revision_id: 91, slug: "104", parser_errors: [] }
      }
      if (method === "page_draft_remove") return true
      if (method === "parent_update") return { added: [], removed: [] }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({
          pageId: "0",
          lastRevisionId: "0",
          tags: "",
          parent: "parent-page",
          comments: "create"
        }),
        params: { slug: "requested-page" }
      })
    )

    assert.equal(result.res.slug, "104")
    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      [
        "session_get",
        "page_create",
        "page_draft_remove",
        "parent_update",
        "page_redirect_status"
      ]
    )
    const draftParams = callParams(lastCall("page_draft_remove"))
    assert.equal(draftParams.page_id, undefined)
    assert.equal(draftParams.slug, "requested-page")
    const parentParams = callParams(lastCall("parent_update"))
    assert.equal(parentParams.child, "104")
    assert.deepEqual(parentParams.add, ["parent-page"])
    assert.equal(
      (lastCall("parent_update").context as Record<string, unknown>).page,
      "104"
    )
    assert.deepEqual(callParams(lastCall("page_create")).tags, [])
  })

  test("edit action swallows draft removal failures and skips parent updates", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_create") {
        return { page_id: 74, revision_id: 92, slug: "new-page", parser_errors: [] }
      }
      if (method === "page_draft_remove") {
        throw new Error("draft removal failed")
      }
      if (method === "page_redirect_status") return { effective: true }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({
          pageId: "0",
          lastRevisionId: "0",
          tags: "",
          comments: "create"
        }),
        params: { slug: "requested-page" }
      })
    )

    assert.equal(result.res.slug, "new-page")
    assert.equal(result.redirectEffective, true)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_create", "page_draft_remove", "page_redirect_status"]
    )
  })

  test("edit action rejects page creation without an assigned slug", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_create") {
        return { page_id: 75, revision_id: 93, parser_errors: [] }
      }
      if (method === "page_draft_remove") return true
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({
          pageId: "0",
          lastRevisionId: "0",
          parent: "parent-page",
          comments: "create"
        }),
        params: { slug: "requested-page" }
      })
    )

    assert.equal(result.status, 500)
    assert.equal(result.data.message, "Page creation did not return its assigned slug.")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_create", "page_draft_remove"]
    )
  })

  test("edit action sends lease defaults and removes the page draft", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") {
        return { revision_id: 16, revision_number: 6, lock_recreated: false }
      }
      if (method === "page_draft_remove") return true
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ lockId: "123", lockSecret: "secret" }),
        params: { slug: "fixture" }
      })
    )

    assert.equal(result.res.revision_id, 16)
    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_draft_remove", "page_redirect_status"]
    )
    const editParams = callParams(lastCall("page_edit"))
    assert.deepEqual(editParams.lease, {
      lock_id: 123,
      lock_secret: "secret",
      mode: "page",
      section_index: undefined
    })
    assert.equal(callParams(lastCall("page_draft_remove")).page_id, 42)
  })

  test("edit action sends section lease credentials without removing the draft", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") {
        return { revision_id: 17, revision_number: 7, lock_recreated: false }
      }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({
          lockId: "124",
          lockSecret: "secret-2",
          leaseMode: "section",
          sectionIndex: "3"
        }),
        params: { slug: "fixture" }
      })
    )

    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_redirect_status"]
    )
    assert.deepEqual(callParams(lastCall("page_edit")).lease, {
      lock_id: 124,
      lock_secret: "secret-2",
      mode: "section",
      section_index: 3
    })
  })

  test("edit action recovers the latest revision when a lease save returns null", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return null
      if (method === "page_get") return { revision_id: 55, revision_number: 7 }
      if (method === "page_redirect_status") return { effective: false }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({
          lockId: "125",
          lockSecret: "secret-3",
          leaseMode: "append"
        }),
        params: { slug: "fixture" }
      })
    )

    assert.deepEqual(result.res, {
      revision_id: 55,
      revision_number: 7,
      lock_recreated: false
    })
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_get", "page_redirect_status"]
    )
    assert.equal(callParams(lastCall("page_get")).page, 42)
  })

  test("edit action defaults a recovered lease revision number to zero", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return null
      if (method === "page_get") return { revision_id: 56 }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({
          lockId: "126",
          lockSecret: "secret-4",
          leaseMode: "append"
        }),
        params: {}
      })
    )

    assert.deepEqual(result.res, {
      revision_id: 56,
      revision_number: 0,
      lock_recreated: false
    })
    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_get"]
    )
  })

  test("edit action rejects unavailable or unsafe recovered lease revisions", async () => {
    let pageGetResult: unknown = null
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") return null
      if (method === "page_get") return pageGetResult
      throw new Error(`Unexpected Deepwell method ${method}`)
    })
    const fields = baseEditFields({
      lockId: "127",
      lockSecret: "secret-5",
      leaseMode: "append"
    })

    const missing = await actions.pageEditAction(
      formEvent({ fields, params: { slug: "fixture" } })
    )
    assert.equal(missing.status, 500)
    assert.equal(missing.data.message, "savePage target is unavailable")

    pageGetResult = { revision_id: 1.5 }
    const unsafe = await actions.pageEditAction(
      formEvent({ fields, params: { slug: "fixture" } })
    )
    assert.equal(unsafe.status, 500)
    assert.equal(unsafe.data.message, "savePage target is unavailable")
    assert.equal(rpcCalls.filter(({ method }) => method === "page_get").length, 2)
  })

  test("edit action uses empty lease slug and address with missing route params", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_edit") {
        return { revision_id: 18, revision_number: 8, lock_recreated: false }
      }
      if (method === "page_draft_remove") return true
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const result = await actions.pageEditAction(
      formEvent({
        fields: baseEditFields({ lockId: "128", lockSecret: "secret-6" }),
        params: {},
        clientAddress: null
      })
    )

    assert.equal(result.redirectEffective, false)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_edit", "page_draft_remove"]
    )
    const editParams = callParams(lastCall("page_edit"))
    assert.equal(editParams.page, 42)
    assert.equal(editParams.ip_address, "")
    assert.equal(callParams(lastCall("page_draft_remove")).slug, "")
  })

  test("layout action validates and submits the layout mutation", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_set_layout") return null
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const fields = {
      siteId: String(SITE_ID),
      pageId: "42",
      lastRevisionId: "9",
      layout: "wikidot"
    }
    const result = await actions.pageLayoutAction(
      formEvent({ action: "layout", fields, params: { slug: "fixture" } })
    )

    assert.equal(result.form.valid, true)
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_set_layout"]
    )
    assert.deepEqual(callParams(lastCall("page_set_layout")), {
      site_id: SITE_ID,
      page_id: 42,
      user_id: 91,
      ip_address: "192.0.2.91",
      layout: "wikidot"
    })
  })

  test("layout action rejects invalid input and missing sessions", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })

    const invalid = await actions.pageLayoutAction(
      formEvent({
        action: "layout",
        fields: {
          siteId: String(SITE_ID),
          pageId: "42",
          lastRevisionId: "9",
          layout: "invalid"
        }
      })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    const anonymous = await actions.pageLayoutAction(
      formEvent({
        action: "layout",
        fields: {
          siteId: String(SITE_ID),
          pageId: "42",
          lastRevisionId: "9",
          layout: "wikidot"
        },
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" }
      })
    )
    assert.equal(anonymous.status, 401)
    assert.equal(anonymous.data.message, "Authentication required.")
    assert.equal(rpcCalls.length, 0)
  })

  test("theme action maps every theme type and optional field default", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_set_theme") return null
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const cases: [Record<string, string>, Record<string, unknown>][] = [
      [{ themeType: "built_in" }, { type: "built_in", id: 1 }],
      [
        { themeType: "built_in", builtinId: "5" },
        { type: "built_in", id: 5 }
      ],
      [{ themeType: "external" }, { type: "external", url: "" }],
      [
        { themeType: "external", externalUrl: "https://example.test/theme.css" },
        { type: "external", url: "https://example.test/theme.css" }
      ],
      [{ themeType: "custom" }, { type: "custom", css: "" }],
      [
        { themeType: "custom", customCss: "body{}" },
        { type: "custom", css: "body{}" }
      ],
      [{ themeType: "inherit" }, { type: "inherit" }]
    ]

    for (const [themeFields, expected] of cases) {
      const result = await actions.pageThemeAction(
        formEvent({
          action: "themeSet",
          fields: { siteId: String(SITE_ID), pageId: "42", ...themeFields }
        })
      )
      assert.equal(result.form.valid, true)
      assert.deepEqual(callParams(lastCall("page_set_theme")).theme, expected)
    }
    assert.equal(
      rpcCalls.filter(({ method }) => method === "page_set_theme").length,
      cases.length
    )
  })

  test("theme action rejects invalid input and missing sessions", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })

    const invalid = await actions.pageThemeAction(
      formEvent({
        action: "themeSet",
        fields: { siteId: String(SITE_ID), pageId: "42", themeType: "unknown" }
      })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    const anonymous = await actions.pageThemeAction(
      formEvent({
        action: "themeSet",
        fields: { siteId: String(SITE_ID), pageId: "42", themeType: "inherit" },
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" }
      })
    )
    assert.equal(anonymous.status, 401)
    assert.equal(anonymous.data.message, "Authentication required.")
    assert.equal(rpcCalls.length, 0)
  })

  test("move action handles native moves with and without route slugs", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_view") return foundPage
      if (method === "page_move") {
        return { page_id: 42, revision_id: 10, revision_number: 5, new_slug: "next page" }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const withSlug = await actions.pageMoveAction(
      urlencodedEvent({
        action: "move",
        fields: { "new-slug": "next page", comments: "Renamed & retained" },
        params: { slug: "fixture", extra: "move" }
      })
    )
    assert.equal(withSlug.res.new_slug, "next page")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_view", "page_move"]
    )
    assert.deepEqual(callParams(lastCall("page_view")), {
      site_id: SITE_ID,
      locales: ["en"],
      session_token: SESSION_TOKEN,
      route: { slug: "fixture", extra: "move" }
    })
    assert.deepEqual(callParams(lastCall("page_move")), {
      site_id: SITE_ID,
      page: 42,
      new_slug: "next page",
      user_id: 91,
      ip_address: "192.0.2.91",
      last_revision_id: 9,
      revision_comments: "Renamed & retained"
    })

    const withoutSlug = await actions.pageMoveAction(
      urlencodedEvent({
        action: "move",
        fields: { "new-slug": "next page", comments: "Renamed" },
        params: {}
      })
    )
    assert.equal(withoutSlug.res.new_slug, "next page")
    assert.equal(callParams(lastCall("page_move")).page, 42)
    assert.deepEqual(callParams(lastCall("page_view")).route, {
      slug: undefined,
      extra: undefined
    })
  })

  test("move action rejects invalid native payloads and missing routed pages", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })
    const invalid = await actions.pageMoveAction(
      urlencodedEvent({
        action: "move",
        fields: { "new-slug": "next-page", comments: "invalid", pageId: "999" }
      })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_view") return { type: "missing", data: {} }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })
    const missing = await actions.pageMoveAction(
      urlencodedEvent({
        action: "move",
        fields: { "new-slug": "next page", comments: "Missing page" }
      })
    )
    assert.equal(missing.status, 500)
    assert.equal(missing.data.message, "Page not found.")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_view"]
    )
  })

  test("move action handles enhanced JSON moves with and without route slugs", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_move") {
        return {
          page_id: 42,
          revision_id: 10,
          revision_number: 5,
          new_slug: "enhanced destination"
        }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const formData = new FormData()
    formData.set(
      "__superform_json",
      superformJson({
        siteId: SITE_ID,
        pageId: 42,
        lastRevisionId: 9,
        newSlug: "enhanced destination",
        comments: "Enhanced comments"
      })
    )
    const first = await actions.pageMoveAction(
      makeEvent({
        request: fakeFormRequest(formData),
        params: { slug: "fixture" }
      })
    )
    assert.equal(first.res.new_slug, "enhanced destination")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_move"]
    )
    assert.equal(callParams(lastCall("page_move")).page, 42)

    const second = await actions.pageMoveAction(
      urlencodedEvent({
        action: "move",
        fields: {
          __superform_json: superformJson({
            siteId: SITE_ID,
            pageId: 42,
            lastRevisionId: 9,
            newSlug: "enhanced destination",
            comments: "Enhanced comments"
          })
        },
        params: {}
      })
    )
    assert.equal(second.res.new_slug, "enhanced destination")
    assert.equal(callParams(lastCall("page_move")).page, 42)
  })

  test("move action rejects invalid enhanced payloads and missing sessions", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })

    const invalidForm = new FormData()
    invalidForm.set(
      "__superform_json",
      superformJson({
        siteId: "not-a-number",
        pageId: 42,
        lastRevisionId: 9,
        newSlug: "enhanced destination",
        comments: "Enhanced comments"
      })
    )
    const invalid = await actions.pageMoveAction(
      makeEvent({ request: fakeFormRequest(invalidForm) })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    const formData = new FormData()
    formData.set(
      "__superform_json",
      superformJson({
        siteId: SITE_ID,
        pageId: 42,
        lastRevisionId: 9,
        newSlug: "enhanced destination",
        comments: "Enhanced comments"
      })
    )
    const anonymous = await actions.pageMoveAction(
      makeEvent({
        request: fakeFormRequest(formData),
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" }
      })
    )
    assert.equal(anonymous.status, 401)
    assert.equal(anonymous.data.message, "Authentication required.")
    assert.equal(rpcCalls.length, 0)
  })

  test("delete action handles native moves and deletes with routed pages", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_view") return foundPage
      if (method === "page_move") {
        return { page_id: 42, revision_id: 10, revision_number: 5, new_slug: "next page" }
      }
      if (method === "page_delete_permission") return { can_delete: true }
      if (method === "page_delete") {
        return { page_id: 42, revision_id: 11, revision_number: 6 }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const move = await actions.pageDeleteAction(
      urlencodedEvent({
        action: "delete",
        fields: { option: "move", "new-slug": "next page", comments: "Renamed" },
        params: { slug: "fixture", extra: "delete" }
      })
    )
    assert.equal(move.option, "move")
    assert.equal(move.res.new_slug, "next page")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_view", "page_move"]
    )
    assert.deepEqual(callParams(lastCall("page_view")), {
      site_id: SITE_ID,
      locales: ["en"],
      session_token: SESSION_TOKEN,
      route: { slug: "fixture", extra: "delete" }
    })
    assert.deepEqual(callParams(lastCall("page_move")), {
      site_id: SITE_ID,
      page: 42,
      new_slug: "next page",
      user_id: 91,
      ip_address: "192.0.2.91",
      last_revision_id: 9,
      revision_comments: "Renamed"
    })

    const deleted = await actions.pageDeleteAction(
      urlencodedEvent({
        action: "delete",
        fields: {
          option: "delete",
          comments: "Deleted",
          deletionMessage: "Removing duplicate"
        },
        params: { slug: "fixture" }
      })
    )
    assert.equal(deleted.option, "delete")
    assert.deepEqual(
      rpcCalls.slice(3).map(({ method }) => method),
      ["session_get", "page_view", "page_delete_permission", "page_delete"]
    )
    assert.deepEqual(callParams(lastCall("page_delete")), {
      site_id: SITE_ID,
      page: 42,
      user_id: 91,
      ip_address: "192.0.2.91",
      last_revision_id: 9,
      revision_comments: "Deleted",
      deletion_message: "Removing duplicate"
    })
  })

  test("delete action uses empty route slugs for native requests", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_view") return foundPage
      if (method === "page_move") {
        return { page_id: 42, revision_id: 10, revision_number: 5, new_slug: "next page" }
      }
      if (method === "page_delete_permission") return { can_delete: true }
      if (method === "page_delete") {
        return { page_id: 42, revision_id: 11, revision_number: 6 }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const move = await actions.pageDeleteAction(
      urlencodedEvent({
        action: "delete",
        fields: { option: "move", "new-slug": "next page", comments: "Renamed" },
        params: {}
      })
    )
    assert.equal(move.option, "move")
    assert.equal(callParams(lastCall("page_move")).page, 42)
    assert.deepEqual(callParams(lastCall("page_view")).route, {
      slug: undefined,
      extra: undefined
    })

    const deleted = await actions.pageDeleteAction(
      urlencodedEvent({
        action: "delete",
        fields: { option: "delete", comments: "Deleted" },
        params: {}
      })
    )
    assert.equal(deleted.option, "delete")
    assert.equal(callParams(lastCall("page_delete")).page, 42)
  })

  test("delete action rejects invalid native payloads and missing routed pages", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })
    const invalid = await actions.pageDeleteAction(
      urlencodedEvent({
        action: "delete",
        fields: { option: "move", comments: "Missing new slug" }
      })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_view") return { type: "missing", data: {} }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })
    const missing = await actions.pageDeleteAction(
      urlencodedEvent({
        action: "delete",
        fields: { option: "delete" }
      })
    )
    assert.equal(missing.status, 500)
    assert.equal(missing.data.message, "Page not found.")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_view"]
    )
  })

  test("delete action handles enhanced deletes and moves", async () => {
    installRpc((method) => {
      if (method === "session_get") return sessionData()
      if (method === "page_delete_permission") return { can_delete: true }
      if (method === "page_delete") {
        return { page_id: 42, revision_id: 12, revision_number: 7 }
      }
      if (method === "page_move") {
        return {
          page_id: 42,
          revision_id: 13,
          revision_number: 8,
          new_slug: "enhanced destination"
        }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    })

    const deleteForm = new FormData()
    deleteForm.set(
      "__superform_json",
      superformJson({
        siteId: SITE_ID,
        pageId: 42,
        lastRevisionId: 9,
        option: "delete",
        deletionMessage: "Removing",
        comments: "Enhanced delete"
      })
    )
    const deletedWithSlug = await actions.pageDeleteAction(
      makeEvent({
        request: fakeFormRequest(deleteForm),
        params: { slug: "fixture" }
      })
    )
    assert.equal(deletedWithSlug.option, "delete")
    assert.deepEqual(
      rpcCalls.map(({ method }) => method),
      ["session_get", "page_delete_permission", "page_delete"]
    )
    assert.deepEqual(callParams(lastCall("page_delete")), {
      site_id: SITE_ID,
      page: 42,
      user_id: 91,
      ip_address: "192.0.2.91",
      last_revision_id: 9,
      revision_comments: "Enhanced delete",
      deletion_message: "Removing"
    })

    const deleteWithoutSlug = await actions.pageDeleteAction(
      makeEvent({
        request: fakeFormRequest(deleteForm),
        params: {}
      })
    )
    assert.equal(deleteWithoutSlug.option, "delete")

    const movePayload = superformJson({
      siteId: SITE_ID,
      pageId: 42,
      lastRevisionId: 9,
      option: "move",
      newSlug: "enhanced destination",
      comments: "Enhanced move"
    })
    const moveParams: Record<string, string>[] = [{ slug: "fixture" }, {}]
    for (const params of moveParams) {
      const moved = await actions.pageDeleteAction(
        urlencodedEvent({
          action: "delete",
          fields: { __superform_json: movePayload },
          params
        })
      )
      assert.equal(moved.option, "move")
      assert.equal(moved.res.new_slug, "enhanced destination")
      assert.equal(callParams(lastCall("page_move")).page, 42)
    }
  })

  test("delete action rejects invalid enhanced payloads and missing sessions", async () => {
    installRpc(() => {
      throw new Error("Deepwell must not be called")
    })

    const invalidForm = new FormData()
    invalidForm.set(
      "__superform_json",
      superformJson({
        siteId: "not-a-number",
        pageId: 42,
        lastRevisionId: 9,
        option: "delete",
        comments: "Enhanced delete"
      })
    )
    const invalid = await actions.pageDeleteAction(
      makeEvent({ request: fakeFormRequest(invalidForm) })
    )
    assert.equal(invalid.status, 400)
    assert.equal(rpcCalls.length, 0)

    const deleteForm = new FormData()
    deleteForm.set(
      "__superform_json",
      superformJson({
        siteId: SITE_ID,
        pageId: 42,
        lastRevisionId: 9,
        option: "delete",
        comments: "Enhanced delete"
      })
    )
    const anonymous = await actions.pageDeleteAction(
      makeEvent({
        request: fakeFormRequest(deleteForm),
        sessionToken: null,
        requestContext: { siteId: SITE_ID, page: "fixture" }
      })
    )
    assert.equal(anonymous.status, 401)
    assert.equal(anonymous.data.message, "Authentication required.")
    assert.equal(rpcCalls.length, 0)
  })
})
