import assert from "node:assert/strict"
import { realpathSync } from "node:fs"
import { createRequire, registerHooks } from "node:module"
import { dirname, join } from "node:path"
import { pathToFileURL } from "node:url"
import { after, afterEach, before, beforeEach, describe, it } from "node:test"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

type ChildrenDataModule =
  typeof import("../src/routes/(app)/[slug]/[...extra]/children-data.ts")
type StatusRouteModule =
  typeof import("../src/routes/(native)/[x+2d]/status/+page.server.ts")
type DeepwellModule = typeof import("../src/lib/server/deepwell/index.ts")

interface ErrorPopupStateValue {
  state: boolean
  title?: string | null
  leadIn?: string | null
  message: string | null
  extraMessage?: string | null
  actionLink?: { href: string; label: string } | null
  inlineActionLink?: boolean | null
  closeLabel?: string | null
  data: unknown | null
}

interface StoresModule {
  errorPopupState: {
    current: ErrorPopupStateValue
  }
}

interface KitTransport {
  init_transport: (transport: Record<string, unknown>) => void
  stringify: (value: unknown) => string
}

interface FetchCall {
  input: string
  method: string | undefined
  body: BodyInit | null | undefined
}

const createFetch = (responses: (() => Response | Promise<Response>)[]) => {
  const calls: FetchCall[] = []
  const fetchFn: typeof fetch = async (input, init) => {
    calls.push({
      input: String(input),
      method: init?.method,
      body: init?.body
    })
    const next = responses.shift()
    if (!next) throw new Error("Unexpected fetch call")
    return next()
  }
  return { calls, fetchFn }
}

const sendJson = async (
  childrenData: ChildrenDataModule,
  body: string,
  pageId: number | undefined = 42,
  slug: string | undefined = "root",
  method: "fetchChildren" | "fetchChildrenTree" = "fetchChildren"
) => {
  const { calls, fetchFn } = createFetch([() => new Response(body)])
  const result = await childrenData[method](fetchFn, pageId, slug)
  return { calls, result }
}

const popupBaseline = (): ErrorPopupStateValue => ({
  state: false,
  message: null,
  data: null
})

const fallbackStatus = () => ({
  ok: false,
  postgres: { ok: false, version: null, error: "Deepwell unreachable" },
  redis: {
    ok: false,
    server_name: null,
    redis_version: null,
    valkey_version: null,
    error: "Deepwell unreachable"
  },
  s3: {
    ok: false,
    probe_key: "",
    status_code: null,
    error: "Deepwell unreachable"
  }
})

