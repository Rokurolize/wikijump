import assert from "node:assert/strict"
import { after, afterEach, before, beforeEach, describe, test } from "node:test"
import { registerHooks } from "node:module"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

class FakeElement extends EventTarget {
  readonly tagName: string

  readonly focusCalls: FocusOptions[] = []

  connected = true

  private readonly attributes = new Map<string, string>()

  constructor(tagName = "div") {
    super()
    this.tagName = tagName.toUpperCase()
  }

  get isConnected() {
    return this.connected
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, value)
  }

  hasAttribute(name: string) {
    return this.attributes.has(name)
  }

  focus(options?: FocusOptions) {
    this.focusCalls.push(options ?? {})
    fakeDocument.activeElement = this
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    void selector
    return null
  }
}

class FakeDialog extends FakeElement {
  target: FakeElement | null = null

  override querySelector<T extends FakeElement = FakeElement>(
    selector: string
  ): T | null {
    void selector
    return this.target as T | null
  }
}

class FakeDocument {
  readonly body = new FakeElement("body")

  activeElement: FakeElement | object = this.body

  pageContent: FakeElement | null = null

  editorContent: FakeElement | null = null

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    if (selector === ".wikitext-editor .cm-content") return this.editorContent as T | null
    if (selector === "#page-content, main") return this.pageContent as T | null
    return null
  }
}

const fakeDocument = new FakeDocument()

