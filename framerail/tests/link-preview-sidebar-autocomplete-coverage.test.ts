import assert from "node:assert/strict"
import { after, afterEach, before, describe, test } from "node:test"

import {
  buildAutocompleteEndpointUrl,
  createAutocompleteController,
  createSiteAutocompleteFetcher,
  filterAndRankSuggestions,
  normalizeAutocompleteQuery,
  type AutocompleteSuggestion
} from "../src/lib/autocomplete.ts"
import {
  SwipeObserver,
  evaluateSidebarSwipe,
  installSidebarGestures
} from "../src/lib/sidebar-gesture.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
let installLinkPreviews: typeof import("../src/lib/link-preview.ts").installLinkPreviews

type Listener = (event: FakeEvent) => void

class FakeEvent {
  type = ""
  target: unknown = null
  relatedTarget: unknown = null
  pointerType = ""
  key = ""
  touches: { clientX: number; clientY: number }[] | undefined = undefined
  changedTouches: { clientX: number; clientY: number }[] | undefined = undefined
}

class FakeNode {
  parentNode: FakeNode | null = null
  childNodes: FakeNode[] = []
  ownerDocument: FakeDocument

  constructor(ownerDocument: FakeDocument) {
    this.ownerDocument = ownerDocument
  }

  appendChild<T extends FakeNode>(node: T): T {
    node.parentNode?.removeChild(node)
    this.childNodes.push(node)
    node.parentNode = this
    return node
  }

  append(...nodes: FakeNode[]): void {
    for (const node of nodes) this.appendChild(node)
  }

  removeChild<T extends FakeNode>(node: T): T {
    const index = this.childNodes.indexOf(node)
    if (index >= 0) this.childNodes.splice(index, 1)
    node.parentNode = null
    return node
  }

  replaceChildren(...nodes: FakeNode[]): void {
    for (const child of this.childNodes) child.parentNode = null
    this.childNodes = []
    for (const node of nodes) this.appendChild(node)
  }

  remove(): void {
    this.parentNode?.removeChild(this)
  }

  get isConnected(): boolean {
    let current: FakeNode | null = this.parentNode
    while (current?.parentNode) current = current.parentNode
    return current instanceof FakeDocument
  }

  contains(node: FakeNode | null): boolean {
    if (!node) return false
    if (node === this) return true
    let current: FakeNode | null = node.parentNode
    while (current) {
      if (current === this) return true
      current = current.parentNode
    }
    return false
  }
}

class FakeClassList {
  private readonly element: FakeElement

  constructor(element: FakeElement) {
    this.element = element
  }

  contains(name: string): boolean {
    return this.element.className.split(/\s+/u).includes(name)
  }
}

class FakeElement extends FakeNode {
  readonly tagName: string
  readonly attributes = new Map<string, string>()
  readonly classList = new FakeClassList(this)
  readonly style: Record<string, string> = {}
  readonly listeners = new Map<string, Listener[]>()
  hidden = false
  textContent = ""
  alt = ""
  src = ""
  loading = ""
  rect = { left: 20, top: 20, bottom: 50, width: 100, height: 30 }

  constructor(ownerDocument: FakeDocument, tagName: string) {
    super(ownerDocument)
    this.tagName = tagName.toUpperCase()
  }

  get className(): string {
    return this.attributes.get("class") ?? ""
  }

  set className(value: string) {
    this.attributes.set("class", value)
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value)
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null
  }

  hasAttribute(name: string): boolean {
    return this.attributes.has(name)
  }

  addEventListener(type: string, listener: Listener): void {
    const current = this.listeners.get(type) ?? []
    current.push(listener)
    this.listeners.set(type, current)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, event: Partial<FakeEvent> = {}): void {
    const dispatched = Object.assign(new FakeEvent(), { type }, event)
    if (event.target === undefined) dispatched.target = this
    for (const listener of [...(this.listeners.get(type) ?? [])]) listener(dispatched)
  }

  getBoundingClientRect(): typeof this.rect {
    return this.rect
  }

  matches(selector: string): boolean {
    return selector.split(",").some((part) => this.matchesSingle(part.trim()))
  }

  private matchesSingle(selector: string): boolean {
    if (!selector) return false
    if (selector === "*") return true
    const tag = /^([a-z][\w-]*)/iu.exec(selector)?.[1]
    if (tag && this.tagName.toLowerCase() !== tag.toLowerCase()) return false
    const id = /#([\w-]+)/u.exec(selector)?.[1]
    if (id && this.getAttribute("id") !== id) return false
    for (const match of selector.matchAll(/\.([\w-]+)/gu)) {
      if (!this.classList.contains(match[1])) return false
    }
    for (const match of selector.matchAll(/\[([\w-]+)(?:=["']?([^\]"']+)["']?)?\]/gu)) {
      if (!this.hasAttribute(match[1])) return false
      if (match[2] !== undefined && this.getAttribute(match[1]) !== match[2]) {
        return false
      }
    }
    return true
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    let current: FakeNode | null = this.parentNode
    while (current instanceof FakeElement) {
      if (current.matches(selector)) return current
      current = current.parentNode
    }
    return null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const result: T[] = []
    const visit = (node: FakeNode) => {
      for (const child of node.childNodes) {
        if (child instanceof FakeElement) {
          if (child.matches(selector)) result.push(child as T)
          visit(child)
        }
      }
    }
    visit(this)
    return result
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
  }
}

