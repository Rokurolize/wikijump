import assert from "node:assert/strict"
import { after, afterEach, before, test } from "node:test"

import { registerPrismWikitext } from "../src/lib/wikidot/prism-wikitext.ts"
import { installListPagesPagination } from "../src/lib/wikidot/wikidot-list-pages.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
let installLinkPreviews: typeof import("../src/lib/link-preview.ts").installLinkPreviews
before(async () => {
  installLinkPreviews = (await import("../src/lib/link-preview.ts")).installLinkPreviews
})
after(() => hooks.deregister())

type Listener = (event: Record<string, unknown>) => void

class FakeNode {
  parentNode: FakeNode | null = null
  childNodes: FakeNode[] = []
  ownerDocument: FakeDocument

  constructor(document: FakeDocument) {
    this.ownerDocument = document
  }

  get children(): FakeElement[] {
    return this.childNodes.filter(
      (node): node is FakeElement => node instanceof FakeElement
    )
  }

  appendChild<T extends FakeNode>(node: T): T {
    node.parentNode?.removeChild(node)
    this.childNodes.push(node)
    node.parentNode = this
    return node
  }

  append(...nodes: (FakeNode | string)[]): void {
    for (const node of nodes) {
      this.appendChild(
        typeof node === "string" ? new FakeText(this.ownerDocument, node) : node
      )
    }
  }

  insertBefore<T extends FakeNode>(node: T, before: FakeNode | null): T {
    node.parentNode?.removeChild(node)
    const index = before ? this.childNodes.indexOf(before) : -1
    if (index < 0) this.childNodes.push(node)
    else this.childNodes.splice(index, 0, node)
    node.parentNode = this
    return node
  }

  removeChild<T extends FakeNode>(node: T): T {
    const index = this.childNodes.indexOf(node)
    if (index >= 0) this.childNodes.splice(index, 1)
    node.parentNode = null
    return node
  }

  replaceChild<T extends FakeNode>(next: T, previous: FakeNode): T {
    const index = this.childNodes.indexOf(previous)
    if (index < 0) return next
    previous.parentNode = null
    next.parentNode?.removeChild(next)
    this.childNodes[index] = next
    next.parentNode = this
    return next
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
    let parent = this.parentNode
    while (parent?.parentNode) parent = parent.parentNode
    return parent instanceof FakeDocument
  }

  contains(node: FakeNode | null): boolean {
    if (!node) return false
    let current: FakeNode | null = node
    while (current) {
      if (current === this) return true
      current = current.parentNode
    }
    return false
  }
}

class FakeText extends FakeNode {
  textContent: string