describe("editor focus, sitemap, status, and site changes feed contracts", () => {
  const moduleHooks = registerNodeTestModuleHooks()
  const dataModule = (source: string) =>
    `data:text/javascript,${encodeURIComponent(source)}`
  const deepwellStubUrl = dataModule(
    "export const client = { request: (...args) => globalThis.__editorFocusDeepwell(...args) }"
  )
  const pageStubUrl = dataModule(
    "export const wikidotSiteChangesFeed = (...args) => globalThis.__editorFocusFeed(...args)"
  )
  const stubHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier === "$lib/server/deepwell") {
        return { url: deepwellStubUrl, shortCircuit: true }
      }
      if (specifier === "$lib/server/deepwell/page") {
        return { url: pageStubUrl, shortCircuit: true }
      }
      return nextResolve(specifier, context)
    }
  })
  let focusDialog: typeof import("../src/lib/util/editor-focus.ts").focusDialog
  let focusAfterNavigation: typeof import("../src/lib/util/editor-focus.ts").focusAfterNavigation
  let wikidotSitemap: typeof import("../src/lib/server/deepwell/wikidot-sitemap.ts").wikidotSitemap
  let loadStatus: typeof import("../src/routes/(app)/status/+page.server.ts").load
  let getSiteChangesFeed: typeof import("../src/routes/(app)/feed/site-changes.xml/+server.ts").GET
  let client: typeof import("../src/lib/server/deepwell/index.ts").client
  let originalClientRequest: typeof import("../src/lib/server/deepwell/index.ts").client.request
  let originalDeepwellHandler: unknown
  let originalFeedHandler: unknown
  let originalGlobals: {
    HTMLElement: unknown
    document: unknown
    requestAnimationFrame: unknown
  }

  before(async () => {
    const editorFocus = await import("../src/lib/util/editor-focus.ts")
    const sitemapPath = "../src/lib/server/deepwell/wikidot-sitemap.ts?editor-focus"
    const feedPath = "../src/routes/(app)/feed/site-changes.xml/+server.ts?editor-focus"
    const sitemap = await import(sitemapPath)
    const statusRoute = await import("../src/routes/(app)/status/+page.server.ts")
    const feedRoute = await import(feedPath)
    ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
    focusDialog = editorFocus.focusDialog
    focusAfterNavigation = editorFocus.focusAfterNavigation
    wikidotSitemap = sitemap.wikidotSitemap
    loadStatus = statusRoute.load
    getSiteChangesFeed = feedRoute.GET
    originalDeepwellHandler = (globalThis as Record<string, unknown>)
      .__editorFocusDeepwell
    originalFeedHandler = (globalThis as Record<string, unknown>).__editorFocusFeed
    originalClientRequest = client.request.bind(client)
    originalGlobals = {
      HTMLElement: (globalThis as Record<string, unknown>).HTMLElement,
      document: (globalThis as Record<string, unknown>).document,
      requestAnimationFrame: (globalThis as Record<string, unknown>).requestAnimationFrame
    }
  })

  beforeEach(() => {
    Object.defineProperties(globalThis, {
      HTMLElement: { configurable: true, writable: true, value: FakeElement },
      document: { configurable: true, writable: true, value: fakeDocument },
      requestAnimationFrame: {
        configurable: true,
        writable: true,
        value: (callback: FrameRequestCallback) => {
          callback(0)
          return 1
        }
      }
    })
    fakeDocument.activeElement = fakeDocument.body
    fakeDocument.editorContent = null
    fakeDocument.pageContent = null
    ;(globalThis as Record<string, unknown>).__editorFocusDeepwell = undefined
    ;(globalThis as Record<string, unknown>).__editorFocusFeed = undefined
  })

  afterEach(() => {
    const globals = globalThis as Record<string, unknown>
    for (const [name, value] of Object.entries(originalGlobals)) {
      if (value === undefined) delete globals[name]
      else {
        Object.defineProperty(globalThis, name, {
          configurable: true,
          writable: true,
          value
        })
      }
    }
    if (originalDeepwellHandler === undefined) {
      delete globals.__editorFocusDeepwell
    } else {
      globals.__editorFocusDeepwell = originalDeepwellHandler
    }
    if (originalFeedHandler === undefined) {
      delete globals.__editorFocusFeed
    } else {
      globals.__editorFocusFeed = originalFeedHandler
    }
    client.request = originalClientRequest
  })

  after(() => {
    stubHooks.deregister()
    client.request = originalClientRequest
    moduleHooks.deregister()
  })

  test("focusDialog focuses the first control and restores the connected previous focus", async () => {
    const previous = new FakeElement("input")
    const target = new FakeElement("button")
    fakeDocument.activeElement = previous
    const dialog = new FakeDialog()
    dialog.target = target

    const restore = focusDialog(dialog as unknown as HTMLElement)
    await new Promise<void>((resolve) => setImmediate(resolve))

    assert.deepEqual(target.focusCalls, [{}])
    assert.strictEqual(fakeDocument.activeElement, target)
    restore()
    assert.strictEqual(fakeDocument.activeElement, previous)
    assert.deepEqual(previous.focusCalls, [{}])
  })

  test("focusDialog falls back to the editor content and ignores disconnected or missing targets", async () => {
    const editorContent = new FakeElement("div")
    fakeDocument.editorContent = editorContent
    fakeDocument.activeElement = fakeDocument.body
    const dialog = new FakeDialog()

    const restore = focusDialog(dialog as unknown as HTMLElement)
    await new Promise<void>((resolve) => setImmediate(resolve))

    assert.strictEqual(fakeDocument.activeElement, fakeDocument.body)
    editorContent.connected = false
    restore()
    assert.strictEqual(fakeDocument.activeElement, fakeDocument.body)
  })

  test("focusDialog uses the editor fallback for a non-HTMLElement active element", () => {
    const editorContent = new FakeElement("div")
    fakeDocument.editorContent = editorContent
    const nonHTMLElement = {}
    fakeDocument.activeElement = nonHTMLElement
    const restore = focusDialog(new FakeDialog() as unknown as HTMLElement)
    editorContent.connected = false
    restore()
    assert.strictEqual(fakeDocument.activeElement, nonHTMLElement)
  })

  test("focusAfterNavigation focuses page content, adds a tab stop, and prevents scrolling", async () => {
    const pageContent = new FakeElement("main")
    fakeDocument.pageContent = pageContent

    await focusAfterNavigation()

    assert.equal(pageContent.hasAttribute("tabindex"), true)
    assert.deepEqual(pageContent.focusCalls, [{ preventScroll: true }])
  })

  test("focusAfterNavigation preserves an existing tab stop and accepts the main fallback", async () => {
    const main = new FakeElement("main")
    main.setAttribute("tabindex", "0")
    fakeDocument.pageContent = main

    await focusAfterNavigation()

    assert.equal(main.hasAttribute("tabindex"), true)
    assert.deepEqual(main.focusCalls, [{ preventScroll: true }])
  })

  test("focusAfterNavigation retries exactly eight animation frames when no target appears", async () => {
    let frames = 0
    ;(globalThis as Record<string, unknown>).requestAnimationFrame = (
      callback: FrameRequestCallback
    ) => {
      frames += 1
      callback(0)
      return frames
    }

    await focusAfterNavigation()

    assert.equal(frames, 8)
  })

  test("wikidotSitemap forwards the RPC method, payload, and explicit context", async () => {
    const calls: unknown[][] = []
    const handler = async (...args: unknown[]) => {
      calls.push(args)
      return {
        entries: [{ slug: "start", last_modified: "2027-01-01T00:00:00Z" }],
        shard_count: 1
      }
    }
    ;(globalThis as Record<string, unknown>).__editorFocusDeepwell = handler
    client.request = handler as typeof client.request
    const context = { siteId: 17, sessionToken: "session" }

    const result = await wikidotSitemap(17, 3, context)

    assert.deepEqual(result, {
      entries: [{ slug: "start", last_modified: "2027-01-01T00:00:00Z" }],
      shard_count: 1
    })
    assert.deepEqual(calls, [["wikidot_sitemap", { site_id: 17, shard: 3 }, context]])
  })

  test("wikidotSitemap supplies an empty request context by default and preserves null", async () => {
    const calls: unknown[][] = []
    const handler = async (...args: unknown[]) => {
      calls.push(args)
      return null
    }
    ;(globalThis as Record<string, unknown>).__editorFocusDeepwell = handler
    client.request = handler as typeof client.request

    assert.equal(await wikidotSitemap(23, 0), null)
    assert.deepEqual(calls, [["wikidot_sitemap", { site_id: 23, shard: 0 }, {}]])
  })

  test("status route returns its fixed component snapshot with operational aggregate", () => {
    const result = loadStatus({} as Parameters<typeof loadStatus>[0]) as unknown as {
      snapshot: {
        overallStatus: string
        overallUptimePercent: number
        generatedAt: string
        components: { component: string; status: string; sampleCount: number }[]
      }
    }

    assert.equal(result.snapshot.overallStatus, "operational")
    assert.equal(result.snapshot.overallUptimePercent, 99.965)
    assert.match(result.snapshot.generatedAt, /^\d{4}-\d{2}-\d{2}T/u)
    assert.deepEqual(
      result.snapshot.components.map(({ component, status, sampleCount }) => ({
        component,
        status,
        sampleCount
      })),
      [
        { component: "framerail-web", status: "operational", sampleCount: 1440 },
        { component: "deepwell-rpc", status: "operational", sampleCount: 1440 }
      ]
    )
  })

  test("site changes feed returns XML with the configured headers and session context", async () => {
    const calls: { siteId: number; context: unknown }[] = []
    const handler = async (siteId: number, context: unknown) => {
      calls.push({ siteId, context })
      return {
        site_name: "Route site",
        items: [
          {
            revision_id: 19,
            revision_number: 4,
            is_new_page: false,
            is_file: false,
            created_at: "2026-12-31T23:00:00Z",
            slug: "news:item",
            title: "News item",
            change_type: "source",
            user_id: 7,
            user_name: "Author",
            body_html: "<p>Body</p>"
          }
        ]
      }
    }
    ;(globalThis as Record<string, unknown>).__editorFocusFeed = handler
    client.request = (async (_method, params, context) =>
      handler((params as { site_id: number }).site_id, context)) as typeof client.request

    const request = new Request(
      "https://scp-wiki.wikijump.localhost/feed/site-changes.xml",
      { headers: { "X-Wikijump-Site-Id": "17", "X-Wikijump-Site-Slug": "scp-wiki" } }
    )
    const response = await getSiteChangesFeed({
      request,
      cookies: {
        get: (name: string) => (name === "wikijump_token" ? "token" : undefined)
      }
    } as unknown as Parameters<typeof getSiteChangesFeed>[0])

    assert.equal(response.status, 200)
    assert.equal(response.headers.get("content-type"), "text/xml;charset=utf-8")
    assert.equal(response.headers.get("cache-control"), "no-cache, must-revalidate")
    assert.equal(response.headers.get("expires"), "Mon, 26 Jul 1997 05:00:00 GMT")
    assert.match(
      await response.text(),
      /<title>Recent page changes from site "Route site"/u
    )
    assert.deepEqual(calls, [
      { siteId: 17, context: { siteId: 17, sessionToken: "token" } }
    ])
  })

  test("site changes feed returns 404 when Deepwell has no feed output", async () => {
    const calls: { siteId: number; context: unknown }[] = []
    const handler = async (siteId: number, context: unknown) => {
      calls.push({ siteId, context })
      return null
    }
    ;(globalThis as Record<string, unknown>).__editorFocusFeed = handler
    client.request = (async (_method, params, context) =>
      handler((params as { site_id: number }).site_id, context)) as typeof client.request

    const response = await getSiteChangesFeed({
      request: new Request("http://example.test/feed/site-changes.xml", {
        headers: { "X-Wikijump-Site-Id": "23", "X-Wikijump-Site-Slug": "other" }
      }),
      cookies: { get: () => undefined }
    } as unknown as Parameters<typeof getSiteChangesFeed>[0])

    assert.equal(response.status, 404)
    assert.equal(await response.text(), "Not found")
    assert.deepEqual(calls, [
      { siteId: 23, context: { siteId: 23, sessionToken: undefined } }
    ])
  })
})