class FakeAnchor extends FakeElement {
  constructor(ownerDocument: FakeDocument) {
    super(ownerDocument, "a")
  }

  get href(): string {
    const raw = this.getAttribute("href") ?? ""
    try {
      return new URL(raw, this.ownerDocument.defaultView?.location.href).href
    } catch {
      return raw
    }
  }

  set href(value: string) {
    this.setAttribute("href", value)
  }

  get target(): string {
    return this.getAttribute("target") ?? ""
  }
}

class FakeWindow {
  innerWidth = 800
  innerHeight = 600
  scrollX = 0
  scrollY = 0
  readonly location: { href: string; origin: string }
  readonly fetchCalls: { input: unknown; init: RequestInit | undefined }[] = []
  fetchHandler:
    ((input: RequestInfo | URL, init?: RequestInit) => Promise<Response>) | null = null

  constructor(url: string) {
    const parsed = new URL(url)
    this.location = { href: parsed.href, origin: parsed.origin }
  }

  async fetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
    this.fetchCalls.push({ input, init })
    if (this.fetchHandler) return this.fetchHandler(input, init)
    return { ok: false, status: 404 } as unknown as Response
  }
}

class FakeDocument extends FakeNode {
  readonly defaultView: FakeWindow | null
  readonly body: FakeElement | null
  readonly listeners = new Map<string, Listener[]>()
  divRect = { left: 0, top: 0, bottom: 0, width: 100, height: 30 }

  constructor(
    url = "https://example.test/wiki",
    options: { withWindow?: boolean; withBody?: boolean } = {}
  ) {
    super(undefined as unknown as FakeDocument)
    this.ownerDocument = this
    const withWindow = options.withWindow ?? true
    const withBody = options.withBody ?? true
    this.defaultView = withWindow ? new FakeWindow(url) : null
    this.body = withBody ? new FakeElement(this, "body") : null
    if (this.body) this.appendChild(this.body)
  }

  createElement(tagName: string): FakeElement {
    const element =
      tagName.toLowerCase() === "a"
        ? new FakeAnchor(this)
        : new FakeElement(this, tagName)
    if (tagName.toLowerCase() === "div") {
      element.rect = { ...this.divRect }
    }
    return element
  }

  addEventListener(type: string, listener: Listener): void {
    const current = this.listeners.get(type) ?? []
    current.push(listener)
    this.listeners.set(type, current)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, event: Partial<FakeEvent> = {}): void {
    const dispatched = Object.assign(new FakeEvent(), { type }, event)
    for (const listener of [...(this.listeners.get(type) ?? [])]) listener(dispatched)
  }
}

const savedGlobals = new Map<string, PropertyDescriptor | undefined>()

const setGlobal = (name: string, value: unknown): void => {
  if (!savedGlobals.has(name)) {
    savedGlobals.set(name, Object.getOwnPropertyDescriptor(globalThis, name))
  }
  Object.defineProperty(globalThis, name, {
    configurable: true,
    writable: true,
    value
  })
}

const restoreGlobals = (): void => {
  for (const [name, descriptor] of savedGlobals) {
    if (descriptor) Object.defineProperty(globalThis, name, descriptor)
    else Reflect.deleteProperty(globalThis, name)
  }
  savedGlobals.clear()
}

const installDomGlobals = (document?: FakeDocument): void => {
  setGlobal("Document", FakeDocument)
  setGlobal("Element", FakeElement)
  setGlobal("Node", FakeNode)
  setGlobal("HTMLElement", FakeElement)
  setGlobal("HTMLAnchorElement", FakeAnchor)
  if (document) setGlobal("document", document)
}

const asDocument = (document: FakeDocument): Document => document as unknown as Document
const asHTMLElement = (element: FakeElement): HTMLElement =>
  element as unknown as HTMLElement

const wait = (milliseconds: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, milliseconds))

const makePageContent = (document: FakeDocument): FakeElement => {
  const content = document.createElement("main")
  content.setAttribute("id", "page-content")
  document.body?.appendChild(content)
  return content
}

const makeAnchor = (
  document: FakeDocument,
  parent: FakeElement,
  href: string
): FakeAnchor => {
  const anchor = document.createElement("a") as FakeAnchor
  anchor.setAttribute("href", href)
  parent.appendChild(anchor)
  return anchor
}

const previewSummary = (slug: string, overrides: Record<string, unknown> = {}) => ({
  slug,
  title: slug,
  url: `/${slug}`,
  excerpt: `${slug} excerpt`,
  thumbnail: null,
  ...overrides
})