  constructor(document: FakeDocument, text: string) {
    super(document)
    this.textContent = text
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
  tagName: string
  attributes: { name: string; value: string }[] = []
  className = ""
  hidden = false
  textContent = ""
  alt = ""
  src = ""
  loading = ""
  style: Record<string, string> = {}
  content?: object
  rect = { left: 20, top: 20, bottom: 50, width: 100, height: 30 }
  private readonly listeners = new Map<string, Listener[]>()
  readonly classList = new FakeClassList(this)
  private readonly values = new Map<string, string>()

  constructor(document: FakeDocument, tagName: string) {
    super(document)
    this.tagName = tagName.toUpperCase()
    if (tagName.toLowerCase() === "template") this.content = {}
  }

  setAttribute(name: string, value: string): void {
    this.values.set(name, value)
    const existing = this.attributes.find((attribute) => attribute.name === name)
    if (existing) existing.value = value
    else this.attributes.push({ name, value })
    if (name === "class") this.className = value
  }

  getAttribute(name: string): string | null {
    return this.values.get(name) ?? null
  }

  hasAttribute(name: string): boolean {
    return this.values.has(name)
  }

  removeAttribute(name: string): void {
    this.values.delete(name)
    this.attributes = this.attributes.filter((attribute) => attribute.name !== name)
    if (name === "class") this.className = ""
  }

  get href(): string {
    const raw = this.getAttribute("href") ?? ""
    try {
      return new URL(raw, this.ownerDocument.defaultView.location.href).href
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

  addEventListener(type: string, listener: Listener): void {
    const current = this.listeners.get(type) ?? []
    current.push(listener)
    this.listeners.set(type, current)
  }

  dispatchEvent(event: Record<string, unknown>): void {
    event.target ??= this
    for (const listener of this.listeners.get(String(event.type)) ?? []) listener(event)
  }

  getBoundingClientRect(): typeof this.rect {
    return this.rect
  }

  focus(): void {
    this.ownerDocument.activeElement = this
  }

  matches(selector: string): boolean {
    return selector
      .split(",")
      .some((part) => this.matchesSingle(part.trim().split(/\s+/u).at(-1) ?? ""))
  }

  private matchesSingle(selector: string): boolean {
    if (selector === "*") return true
    const tag = /^([a-z][\w-]*)/iu.exec(selector)?.[1]
    if (tag && this.tagName.toLowerCase() !== tag.toLowerCase()) return false
    const id = /#([\w-]+)/u.exec(selector)?.[1]
    if (id && this.getAttribute("id") !== id) return false
    for (const className of selector.matchAll(/\.([\w-]+)/gu)) {
      if (!this.classList.contains(className[1])) return false
    }
    for (const attribute of selector.matchAll(
      /\[([\w-]+)(?:=["']?([^\]"']+)["']?)?\]/gu
    )) {
      if (!this.hasAttribute(attribute[1])) return false
      if (
        attribute[2] !== undefined &&
        this.getAttribute(attribute[1]) !== attribute[2]
      ) {
        return false
      }
    }
    return true
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    let current = this.parentNode
    while (current instanceof FakeElement) {
      if (current.matches(selector)) return current
      current = current.parentNode
    }
    return null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const parts = selector.trim().split(/\s+/u)
    const result: FakeElement[] = []
    const visit = (node: FakeNode) => {
      for (const child of node.childNodes) {
        if (child instanceof FakeElement) {
          const matchesFinal = child.matches(parts.at(-1) ?? "")
          let ancestor: FakeNode | null = child.parentNode
          let partIndex = parts.length - 2
          while (matchesFinal && partIndex >= 0 && ancestor) {
            if (ancestor instanceof FakeElement && ancestor.matches(parts[partIndex])) {
              partIndex -= 1
            }
            ancestor = ancestor.parentNode
          }
          if (matchesFinal && partIndex < 0) result.push(child)
          visit(child)
        }
      }
    }
    visit(this)
    return result as T[]
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
  }
}

class FakeAnchor extends FakeElement {
  constructor(document: FakeDocument) {
    super(document, "a")
  }
}

class FakeDocument extends FakeNode {
  readonly head: FakeElement
  readonly body: FakeElement
  readonly defaultView: FakeWindow
  cookie = ""
  activeElement: FakeElement | null = null
  private readonly listeners = new Map<string, Listener[]>()

  constructor(url = "https://example.test/wiki") {
    super(undefined as unknown as FakeDocument)
    this.ownerDocument = this
    this.defaultView = new FakeWindow(this, url)
    this.head = new FakeElement(this, "head")
    this.body = new FakeElement(this, "body")
    this.append(this.head, this.body)
  }

  createElement(tagName: string): FakeElement {
    return tagName.toLowerCase() === "a"
      ? new FakeAnchor(this)
      : new FakeElement(this, tagName)
  }

  createTextNode(text: string): FakeText {
    return new FakeText(this, text)
  }

  adoptNode<T extends FakeNode>(node: T): T {
    return node
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    return [
      ...this.head.querySelectorAll<T>(selector),
      ...this.body.querySelectorAll<T>(selector)
    ]
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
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

  dispatch(type: string, event: Record<string, unknown>): void {
    event.type = type
    for (const listener of this.listeners.get(type) ?? []) listener(event)
  }
}

class FakeWindow {
  readonly URL = URL
  readonly Set = Set
  readonly Element = FakeElement
  readonly HTMLElement = FakeElement
  readonly HTMLAnchorElement = FakeAnchor
  readonly MouseEvent = FakeMouseEvent
  DOMParser = class {
    parseFromString(): FakeDocument {
      throw new Error("test parser not configured")
    }
  }
  readonly AbortController = AbortController
  readonly location: { href: string; origin: string; assign: (href: string) => void }
  readonly history = {
    calls: [] as { kind: string; url: string }[],
    replaceState: (_state: unknown, _title: string, url: string) => {
      this.history.calls.push({ kind: "replace", url })
    },
    pushState: (_state: unknown, _title: string, url: string) => {
      this.history.calls.push({ kind: "push", url })
    }
  }
  readonly document: FakeDocument
  scrollX = 0
  scrollY = 0
  innerWidth = 800
  innerHeight = 600
  fetch: typeof fetch = (async () => new Response()) as typeof fetch
  private current: URL

  constructor(document: FakeDocument, href: string) {
    this.document = document
    this.current = new URL(href)
    this.location = {
      get href() {
        return document.defaultView.current.href
      },
      set href(value: string) {
        document.defaultView.current = new URL(value, document.defaultView.current)
      },
      get origin() {
        return document.defaultView.current.origin
      },
      assign: (value: string) => {
        this.current = new URL(value, this.current)
      }
    }
  }

  addEventListener(type: string, listener: Listener): void {
    this.document.addEventListener(type, listener)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.document.removeEventListener(type, listener)
  }
}

class FakeMouseEvent {
  readonly type: string
  readonly button: number
  readonly ctrlKey: boolean
  readonly metaKey: boolean
  readonly shiftKey: boolean
  readonly altKey: boolean
  defaultPrevented: boolean
  readonly target: FakeElement
  constructor(target: FakeElement, options: Partial<FakeMouseEvent> = {}) {
    this.type = "click"
    this.button = options.button ?? 0
    this.ctrlKey = options.ctrlKey ?? false
    this.metaKey = options.metaKey ?? false
    this.shiftKey = options.shiftKey ?? false
    this.altKey = options.altKey ?? false
    this.defaultPrevented = options.defaultPrevented ?? false
    this.target = target
  }

  preventDefault(): void {
    this.defaultPrevented = true
  }
}

const globals = globalThis as unknown as Record<string, unknown>
type ListPagesRoot = Parameters<typeof installListPagesPagination>[0]

const originalGlobals = new Map<string, PropertyDescriptor | undefined>()

const installDomGlobals = () => {
  for (const [name, value] of Object.entries({
    Document: FakeDocument,
    Element: FakeElement,
    HTMLElement: FakeElement,
    HTMLAnchorElement: FakeAnchor,
    Node: FakeNode
  })) {
    originalGlobals.set(name, Object.getOwnPropertyDescriptor(globalThis, name))
    Object.defineProperty(globalThis, name, { configurable: true, value })
  }
}

const restoreDomGlobals = () => {
  for (const [name, descriptor] of originalGlobals) {
    if (descriptor) Object.defineProperty(globalThis, name, descriptor)
    else Reflect.deleteProperty(globals, name)
  }
  originalGlobals.clear()
}

afterEach(() => restoreDomGlobals())

const makeListDocument = (unsafe = false) => {
  const document = new FakeDocument("https://example.test/wiki")
  document.cookie = "wikidot_token7=token"
  const box = document.createElement("div")
  box.setAttribute("class", "list-pages-box")
  box.setAttribute("data-lp-id", "one")
  box.setAttribute("data-lp-page", "1")
  box.setAttribute("data-lp-generation", "g1")
  box.setAttribute("data-lp-key", "p")
  box.setAttribute("data-lp-route", "wiki")
  const pager = document.createElement("div")
  pager.setAttribute("class", "pager")
  pager.setAttribute("data-lp-key", "p")
  const item = document.createElement("span")
  const link = document.createElement("a")
  link.setAttribute("href", "/wiki/p/2")
  link.textContent = "2"
  item.appendChild(link)
  pager.appendChild(item)
  box.appendChild(pager)
  if (unsafe) {
    const script = document.createElement("script")
    box.appendChild(script)
  }
  document.body.appendChild(box)
  return { document, box, pager, link }
}

const nextTurn = () => new Promise<void>((resolve) => setImmediate(resolve))
const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 20))

test("registers one shared Prism grammar with embedded languages and construct aliases", () => {
  const Prism: { languages: Record<string, unknown> } = {
    languages: {
      markup: { token: /markup/u },
      css: { token: /css/u },
      javascript: { token: /js/u },
      callable: () => undefined
    }
  }

  registerPrismWikitext(Prism as never)

  assert.strictEqual(Prism.languages.wikitext, Prism.languages.wikidot)
  assert.strictEqual(Prism.languages.wikidot, Prism.languages.wikijump)
  const grammar = Prism.languages.wikitext as Record<string, unknown>
  assert.deepEqual(Object.keys(grammar), [
    "comment",
    "variable",
    "escape-nl",
    "escape-at",
    "escape-bracket",
    "link-triple",
    "embedded-css",
    "embedded-css-module",
    "embedded-html",
    "embedded-math",
    "code-wikitext",
    "code-markup",
    "code-css",
    "code-javascript",
    "code",
    "block",
    "table-mark",
    "blockquote",
    "list-hash",
    "list-star",
    "hr",
    "heading",
    "colored-text",
    "colored-text-end",
    "formatting"
  ])
  assert.equal((grammar["variable"] as RegExp).test("%%page_name%%"), true)
  assert.equal((grammar["variable"] as RegExp).test("{$sidebar}"), true)
  assert.equal(
    (grammar["block"] as { inside: Record<string, unknown> }).inside["block-name"] !==
      undefined,
    true
  )
  const codeCss = grammar["code-css"] as { inside: Record<string, unknown> }
  assert.strictEqual(codeCss.inside, Prism.languages.css)
  const embedded = grammar["embedded-html"] as {
    pattern: RegExp
    inside: Record<string, unknown>
  }
  assert.equal(embedded.pattern.test("[[html]]<b>x</b>[[/html]]"), true)
  assert.strictEqual(embedded.inside, Prism.languages.markup)
})

test("rewrites list-pages links, loads a safe response, updates history, and cleans up", async () => {
  const { document, box, link } = makeListDocument()
  const incoming = makeListDocument().document
  const parser = class {
    parseFromString(): FakeDocument {
      return incoming
    }
  }
  document.defaultView.DOMParser = parser
  document.defaultView.fetch = (async () => ({
    ok: true,
    text: async () => "<html />"
  })) as unknown as typeof fetch
  installDomGlobals()
  const root = document.defaultView as unknown as ListPagesRoot
  const stop = installListPagesPagination(root)

  assert.equal(link.getAttribute("href"), "/wiki/p/2")
  assert.equal(document.querySelectorAll("style").length, 1)
  assert.equal(document.querySelectorAll(".list-pages-status").length, 1)

  let prevented = 0
  const click = new FakeMouseEvent(link)
  click.preventDefault = () => {
    prevented += 1
    click.defaultPrevented = true
  }
  document.dispatch("click", click as unknown as Record<string, unknown>)
  await nextTurn()
  await nextTurn()
  await settle()

  assert.equal(prevented, 1)
  assert.equal(document.querySelectorAll(".list-pages-box[data-lp-id]").length, 1)
  assert.equal(document.defaultView.history.calls.at(-1)?.kind, "push")
  assert.equal(document.defaultView.history.calls.at(-1)?.url, "/wiki/p/2")
  assert.equal(document.querySelector(".list-pages-status")?.textContent, "Page loaded.")
  assert.equal(box.isConnected, false)

  stop()
  stop()
  assert.equal(document.querySelectorAll("style").length, 0)
  assert.equal(document.querySelectorAll(".list-pages-status").length, 0)
})

test("uses normal navigation for unsafe responses and ignores invalid clicks", async () => {
  const { document, link } = makeListDocument()
  const incoming = new FakeDocument("https://example.test/wiki")
  document.defaultView.DOMParser = class {
    parseFromString(): FakeDocument {
      return incoming
    }
  }
  document.defaultView.fetch = (async () => ({
    ok: true,
    text: async () => "unsafe"
  })) as unknown as typeof fetch
  installDomGlobals()
  const root = document.defaultView as unknown as ListPagesRoot
  const stop = installListPagesPagination(root)

  document.cookie = ""
  let prevented = 0
  const noCookieClick = new FakeMouseEvent(link)
  noCookieClick.preventDefault = () => {
    prevented += 1
  }
  document.dispatch("click", noCookieClick as unknown as Record<string, unknown>)
  assert.equal(prevented, 0)
  document.cookie = "wikidot_token7=token"
  const modifiedClick = new FakeMouseEvent(link, { ctrlKey: true })
  modifiedClick.preventDefault = () => {
    prevented += 1
  }
  document.dispatch("click", modifiedClick as unknown as Record<string, unknown>)
  assert.equal(prevented, 0)
  const unsafeClick = new FakeMouseEvent(link)
  unsafeClick.preventDefault = () => {
    prevented += 1
  }
  document.dispatch("click", unsafeClick as unknown as Record<string, unknown>)
  await nextTurn()
  await nextTurn()
  await settle()
  assert.equal(document.defaultView.location.href, "https://example.test/wiki/p/2")
  assert.equal(prevented, 1)
  stop()
})

test("previews eligible links, caches summaries, hides on pointer leave, and restores listeners", async () => {
  installDomGlobals()
  const document = new FakeDocument("https://example.test/wiki")
  const content = document.createElement("main")
  content.setAttribute("id", "page-content")
  const anchor = document.createElement("a")
  anchor.setAttribute("href", "/alpha")
  content.appendChild(anchor)
  document.body.appendChild(content)
  const calls: string[] = []
  const fetchImpl = (async (url: string) => {
    calls.push(url)
    return {
      ok: true,
      json: async () => ({
        slug: "alpha",
        title: "Alpha",
        url: "/alpha",
        excerpt: "Excerpt",
        thumbnail: { src: "/image.png", alt: "Image" }
      })
    }
  }) as unknown as typeof fetch
  const stop = installLinkPreviews(document as unknown as Document, {
    showDelayMs: 0,
    hideDelayMs: 0,
    fetchImpl
  })

  document.dispatch("pointerover", { target: anchor, pointerType: "mouse" })
  await nextTurn()
  await nextTurn()
  await settle()
  const card = document.body.querySelector(".wj-link-preview")
  assert.ok(card)
  assert.equal(card.hidden, false)
  assert.equal(card.querySelector(".wj-link-preview-title")?.textContent, "Alpha")
  assert.equal((card.querySelector("img") as FakeElement | null)?.alt, "Image")
  assert.equal(calls.length, 1)

  document.dispatch("pointerout", {
    target: anchor,
    relatedTarget: null,
    pointerType: "mouse"
  })
  await nextTurn()
  await nextTurn()
  await settle()
  assert.equal(card.hidden, true)
  document.dispatch("focusin", { target: anchor })
  await nextTurn()
  await nextTurn()
  assert.equal(calls.length, 1)
  document.dispatch("keydown", { key: "Escape", target: document.body })
  stop()
  stop()
  assert.equal(document.body.querySelector(".wj-link-preview"), null)
})

test("does not preview external, opted-out, or non-mouse links", async () => {
  installDomGlobals()
  const document = new FakeDocument("https://example.test/wiki")
  const content = document.createElement("main")
  content.setAttribute("data-link-preview", "true")
  const external = document.createElement("a")
  external.setAttribute("href", "https://other.test/alpha")
  const optedOut = document.createElement("a")
  optedOut.setAttribute("href", "/beta")
  optedOut.setAttribute("data-no-preview", "true")
  content.append(external, optedOut)
  document.body.appendChild(content)
  let calls = 0
  const stop = installLinkPreviews(document as unknown as Document, {
    showDelayMs: 0,
    fetchImpl: (async () => {
      calls += 1
      return { ok: true, json: async () => ({ title: "x" }) }
    }) as unknown as typeof fetch
  })
  document.dispatch("pointerover", { target: external, pointerType: "mouse" })
  document.dispatch("pointerover", { target: optedOut, pointerType: "mouse" })
  document.dispatch("pointerover", { target: external, pointerType: "touch" })
  await nextTurn()
  assert.equal(calls, 0)
  stop()
})