describe("children data and instance status route", () => {
  const require = createRequire(import.meta.url)
  let childrenData: ChildrenDataModule
  let statusRoute: StatusRouteModule
  let deepwell: DeepwellModule
  let stores: StoresModule
  let transport: KitTransport
  let moduleHooks: { deregister: () => void } | undefined
  let formsHooks: { deregister: () => void } | undefined
  let originalClientRequest: DeepwellModule["client"]["request"]
  let originalPopupState: ErrorPopupStateValue

  const actionText = (type: string, status: number, data?: unknown): string => {
    const payload: { type: string; status: number; data?: string } = { type, status }
    if (data !== undefined) payload.data = transport.stringify(data)
    return JSON.stringify(payload)
  }

  before(async () => {
    const kitRoot = dirname(realpathSync(require.resolve("@sveltejs/kit/package.json")))
    const transportUrl = pathToFileURL(
      join(kitRoot, "src/runtime/app/internal/transport.js")
    ).href
    const formsUrl = pathToFileURL(join(kitRoot, "src/runtime/app/forms/server.js")).href

    formsHooks = registerHooks({
      resolve(specifier, context, nextResolve) {
        if (specifier === "$app/forms") return { url: formsUrl, shortCircuit: true }
        return nextResolve(specifier, context)
      }
    })
    moduleHooks = registerPageActionModuleHooks()

    try {
      const transportModule = (await import(transportUrl)) as unknown as KitTransport
      transport = transportModule
      transport.init_transport({})

      const globalWithState = globalThis as unknown as Record<string, unknown>
      const hadState = Object.hasOwn(globalWithState, "$state")
      const previousState = globalWithState["$state"]
      globalWithState["$state"] = (value: unknown) => value
      try {
        stores =
          (await import("../src/lib/layout/stores.svelte.ts")) as unknown as StoresModule
      } finally {
        if (hadState) globalWithState["$state"] = previousState
        else Reflect.deleteProperty(globalWithState, "$state")
      }

      childrenData =
        (await import("../src/routes/(app)/[slug]/[...extra]/children-data.ts")) as unknown as ChildrenDataModule
      statusRoute =
        (await import("../src/routes/(native)/[x+2d]/status/+page.server.ts")) as unknown as StatusRouteModule
      deepwell =
        (await import("../src/lib/server/deepwell/index.ts")) as unknown as DeepwellModule
    } catch (error) {
      moduleHooks.deregister()
      formsHooks.deregister()
      throw error
    }

    originalClientRequest = deepwell.client.request.bind(deepwell.client)
    originalPopupState = stores.errorPopupState.current
  })

  beforeEach(() => {
    stores.errorPopupState.current = popupBaseline()
  })

  afterEach(() => {
    deepwell.client.request = originalClientRequest
    stores.errorPopupState.current = originalPopupState
  })

  after(() => {
    if (deepwell && originalClientRequest) {
      deepwell.client.request = originalClientRequest
    }
    moduleHooks?.deregister()
    formsHooks?.deregister()
  })

  describe("status route load", () => {
    it("returns the Deepwell instance status when the RPC succeeds", async () => {
      const health = {
        ok: true,
        postgres: { ok: true, version: "17.2", error: null },
        redis: {
          ok: true,
          server_name: "valkey",
          redis_version: "7.2",
          valkey_version: "8.0",
          error: null
        },
        s3: { ok: true, probe_key: "status/probe", status_code: 200, error: null }
      }
      const calls: { method: string; params: unknown }[] = []
      deepwell.client.request = (async (method: string, params: unknown) => {
        calls.push({ method, params })
        return health
      }) as typeof deepwell.client.request

      const result = await statusRoute.load()

      assert.deepEqual(calls, [{ method: "status", params: {} }])
      assert.equal(result.error, null)
      assert.strictEqual(result.health, health)
    })

    it("returns the fallback health and the thrown Error message when status rejects", async () => {
      deepwell.client.request = (async () => {
        throw new Error("Deepwell socket closed")
      }) as typeof deepwell.client.request

      const result = await statusRoute.load()

      assert.equal(result.error, "Deepwell socket closed")
      assert.deepEqual(result.health, fallbackStatus())
    })

    it("returns the generic error message when status rejects with a non-Error value", async () => {
      const rejection: unknown = { message: "not an Error instance" }
      deepwell.client.request = (async () => {
        throw rejection
      }) as typeof deepwell.client.request

      const result = await statusRoute.load()

      assert.equal(result.error, "Failed to query instance status")
      assert.deepEqual(result.health, fallbackStatus())
    })
  })

  describe("fetchChildren", () => {
    it("posts the page identity to childrenGet and returns the flat children array", async () => {
      const children = [
        { page_id: 11, slug: "alpha", title: "Alpha" },
        { page_id: 12, slug: "beta", title: "Beta" }
      ]
      const { calls, result } = await sendJson(
        childrenData,
        actionText("success", 200, { res: children })
      )

      assert.deepEqual(result, children)
      assert.deepEqual(calls, [
        {
          input: "?/childrenGet",
          method: "POST",
          body: JSON.stringify({ pageId: 42, slug: "root" })
        }
      ])
      assert.deepEqual(stores.errorPopupState.current, popupBaseline())
    })

    it("serializes an omitted page identity as an empty request body and accepts an empty list", async () => {
      const { calls, fetchFn } = createFetch([
        () => new Response(actionText("success", 200, { res: [] }))
      ])

      const result = await childrenData.fetchChildren(fetchFn, undefined, undefined)

      assert.deepEqual(result, [])
      assert.equal(calls.length, 1)
      assert.equal(calls[0].body, "{}")
    })

    it("sets the error popup and returns null for an action failure with a message", async () => {
      const detail = { resource: "page", slug: "root" }
      const { result } = await sendJson(
        childrenData,
        actionText("failure", 403, {
          message: "Permission denied",
          code: 3106,
          data: detail
        })
      )

      assert.equal(result, null)
      assert.deepEqual(stores.errorPopupState.current, {
        state: true,
        message: "Permission denied",
        data: detail
      })
    })

    it("returns null and leaves the popup untouched for failures without a message", async () => {
      const bodies = [
        actionText("failure", 500),
        actionText("failure", 500, { code: 500 }),
        actionText("failure", 500, { message: "", data: { hidden: true } })
      ]

      for (const body of bodies) {
        stores.errorPopupState.current = popupBaseline()
        const { calls, result } = await sendJson(childrenData, body)
        assert.equal(result, null)
        assert.equal(calls.length, 1)
        assert.deepEqual(stores.errorPopupState.current, popupBaseline())
      }
    })

    it("returns null and leaves the popup untouched for success results without a res array", async () => {
      const bodies = [
        actionText("success", 204),
        actionText("success", 200, { res: null }),
        actionText("success", 200, { res: { slug: "not-an-array" } })
      ]

      for (const body of bodies) {
        stores.errorPopupState.current = popupBaseline()
        const { result } = await sendJson(childrenData, body)
        assert.equal(result, null)
        assert.deepEqual(stores.errorPopupState.current, popupBaseline())
      }
    })

    it("returns null and leaves the popup untouched for redirect and error results", async () => {
      const bodies = [
        JSON.stringify({ type: "redirect", status: 303, location: "/login" }),
        JSON.stringify({
          type: "error",
          status: 500,
          error: { message: "Internal action error" }
        })
      ]

      for (const body of bodies) {
        stores.errorPopupState.current = popupBaseline()
        const { result } = await sendJson(childrenData, body)
        assert.equal(result, null)
        assert.deepEqual(stores.errorPopupState.current, popupBaseline())
      }
    })

    it("rejects when the action response is not valid JSON", async () => {
      const { fetchFn } = createFetch([() => new Response("{not-json")])

      await assert.rejects(childrenData.fetchChildren(fetchFn, 42, "root"), SyntaxError)
      assert.deepEqual(stores.errorPopupState.current, popupBaseline())
    })

    it("rejects when the fetch transport itself rejects", async () => {
      const { fetchFn } = createFetch([
        async () => {
          throw new Error("network down")
        }
      ])

      await assert.rejects(
        childrenData.fetchChildren(fetchFn, 42, "root"),
        /network down/u
      )
    })
  })

  describe("fetchChildrenTree", () => {
    const flatChildren = [
      { page_id: 21, slug: "left", title: "Left" },
      { page_id: 22, slug: "right", title: "Right" }
    ]
    const flatTree = flatChildren.map((child) => ({ ...child, children: [] }))

    it("posts to childrenTree and returns nested children directly", async () => {
      const tree = [
        {
          page_id: 21,
          slug: "left",
          title: "Left",
          children: [
            {
              page_id: 23,
              slug: "left-child",
              title: "Left Child",
              children: []
            }
          ]
        }
      ]
      const { calls, result } = await sendJson(
        childrenData,
        actionText("success", 200, {
          res: {
            root_page_id: 42,
            root_slug: "root",
            root_title: "Root",
            rendered_html: "<ul></ul>",
            children: tree
          }
        }),
        42,
        "root",
        "fetchChildrenTree"
      )

      assert.deepEqual(result, tree)
      assert.deepEqual(calls, [
        {
          input: "?/childrenTree",
          method: "POST",
          body: JSON.stringify({ pageId: 42, slug: "root" })
        }
      ])
      assert.deepEqual(stores.errorPopupState.current, popupBaseline())
    })

    it("falls back to flat children when the tree payload is missing, malformed, or not an array", async () => {
      const treeBodies = [
        actionText("success", 204),
        actionText("success", 200, { res: null }),
        actionText("success", 200, { res: {} }),
        actionText("success", 200, { res: { children: null } }),
        actionText("success", 200, { res: { children: { slug: "not-an-array" } } }),
        actionText("failure", 500, { message: "Tree unavailable", code: 500 }),
        JSON.stringify({ type: "redirect", status: 303, location: "/login" })
      ]

      for (const treeBody of treeBodies) {
        stores.errorPopupState.current = popupBaseline()
        const { calls, fetchFn } = createFetch([
          () => new Response(treeBody),
          () => new Response(actionText("success", 200, { res: flatChildren }))
        ])

        const result = await childrenData.fetchChildrenTree(fetchFn, 42, "root")

        assert.deepEqual(result, flatTree)
        assert.equal(calls.length, 2)
        assert.equal(calls[0].input, "?/childrenTree")
        assert.equal(calls[1].input, "?/childrenGet")
        assert.equal(calls[1].method, "POST")
        assert.equal(calls[1].body, JSON.stringify({ pageId: 42, slug: "root" }))
        assert.deepEqual(stores.errorPopupState.current, popupBaseline())
      }
    })

    it("falls back to flat children when the tree fetch rejects", async () => {
      const { calls, fetchFn } = createFetch([
        async () => {
          throw new Error("tree transport offline")
        },
        () => new Response(actionText("success", 200, { res: flatChildren }))
      ])

      const result = await childrenData.fetchChildrenTree(fetchFn, 42, "root")

      assert.deepEqual(result, flatTree)
      assert.equal(calls.length, 2)
      assert.equal(calls[0].input, "?/childrenTree")
      assert.equal(calls[1].input, "?/childrenGet")
    })

    it("falls back to flat children when the tree body cannot be deserialized", async () => {
      const { calls, fetchFn } = createFetch([
        () => new Response("{not-json"),
        () => new Response(actionText("success", 200, { res: flatChildren }))
      ])

      const result = await childrenData.fetchChildrenTree(fetchFn, 42, "root")

      assert.deepEqual(result, flatTree)
      assert.equal(calls.length, 2)
      assert.equal(calls[0].input, "?/childrenTree")
      assert.equal(calls[1].input, "?/childrenGet")
    })

    it("returns null when the tree request fails and the flat fallback returns no list", async () => {
      const { calls, fetchFn } = createFetch([
        async () => {
          throw new Error("tree transport offline")
        },
        () => new Response(actionText("success", 200, { res: null }))
      ])

      const result = await childrenData.fetchChildrenTree(fetchFn, 42, "root")

      assert.equal(result, null)
      assert.equal(calls.length, 2)
      assert.deepEqual(stores.errorPopupState.current, popupBaseline())
    })

    it("surfaces a flat-fallback failure through the error popup and returns null", async () => {
      const detail = { slug: "root" }
      const { calls, fetchFn } = createFetch([
        () => new Response(actionText("success", 204)),
        () =>
          new Response(
            actionText("failure", 403, {
              message: "Denied",
              code: 3106,
              data: detail
            })
          )
      ])

      const result = await childrenData.fetchChildrenTree(fetchFn, 42, "root")

      assert.equal(result, null)
      assert.equal(calls.length, 2)
      assert.deepEqual(stores.errorPopupState.current, {
        state: true,
        message: "Denied",
        data: detail
      })
    })

    it("rejects when both the tree request and the flat fallback reject", async () => {
      const { calls, fetchFn } = createFetch([
        async () => {
          throw new Error("tree offline")
        },
        async () => {
          throw new Error("flat offline")
        }
      ])

      await assert.rejects(
        childrenData.fetchChildrenTree(fetchFn, 42, "root"),
        /flat offline/u
      )
      assert.equal(calls.length, 2)
    })
  })
})