describe("link-preview, sidebar-gesture, and autocomplete coverage", () => {
  before(async () => {
    installLinkPreviews = (await import("../src/lib/link-preview.ts")).installLinkPreviews
  })
  after(() => hooks.deregister())
  afterEach(() => {
    restoreGlobals()
  })

  describe("link-preview coverage", () => {
    test("handles unavailable context, element roots, and default options", async () => {
      installDomGlobals()
      const noOwnerStop = installLinkPreviews({ ownerDocument: undefined } as never)
      assert.doesNotThrow(() => noOwnerStop())

      const noWindow = new FakeDocument(undefined, { withWindow: false })
      const noWindowStop = installLinkPreviews(asDocument(noWindow))
      noWindowStop()

      const noBody = new FakeDocument(undefined, { withBody: false })
      const noBodyStop = installLinkPreviews(asDocument(noBody))
      noBodyStop()

      const document = new FakeDocument()
      const window = document.defaultView as FakeWindow
      window.fetchHandler = async () =>
        ({
          ok: true,
          json: async () => previewSummary("root")
        }) as unknown as Response
      const content = makePageContent(document)
      const anchor = makeAnchor(document, content, "/root")
      const elementStop = installLinkPreviews(asHTMLElement(content), {
        showDelayMs: 0
      })

      content.dispatch("pointerover", { target: anchor })
      await wait(10)
      assert.equal(window.fetchCalls.length, 1)
      assert.equal(String(window.fetchCalls[0]?.input), "/-/page-preview?slug=root")
      assert.equal(window.fetchCalls[0]?.init?.headers?.toString(), "[object Object]")
      const card = document.body?.querySelector(".wj-link-preview")
      assert.ok(card)
      assert.equal(card.hidden, false)

      installDomGlobals(document)
      const defaultStop = installLinkPreviews()
      assert.doesNotThrow(() => defaultStop())
      elementStop()
    })

    test("renders previews, caches results, and handles pointer and focus transitions", async () => {
      installDomGlobals()
      const document = new FakeDocument()
      const content = makePageContent(document)
      const alpha = makeAnchor(document, content, "/alpha")
      const beta = makeAnchor(document, content, "/beta")
      const child = document.createElement("span")
      alpha.appendChild(child)
      const calls: string[] = []
      const summaries: Record<string, ReturnType<typeof previewSummary>> = {
        alpha: previewSummary("alpha", {
          title: "Alpha",
          excerpt: "Alpha excerpt",
          thumbnail: { src: "/image.png", alt: "Image" }
        }),
        beta: previewSummary("beta", { excerpt: "", thumbnail: null })
      }
      const fetchImpl = (async (input: RequestInfo | URL) => {
        const url = String(input)
        calls.push(url)
        const slug = new URL(url, "https://example.test").searchParams.get("slug")
        return {
          ok: true,
          json: async () => summaries[slug ?? ""]
        } as unknown as Response
      }) as typeof fetch
      const stop = installLinkPreviews(asDocument(document), {
        showDelayMs: 0,
        hideDelayMs: 20,
        fetchImpl
      })

      document.dispatch("focusout", { target: alpha, relatedTarget: child })
      document.dispatch("pointerout", { target: alpha })
      document.dispatch("pointerover", { target: alpha, pointerType: "mouse" })
      await wait(10)
      const card = document.body?.querySelector(".wj-link-preview") as FakeElement
      assert.ok(card)
      assert.equal(card.hidden, false)
      assert.equal(card.getAttribute("role"), "tooltip")
      assert.equal(card.querySelector("img")?.src, "/image.png")
      assert.equal(card.querySelector("img")?.alt, "Image")
      assert.equal(card.querySelector("img")?.loading, "lazy")
      assert.equal(card.querySelector(".wj-link-preview-title")?.textContent, "Alpha")
      assert.equal(
        card.querySelector(".wj-link-preview-excerpt")?.textContent,
        "Alpha excerpt"
      )
      assert.equal(card.style.left, "20px")
      assert.equal(card.style.top, "58px")
      assert.equal(calls.length, 1)

      document.dispatch("pointerover", { target: alpha, pointerType: "mouse" })
      await wait(10)
      assert.equal(calls.length, 1)

      document.dispatch("pointerout", {
        target: alpha,
        relatedTarget: document.createElement("div")
      })
      card.dispatch("pointerenter")
      await wait(30)
      assert.equal(card.hidden, false)

      document.dispatch("pointerout", {
        target: alpha,
        relatedTarget: document.createElement("div")
      })
      document.dispatch("pointerover", { target: beta, pointerType: "mouse" })
      await wait(10)
      assert.equal(calls.length, 2)
      assert.equal(card.querySelector(".wj-link-preview-title")?.textContent, "beta")
      assert.equal(card.querySelector(".wj-link-preview-media"), null)
      assert.equal(card.querySelector(".wj-link-preview-excerpt"), null)

      document.dispatch("keydown", { key: "Escape" })
      assert.equal(card.hidden, true)
      assert.equal(card.childNodes.length, 0)
      card.rect.width = 0
      card.rect.height = 0
      document.dispatch("pointerover", { target: beta, pointerType: "mouse" })
      await wait(10)
      assert.equal(card.hidden, false)
      assert.equal(calls.length, 2)
      assert.equal(card.style.left, "12px")
      assert.equal(card.style.top, "58px")

      card.dispatch("pointerleave")
      card.dispatch("pointerleave")
      await wait(30)
      assert.equal(card.hidden, true)

      document.dispatch("focusin", { target: beta })
      await wait(10)
      assert.equal(card.hidden, false)
      document.dispatch("pointerout", { target: beta, relatedTarget: beta })
      document.dispatch("pointerout", { target: beta, relatedTarget: card })
      document.dispatch("focusout", { target: beta, relatedTarget: beta })
      document.dispatch("focusout", { target: beta, relatedTarget: card })
      await wait(30)
      assert.equal(card.hidden, false)

      document.dispatch("focusout", { target: beta, relatedTarget: {} })
      await wait(30)
      assert.equal(card.hidden, true)

      document.dispatch("focusin", { target: beta })
      await wait(10)
      assert.equal(card.hidden, false)
      document.dispatch("focusout", { target: beta, relatedTarget: null })
      await wait(30)
      assert.equal(card.hidden, true)

      document.dispatch("focusin", { target: beta })
      await wait(10)
      document.dispatch("pointerout", {
        target: beta,
        relatedTarget: document.createElement("div")
      })
      await wait(30)
      assert.equal(card.hidden, true)

      document.dispatch("focusin", { target: beta })
      await wait(10)
      document.dispatch("pointerout", {
        target: alpha,
        relatedTarget: document.createElement("div")
      })
      await wait(30)
      assert.equal(card.hidden, false)

      document.dispatch("pointerover", { target: alpha, pointerType: "mouse" })
      await wait(10)
      assert.equal(card.querySelector(".wj-link-preview-title")?.textContent, "Alpha")

      document.dispatch("keydown", { key: "Enter" })
      assert.equal(card.hidden, false)
      document.dispatch("keydown", { key: "Escape" })
      assert.equal(card.hidden, true)

      stop()
      stop()
      assert.equal(document.body?.querySelector(".wj-link-preview"), null)
    })

    test("covers invalid events, pending timer guards, and schedule ordering", async () => {
      installDomGlobals()
      const document = new FakeDocument()
      const content = makePageContent(document)
      const outside = document.createElement("div")
      document.body?.appendChild(outside)
      const ineligible = makeAnchor(document, outside, "/alpha")
      const slash = makeAnchor(document, content, "/")
      const detached = makeAnchor(document, content, "/detached")
      const first = makeAnchor(document, content, "/first")
      const second = makeAnchor(document, content, "/second")
      const third = makeAnchor(document, content, "/third")
      const rawAnchor = new FakeElement(document, "a")
      rawAnchor.setAttribute("href", "/raw")
      content.appendChild(rawAnchor)

      let calls = 0
      const fetchImpl = (async () => {
        calls += 1
        return {
          ok: true,
          json: async () => previewSummary("first")
        } as unknown as Response
      }) as typeof fetch
      const stop = installLinkPreviews(asDocument(document), {
        showDelayMs: 15,
        hideDelayMs: 5,
        fetchImpl
      })

      document.dispatch("pointerout", { target: content })
      document.dispatch("focusout", { target: first, relatedTarget: null })
      document.dispatch("pointerover", { target: {}, pointerType: "" })
      document.dispatch("pointerover", { target: first, pointerType: "touch" })
      document.dispatch("pointerover", { target: content })
      document.dispatch("focusin", { target: {} })
      document.dispatch("focusin", { target: content })
      document.dispatch("pointerover", { target: rawAnchor })
      document.dispatch("keydown", { key: "Escape" })

      document.dispatch("pointerover", { target: ineligible })
      document.dispatch("pointerover", { target: slash })
      await wait(25)
      assert.equal(calls, 0)

      document.dispatch("pointerover", { target: first })
      document.dispatch("pointerout", {
        target: first,
        relatedTarget: outside
      })
      await wait(25)
      assert.equal(calls, 0)

      document.dispatch("pointerover", { target: first })
      document.dispatch("pointerover", { target: first })
      document.dispatch("pointerover", { target: second })
      await wait(25)
      assert.equal(calls, 1)

      const pendingAnchor = makeAnchor(document, content, "/pending")
      document.dispatch("focusin", { target: pendingAnchor })
      document.dispatch("focusout", {
        target: pendingAnchor,
        relatedTarget: outside
      })
      await wait(25)
      assert.equal(calls, 1)

      document.dispatch("focusin", { target: detached })
      detached.remove()
      await wait(25)
      assert.equal(calls, 1)

      document.dispatch("focusin", { target: pendingAnchor })
      await wait(25)
      assert.equal(calls, 2)

      document.dispatch("focusin", { target: first })
      document.dispatch("pointerover", { target: first })
      await wait(25)
      assert.equal(calls, 3)

      document.dispatch("pointerover", { target: third })
      await wait(25)
      assert.equal(calls, 4)

      document.dispatch("focusin", { target: first })
      document.dispatch("keydown", { key: "Escape" })
      await wait(25)
      assert.equal(calls, 4)

      stop()
    })

    test("covers negative caching, invalid payloads, network errors, and eviction", async () => {
      installDomGlobals()
      const document = new FakeDocument()
      const content = makePageContent(document)
      const fail = makeAnchor(document, content, "/fail")
      const nullBody = makeAnchor(document, content, "/null-body")
      const badTitle = makeAnchor(document, content, "/bad-title")
      const throwing = makeAnchor(document, content, "/throwing")
      const alpha = makeAnchor(document, content, "/alpha")
      const beta = makeAnchor(document, content, "/beta")
      const calls: string[] = []

      const fetchImpl = (async (input: RequestInfo | URL) => {
        const url = String(input)
        calls.push(url)
        const slug = new URL(url, "https://example.test").searchParams.get("slug")
        if (slug === "fail") return { ok: false, status: 500 } as unknown as Response
        if (slug === "null-body") {
          return { ok: true, json: async () => null } as unknown as Response
        }
        if (slug === "bad-title") {
          return {
            ok: true,
            json: async () => ({ title: 42 })
          } as unknown as Response
        }
        if (slug === "throwing") throw new Error("network down")
        return {
          ok: true,
          json: async () => previewSummary(slug ?? "")
        } as unknown as Response
      }) as typeof fetch
      const stop = installLinkPreviews(asDocument(document), {
        showDelayMs: 0,
        hideDelayMs: 5,
        maxCacheEntries: 1,
        fetchImpl
      })

      document.dispatch("focusin", { target: fail })
      await wait(10)
      assert.equal(document.body?.querySelector(".wj-link-preview"), null)
      assert.equal(calls.length, 1)
      document.dispatch("focusin", { target: fail })
      await wait(10)
      assert.equal(calls.length, 1)

      document.dispatch("focusin", { target: nullBody })
      await wait(10)
      assert.equal(document.body?.querySelector(".wj-link-preview"), null)
      document.dispatch("focusin", { target: badTitle })
      await wait(10)
      assert.equal(document.body?.querySelector(".wj-link-preview"), null)

      document.dispatch("focusin", { target: throwing })
      await wait(10)
      document.dispatch("focusin", { target: throwing })
      await wait(10)
      const throwingCalls = calls.filter((url) => url.includes("slug=throwing"))
      assert.equal(throwingCalls.length, 2)

      document.dispatch("focusin", { target: alpha })
      await wait(10)
      const card = document.body?.querySelector(".wj-link-preview") as FakeElement
      assert.equal(card.hidden, false)
      document.dispatch("keydown", { key: "Escape" })
      document.dispatch("focusin", { target: beta })
      await wait(10)
      document.dispatch("keydown", { key: "Escape" })
      document.dispatch("focusin", { target: alpha })
      await wait(10)
      assert.equal(card.querySelector(".wj-link-preview-title")?.textContent, "alpha")
      assert.equal(calls.filter((url) => url.includes("slug=alpha")).length, 2)

      stop()

      const zeroDoc = new FakeDocument()
      const zeroContent = makePageContent(zeroDoc)
      const zeroAnchor = makeAnchor(zeroDoc, zeroContent, "/zero")
      let zeroCalls = 0
      const zeroStop = installLinkPreviews(asDocument(zeroDoc), {
        showDelayMs: 0,
        maxCacheEntries: 0,
        fetchImpl: (async () => {
          zeroCalls += 1
          return {
            ok: true,
            json: async () => previewSummary("zero")
          } as unknown as Response
        }) as typeof fetch
      })
      zeroDoc.dispatch("focusin", { target: zeroAnchor })
      await wait(10)
      assert.equal(zeroCalls, 1)
      assert.ok(zeroDoc.body?.querySelector(".wj-link-preview"))
      zeroStop()
    })

    test("handles concurrent requests, aborts, detached anchors, and card recreation", async () => {
      installDomGlobals()
      const document = new FakeDocument()
      const content = makePageContent(document)
      const raceA = makeAnchor(document, content, "/race-a")
      const raceB = makeAnchor(document, content, "/race-b")
      const detached = makeAnchor(document, content, "/detached")
      const pending = new Map<
        string,
        {
          signal: AbortSignal
          resolve: (summary: unknown) => void
          reject: (error: unknown) => void
        }
      >()
      const fetchImpl = (async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input)
        const slug = new URL(url, "https://example.test").searchParams.get("slug") ?? ""
        return new Promise<Response>((resolve, reject) => {
          pending.set(slug, {
            signal: init?.signal as AbortSignal,
            resolve: (summary) =>
              resolve({
                ok: true,
                json: async () => summary
              } as unknown as Response),
            reject
          })
        })
      }) as typeof fetch
      const stop = installLinkPreviews(asDocument(document), {
        showDelayMs: 0,
        hideDelayMs: 5,
        fetchImpl
      })

      document.dispatch("focusin", { target: raceA })
      await wait(5)
      assert.ok(pending.has("race-a"))
      document.dispatch("focusin", { target: raceB })
      await wait(5)
      assert.ok(pending.has("race-b"))
      assert.equal(pending.get("race-a")?.signal.aborted, true)
      pending.get("race-a")?.resolve(previewSummary("race-a"))
      await wait(5)
      assert.equal(document.body?.querySelector(".wj-link-preview"), null)
      pending.get("race-b")?.resolve(previewSummary("race-b", { title: "Race B" }))
      await wait(5)
      const card = document.body?.querySelector(".wj-link-preview") as FakeElement
      assert.equal(card.hidden, false)
      assert.equal(card.querySelector(".wj-link-preview-title")?.textContent, "Race B")

      card.remove()
      const fresh = makeAnchor(document, content, "/fresh")
      document.dispatch("focusin", { target: fresh })
      await wait(5)
      assert.ok(pending.has("fresh"))
      pending.get("fresh")?.resolve(previewSummary("fresh"))
      await wait(5)
      const detachedCard = document.body?.querySelector(".wj-link-preview") as FakeElement
      assert.ok(detachedCard)
      assert.notEqual(detachedCard, card)
      assert.equal(detachedCard.hidden, false)

      document.dispatch("keydown", { key: "Escape" })
      document.dispatch("focusin", { target: detached })
      await wait(5)
      detached.remove()
      pending.get("detached")?.resolve(previewSummary("detached"))
      await wait(5)
      assert.equal(detachedCard.hidden, true)

      document.dispatch("focusin", { target: raceA })
      await wait(5)
      document.dispatch("focusin", { target: raceB })
      await wait(5)
      pending.get("race-a")?.reject(new Error("aborted"))
      pending.get("race-b")?.resolve(previewSummary("race-b"))
      await wait(5)

      stop()
      document.dispatch("focusin", { target: fresh })
      await wait(10)
      assert.equal(document.body?.querySelector(".wj-link-preview"), null)
    })
  })

  describe("sidebar-gesture coverage", () => {
    test("evaluates threshold, bias, edge, and open/close branches with config overrides", () => {
      assert.equal(evaluateSidebarSwipe({ x: 10, y: 10 }, { x: 20, y: 10 }, false), null)
      assert.equal(evaluateSidebarSwipe({ x: 10, y: 10 }, { x: 60, y: 120 }, false), null)
      assert.equal(evaluateSidebarSwipe({ x: 10, y: 10 }, { x: 90, y: 10 }, true), null)
      assert.equal(
        evaluateSidebarSwipe({ x: 10, y: 10 }, { x: 90, y: 10 }, false, {
          edgeZonePx: 5,
          swipeThresholdPx: 20,
          horizontalBiasRatio: 1.5
        }),
        null
      )
      assert.equal(
        evaluateSidebarSwipe({ x: 5, y: 10 }, { x: 80, y: 10 }, false, {
          edgeZonePx: 5,
          swipeThresholdPx: 20,
          horizontalBiasRatio: 1.5
        }),
        "open"
      )
    })

    test("installs gesture handlers for touch and keyboard events", () => {
      const listeners = new Map<string, Set<Listener>>()
      const target = {
        addEventListener(type: string, listener: Listener) {
          const current = listeners.get(type) ?? new Set<Listener>()
          current.add(listener)
          listeners.set(type, current)
        },
        removeEventListener(type: string, listener: Listener) {
          listeners.get(type)?.delete(listener)
        }
      }
      const dispatch = (type: string, event: Partial<FakeEvent> = {}) => {
        const dispatched = Object.assign(new FakeEvent(), { type }, event)
        for (const listener of [...(listeners.get(type) ?? [])]) listener(dispatched)
      }
      let open = false
      let opened = 0
      let closed = 0
      const stop = installSidebarGestures(target as unknown as Document, {
        isOpen: () => open,
        onOpen: () => {
          opened += 1
          open = true
        },
        onClose: () => {
          closed += 1
          open = false
        },
        config: { swipeThresholdPx: 30 }
      })

      dispatch("touchstart", { touches: [] })
      dispatch("touchend", { changedTouches: [{ clientX: 100, clientY: 10 }] })
      dispatch("touchstart", {
        touches: [
          { clientX: 1, clientY: 1 },
          { clientX: 2, clientY: 2 }
        ]
      })
      dispatch("touchend", { changedTouches: [{ clientX: 100, clientY: 10 }] })
      assert.equal(opened, 0)
      assert.equal(closed, 0)

      dispatch("touchstart", { touches: [{ clientX: 10, clientY: 10 }] })
      dispatch("touchend", {})
      dispatch("touchend", { changedTouches: [] })
      assert.equal(opened, 0)

      dispatch("touchstart", { touches: [{ clientX: 10, clientY: 10 }] })
      dispatch("touchend", { changedTouches: [{ clientX: 90, clientY: 12 }] })
      assert.equal(opened, 1)
      assert.equal(open, true)

      dispatch("touchstart", { touches: [{ clientX: 200, clientY: 10 }] })
      dispatch("touchend", { changedTouches: [{ clientX: 100, clientY: 12 }] })
      assert.equal(closed, 1)
      assert.equal(open, false)

      dispatch("touchstart", { touches: [{ clientX: 10, clientY: 10 }] })
      dispatch("touchcancel")
      dispatch("touchend", { changedTouches: [{ clientX: 90, clientY: 10 }] })
      assert.equal(opened, 1)

      dispatch("touchstart", { touches: [{ clientX: 10, clientY: 10 }] })
      dispatch("touchend", { changedTouches: [{ clientX: 35, clientY: 10 }] })
      assert.equal(opened, 1)

      open = true
      dispatch("keydown", { key: "Enter" })
      assert.equal(closed, 1)
      dispatch("keydown", { key: "Escape" })
      assert.equal(closed, 2)
      open = false
      dispatch("keydown", { key: "Escape" })
      assert.equal(closed, 2)

      stop()
      assert.equal(listeners.get("touchstart")?.size, 0)
      assert.equal(listeners.get("touchend")?.size, 0)
      assert.equal(listeners.get("touchcancel")?.size, 0)
      assert.equal(listeners.get("keydown")?.size, 0)
    })

    test("replaces existing SwipeObserver listeners and disconnects idempotently", () => {
      const makeTarget = () => {
        const listeners = new Map<string, Set<Listener>>()
        return {
          listeners,
          target: {
            addEventListener(type: string, listener: Listener) {
              const current = listeners.get(type) ?? new Set<Listener>()
              current.add(listener)
              listeners.set(type, current)
            },
            removeEventListener(type: string, listener: Listener) {
              listeners.get(type)?.delete(listener)
            }
          } as unknown as Document
        }
      }
      const first = makeTarget()
      const second = makeTarget()
      let open = false
      const observer = new SwipeObserver({
        isOpen: () => open,
        onOpen: () => {
          open = true
        },
        onClose: () => {
          open = false
        }
      })
      const cleanupFirst = observer.observe(first.target)
      assert.equal(first.listeners.get("touchstart")?.size, 1)
      const cleanupSecond = observer.observe(second.target)
      assert.equal(first.listeners.get("touchstart")?.size, 0)
      assert.equal(second.listeners.get("touchstart")?.size, 1)
      cleanupFirst()
      assert.equal(second.listeners.get("touchstart")?.size, 0)
      cleanupSecond()
      assert.equal(second.listeners.get("touchstart")?.size, 0)
      observer.disconnect()
      observer.disconnect()
    })
  })

  describe("autocomplete coverage", () => {
    test("covers rank tiers, tie-breakers, empty queries, and limit clamps", () => {
      assert.equal(normalizeAutocompleteQuery("  a   b \t"), "a b")
      assert.deepEqual(
        filterAndRankSuggestions("   ", [{ value: "a", label: "A", kind: "pages" }]),
        []
      )

      const candidates: AutocompleteSuggestion[] = [
        { value: "omega", label: "SCP Omega", kind: "pages" },
        { value: "scp-longer", label: "SCP Longer", kind: "pages" },
        { value: "my-scp-tale", label: "My SCP Tale", kind: "pages" },
        { value: "xscp-001", label: "XSCP 001", kind: "pages" },
        { value: "scp-002", label: "SCP-002", kind: "pages" },
        { value: "scp-001", label: "SCP-001", kind: "pages" },
        { value: "scp", label: "SCP", kind: "pages" }
      ]
      const ranked = filterAndRankSuggestions("  SCP ", candidates, 0)
      assert.deepEqual(
        ranked.map((item) => item.value),
        ["scp"]
      )
      const full = filterAndRankSuggestions("scp", candidates, 10)
      assert.deepEqual(
        full.map((item) => item.value),
        ["scp", "omega", "scp-001", "scp-002", "scp-longer", "my-scp-tale", "xscp-001"]
      )
      const labelOnly = filterAndRankSuggestions(
        "omega",
        [
          { value: "alpha", label: "Omega Label", kind: "pages" },
          { value: "omega", label: "z", kind: "pages" }
        ],
        10
      )
      assert.deepEqual(
        labelOnly.map((item) => item.value),
        ["omega", "alpha"]
      )
    })

    test("covers default controller options, debounce, cancel, and clamp bounds", async () => {
      const updates: { loading: boolean; values: string[]; error: string | null }[] = []
      let calls = 0
      const defaults = createAutocompleteController({
        fetcher: async () => {
          calls += 1
          return [{ value: "default", label: "Default", kind: "pages" }]
        },
        onUpdate: (state) => {
          updates.push({
            loading: state.loading,
            values: state.suggestions.map((item) => item.value),
            error: state.error
          })
        }
      })
      defaults.request(" ")
      assert.deepEqual(updates.at(-1), { loading: false, values: [], error: null })
      defaults.request("a")
      assert.equal(updates.at(-1)?.loading, true)
      defaults.cancel()
      defaults.cancel()
      await wait(170)
      assert.equal(calls, 0)
      assert.equal(updates.at(-1)?.loading, true)

      const clampedUpdates: {
        loading: boolean
        values: string[]
        error: string | null
      }[] = []
      const clamped = createAutocompleteController({
        minQueryLength: -2,
        debounceMs: -5,
        fetcher: async (query) => [{ value: query, label: query, kind: "users" }],
        onUpdate: (state) => {
          clampedUpdates.push({
            loading: state.loading,
            values: state.suggestions.map((item) => item.value),
            error: state.error
          })
        }
      })
      clamped.request("  ")
      assert.deepEqual(clampedUpdates.at(-1), { loading: false, values: [], error: null })
      clamped.request("  alice  ")
      await wait(5)
      assert.deepEqual(clampedUpdates.at(-1), {
        loading: false,
        values: ["alice"],
        error: null
      })

      const debounceUpdates: {
        loading: boolean
        values: string[]
        error: string | null
      }[] = []
      const debounced = createAutocompleteController({
        debounceMs: 5,
        fetcher: async (query) => [{ value: `${query}-1`, label: query, kind: "tags" }],
        onUpdate: (state) => {
          debounceUpdates.push({
            loading: state.loading,
            values: state.suggestions.map((item) => item.value),
            error: state.error
          })
        }
      })
      debounced.request("tag")
      await wait(25)
      assert.deepEqual(debounceUpdates.at(-1), {
        loading: false,
        values: ["tag-1"],
        error: null
      })
      clamped.cancel()
    })

    test("covers fetcher failures, stale requests, abort signals, and error fallbacks", async () => {
      const updates: { loading: boolean; values: string[]; error: string | null }[] = []
      const record = (state: {
        loading: boolean
        suggestions: AutocompleteSuggestion[]
        error: string | null
      }) => {
        updates.push({
          loading: state.loading,
          values: state.suggestions.map((item) => item.value),
          error: state.error
        })
      }

      const errorController = createAutocompleteController({
        debounceMs: 0,
        fetcher: async () => {
          throw new Error("boom")
        },
        onUpdate: record
      })
      errorController.request("bad")
      await wait(5)
      assert.deepEqual(updates.at(-1), { loading: false, values: [], error: "boom" })

      const nonErrorFailure: unknown = "bad"
      const fallbackController = createAutocompleteController({
        debounceMs: 0,
        fetcher: async () => {
          throw nonErrorFailure
        },
        onUpdate: record
      })
      fallbackController.request("bad2")
      await wait(5)
      assert.deepEqual(updates.at(-1), {
        loading: false,
        values: [],
        error: "Autocomplete failed"
      })

      const pending: ((value: AutocompleteSuggestion[]) => void)[] = []
      const signals: AbortSignal[] = []
      const staleController = createAutocompleteController({
        debounceMs: 0,
        fetcher: (query, signal) => {
          if (query === "first") {
            signals.push(signal)
            return new Promise((resolve) => pending.push(resolve))
          }
          return Promise.resolve([{ value: "second", label: "Second", kind: "pages" }])
        },
        onUpdate: record
      })
      staleController.request("first")
      staleController.request("second")
      await wait(5)
      assert.equal(signals[0]?.aborted, true)
      pending[0]?.([{ value: "stale", label: "Stale", kind: "pages" }])
      await wait(5)
      assert.deepEqual(updates.at(-1), {
        loading: false,
        values: ["second"],
        error: null
      })

      const pendingRejects: ((error: unknown) => void)[] = []
      const abortedSignals: AbortSignal[] = []
      const abortController = createAutocompleteController({
        debounceMs: 0,
        fetcher: (_query, signal) => {
          abortedSignals.push(signal)
          return new Promise((_resolve, reject) => {
            pendingRejects.push(reject)
          })
        },
        onUpdate: record
      })
      abortController.request("aborted")
      abortController.cancel()
      assert.equal(abortedSignals[0]?.aborted, true)
      pendingRejects[0]?.(new Error("cancelled"))
      await wait(5)
      assert.deepEqual(updates.at(-1), {
        loading: true,
        values: [],
        error: null
      })

      const staleRejects: ((error: unknown) => void)[] = []
      const staleErrorController = createAutocompleteController({
        debounceMs: 0,
        fetcher: (query) =>
          query === "slow"
            ? new Promise((_resolve, reject) => {
                staleRejects.push(reject)
              })
            : Promise.resolve([{ value: "fast", label: "Fast", kind: "pages" }]),
        onUpdate: record
      })
      staleErrorController.request("slow")
      staleErrorController.request("fast")
      await wait(5)
      staleRejects[0]?.(new Error("late failure"))
      await wait(5)
      assert.deepEqual(updates.at(-1), {
        loading: false,
        values: ["fast"],
        error: null
      })
    })

    test("covers endpoint limits and site fetcher response branches", async () => {
      assert.equal(
        buildAutocompleteEndpointUrl("users", "  a   b  ", 0),
        "/-/autocomplete?kind=users&q=a+b&limit=1"
      )
      assert.equal(
        buildAutocompleteEndpointUrl("tags", "tag", 100),
        "/-/autocomplete?kind=tags&q=tag&limit=50"
      )

      const requested: { url: string; init: RequestInit | undefined }[] = []
      const fetcher = createSiteAutocompleteFetcher("members", 5, (async (
        input: RequestInfo | URL,
        init?: RequestInit
      ) => {
        requested.push({ url: String(input), init })
        return {
          ok: false,
          status: 503
        } as unknown as Response
      }) as typeof fetch)
      const signal = new AbortController().signal
      assert.deepEqual(await fetcher("   ", signal), [])
      assert.equal(requested.length, 0)
      await assert.rejects(
        () => fetcher("alice", signal),
        /Autocomplete request failed \(503\)/
      )
      assert.equal(requested.length, 1)
      assert.equal(requested[0]?.url, "/-/autocomplete?kind=members&q=alice&limit=5")
      assert.equal(requested[0]?.init?.method, "GET")

      const nonArrayFetcher = createSiteAutocompleteFetcher(
        "categories",
        10,
        (async () =>
          ({
            ok: true,
            json: async () => ({ suggestions: "nope" })
          }) as unknown as Response) as typeof fetch
      )
      assert.deepEqual(await nonArrayFetcher("x", signal), [])

      const defaultFetcherCalls: string[] = []
      setGlobal("fetch", (async (input: RequestInfo | URL) => {
        defaultFetcherCalls.push(String(input))
        return {
          ok: true,
          json: async () => ({
            suggestions: [{ value: "tag", label: "Tag", kind: "tags" }]
          })
        } as unknown as Response
      }) as typeof fetch)
      const defaultFetcher = createSiteAutocompleteFetcher("tags")
      assert.deepEqual(await defaultFetcher("tag", signal), [
        { value: "tag", label: "Tag", kind: "tags" }
      ])
      assert.equal(defaultFetcherCalls[0], "/-/autocomplete?kind=tags&q=tag&limit=10")
    })
  })
})
