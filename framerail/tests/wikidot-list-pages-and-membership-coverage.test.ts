/* eslint-disable no-script-url -- Wikidot membership markup uses javascript:; no-op links and handlers */
import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, test } from "node:test"

import { installListPagesPagination } from "../src/lib/wikidot/wikidot-list-pages.ts"
import {
  membershipEmailInvitationCongratulationsHtml,
  performWikidotMembershipAction,
  planWikidotJoinActionBindings,
  wikidotMembershipActions
} from "../src/lib/wikidot/wikidot-membership-actions.ts"

type Listener = (event: Record<string, unknown>) => void

class FakeNode {
  parentNode: FakeNode | null = null
  childNodes: FakeNode[] = []
  ownerDocument: FakeDocument

  constructor(ownerDocument: FakeDocument) {
    this.ownerDocument = ownerDocument
  }

  get parentElement(): FakeElement | null {
    return this.parentNode instanceof FakeElement ? this.parentNode : null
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
    next.parentNode?.removeChild(next)
    previous.parentNode = null
    this.childNodes[index] = next
    next.parentNode = this
    return next
  }
}

class FakeText extends FakeNode {
  textContent: string

  constructor(document: FakeDocument, text: string) {
    super(document)
    this.textContent = text
  }
}

const splitSelector = (selector: string): string[] => {
  const parts: string[] = []
  let current = ""
  let bracketDepth = 0
  let quote = ""
  const push = () => {
    if (current) parts.push(current)
    current = ""
  }
  for (const character of selector.trim()) {
    if (quote) {
      current += character
      if (character === quote) quote = ""
    } else if (character === '"' || character === "'") {
      quote = character
      current += character
    } else if (character === "[") {
      bracketDepth += 1
      current += character
    } else if (character === "]") {
      bracketDepth -= 1
      current += character
    } else if (bracketDepth === 0 && /\s/u.test(character)) {
      push()
    } else if (bracketDepth === 0 && character === ">") {
      push()
      parts.push(">")
    } else {
      current += character
    }
  }
  push()
  return parts
}

const stripAttributeSelectors = (part: string): string => {
  let result = ""
  let bracketDepth = 0
  let quote = ""
  for (const character of part) {
    if (quote) {
      if (character === quote) quote = ""
      continue
    }
    if (character === '"' || character === "'") {
      quote = character
      continue
    }
    if (character === "[") {
      bracketDepth += 1
      continue
    }
    if (character === "]") {
      if (bracketDepth > 0) bracketDepth -= 1
      continue
    }
    if (bracketDepth === 0) result += character
  }
  return result
}

const splitAlternatives = (selector: string): string[] => {
  const alternatives: string[] = []
  let current = ""
  let bracketDepth = 0
  let quote = ""
  for (const character of selector) {
    if (quote) {
      current += character
      if (character === quote) quote = ""
    } else if (character === '"' || character === "'") {
      quote = character
      current += character
    } else if (character === "[") {
      bracketDepth += 1
      current += character
    } else if (character === "]") {
      bracketDepth -= 1
      current += character
    } else if (character === "," && bracketDepth === 0) {
      alternatives.push(current)
      current = ""
    } else {
      current += character
    }
  }
  alternatives.push(current)
  return alternatives
}

class FakeElement extends FakeNode {
  readonly attributes: { name: string; value: string }[] = []
  readonly listeners = new Map<string, Listener[]>()
  readonly style: Record<string, string> = {}
  tagName: string
  textContent = ""
  innerHTML = ""
  value = ""
  type = ""
  private classValue = ""
  private readonly values = new Map<string, string>()

  constructor(document: FakeDocument, tagName: string) {
    super(document)
    this.tagName = tagName.toUpperCase()
  }

  append(...nodes: (FakeNode | string)[]): void {
    const previous = this.textContent
    super.append(...nodes)
    this.textContent =
      previous +
      nodes
        .map((node) =>
          node instanceof FakeText
            ? node.textContent
            : node instanceof FakeElement
              ? node.textContent
              : String(node)
        )
        .join("")
  }

  get className(): string {
    return this.classValue
  }

  set className(value: string) {
    this.classValue = value
    this.setAttribute("class", value)
  }

  setAttribute(name: string, value: string): void {
    const text = String(value)
    this.values.set(name, text)
    const existing = this.attributes.find((attribute) => attribute.name === name)
    if (existing) existing.value = text
    else this.attributes.push({ name, value: text })
    if (name === "class") this.classValue = text
  }

  getAttribute(name: string): string | null {
    return this.values.get(name) ?? null
  }

  hasAttribute(name: string): boolean {
    return this.values.has(name)
  }

  removeAttribute(name: string): void {
    this.values.delete(name)
    const index = this.attributes.findIndex((attribute) => attribute.name === name)
    if (index >= 0) this.attributes.splice(index, 1)
    if (name === "class") this.classValue = ""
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

  private matchesPart(part: string): boolean {
    if (part === "*") return true
    const structural = stripAttributeSelectors(part)
    const tag = /^([a-z][\w-]*)/iu.exec(structural)?.[1]
    if (tag && this.tagName.toLowerCase() !== tag.toLowerCase()) return false
    const id = /#([\w-]+)/u.exec(structural)?.[1]
    if (id && this.getAttribute("id") !== id) return false
    for (const match of structural.matchAll(/\.([\w-]+)/gu)) {
      if (!(this.getAttribute("class") ?? "").split(/\s+/u).includes(match[1])) {
        return false
      }
    }
    for (const match of part.matchAll(
      /\[([\w-]+)(?:([\^$*]?=)("[^"]*"|'[^']*'|[^\]]+))?\]/gu
    )) {
      const value = this.getAttribute(match[1])
      if (value === null) return false
      const expected = match[3]?.replace(/^("|')|("|')$/gu, "")
      if (match[2] === "=" && value !== expected) return false
      if (match[2] === "^=" && !value.startsWith(expected ?? "")) return false
    }
    return true
  }

  matches(selector: string): boolean {
    if (
      selector.startsWith(
        'div > a[href="javascript:;"][onclick="WIKIDOT.page.listeners.join'
      )
    ) {
      return (
        this.tagName === "A" &&
        this.getAttribute("href") === "javascript:;" &&
        this.getAttribute("onclick") ===
          "WIKIDOT.page.listeners.join(event, 'unified')" &&
        this.parentNode instanceof FakeElement &&
        this.parentNode.tagName === "DIV"
      )
    }
    return splitAlternatives(selector).some((alternative) => {
      const parts = splitSelector(alternative)
      if (parts.length === 0) return false
      // eslint-disable-next-line @typescript-eslint/no-this-alias -- traversal starts at the receiver
      let current: FakeElement | null = this
      let index = parts.length - 1
      if (!current.matchesPart(parts[index])) return false
      index -= 1
      while (index >= 0) {
        if (parts[index] === ">") {
          index -= 1
          current = current?.parentNode instanceof FakeElement ? current.parentNode : null
          if (!current?.matchesPart(parts[index])) return false
          index -= 1
          continue
        }
        let parent: FakeNode | null = current?.parentNode
        while (
          parent &&
          !(parent instanceof FakeElement && parent.matchesPart(parts[index]))
        ) {
          parent = parent.parentNode
        }
        if (!(parent instanceof FakeElement)) return false
        current = parent
        index -= 1
      }
      return true
    })
  }

  closest(selector: string): FakeElement | null {
    // eslint-disable-next-line @typescript-eslint/no-this-alias -- traversal starts at the receiver
    let current: FakeElement | null = this
    while (current) {
      if (current.matches(selector)) return current
      current = current.parentNode instanceof FakeElement ? current.parentNode : null
    }
    return null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const result: FakeElement[] = []
    const visit = (node: FakeNode) => {
      for (const child of node.childNodes) {
        if (child instanceof FakeElement) {
          if (child.matches(selector)) result.push(child)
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

  addEventListener(type: string, listener: Listener): void {
    const list = this.listeners.get(type) ?? []
    list.push(listener)
    this.listeners.set(type, list)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, event: Record<string, unknown> = {}): void {
    event.type = type
    event.target ??= this
    for (const listener of this.listeners.get(type) ?? []) listener(event)
  }

  focus(): void {
    this.ownerDocument.activeElement = this
  }
}

class FakeAnchorElement extends FakeElement {
  constructor(document: FakeDocument) {
    super(document, "a")
  }
}

class FakeTemplateElement extends FakeElement {
  content = {}

  constructor(document: FakeDocument) {
    super(document, "template")
  }
}

class FakeDocument extends FakeNode {
  readonly head: FakeElement
  readonly body: FakeElement
  readonly defaultView: FakeWindow
  readonly listeners = new Map<string, Listener[]>()
  activeElement: FakeElement | null = null
  cookie = ""

  constructor(url = "https://example.test/wiki") {
    super(undefined as unknown as FakeDocument)
    this.ownerDocument = this
    this.defaultView = new FakeWindow(this, url)
    this.head = new FakeElement(this, "head")
    this.body = new FakeElement(this, "body")
    this.append(this.head, this.body)
  }

  createElement(tagName: string): FakeElement {
    if (tagName.toLowerCase() === "a") return new FakeAnchorElement(this)
    if (tagName.toLowerCase() === "template") return new FakeTemplateElement(this)
    return new FakeElement(this, tagName)
  }

  createTextNode(value: string): FakeText {
    return new FakeText(this, value)
  }

  adoptNode<T extends FakeNode>(node: T): T {
    const adopt = (current: FakeNode) => {
      current.ownerDocument = this
      for (const child of current.childNodes) adopt(child)
    }
    adopt(node)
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
    const list = this.listeners.get(type) ?? []
    list.push(listener)
    this.listeners.set(type, list)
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

class FakeMouseEvent {
  readonly button: number
  readonly ctrlKey: boolean
  readonly metaKey: boolean
  readonly shiftKey: boolean
  readonly altKey: boolean
  readonly target: FakeElement
  defaultPrevented: boolean

  constructor(target: FakeElement, options: Partial<FakeMouseEvent> = {}) {
    this.button = options.button ?? 0
    this.ctrlKey = options.ctrlKey ?? false
    this.metaKey = options.metaKey ?? false
    this.shiftKey = options.shiftKey ?? false
    this.altKey = options.altKey ?? false
    this.target = target
    this.defaultPrevented = options.defaultPrevented ?? false
  }

  preventDefault(): void {
    this.defaultPrevented = true
  }
}

class FakeWindow {
  WIKIDOT?: {
    modules?: { ListPagesModule?: { init?: (box?: unknown) => unknown } }
  }
  readonly URL = URL
  readonly Set = Set
  readonly Element = FakeElement
  readonly HTMLElement = FakeElement
  readonly HTMLAnchorElement = FakeAnchorElement
  readonly MouseEvent = FakeMouseEvent
  readonly AbortController = AbortController
  readonly document: FakeDocument
  readonly history = {
    calls: [] as { kind: string; url: string }[],
    fail: false,
    replaceState: (state: unknown, _title: string, url: string) => {
      if (this.history.fail) throw new Error("history unavailable")
      this.history.calls.push({ kind: "replace", url })
      void state
    },
    pushState: (state: unknown, _title: string, url: string) => {
      if (this.history.fail) throw new Error("history unavailable")
      this.history.calls.push({ kind: "push", url })
      void state
    }
  }
  readonly listeners = new Map<string, Listener[]>()
  readonly location: {
    href: string
    readonly origin: string
    assign: (value: string) => void
  }
  scrollX = 13
  scrollY = 29
  fetch: (input: string, init?: RequestInit) => Promise<unknown> = async () => ({
    ok: true,
    text: async () => ""
  })
  DOMParser = class {
    parseFromString(): FakeDocument {
      return new FakeDocument()
    }
  }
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
    const list = this.listeners.get(type) ?? []
    list.push(listener)
    this.listeners.set(type, list)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string): void {
    for (const listener of this.listeners.get(type) ?? []) listener({ type })
  }
}

type ListPagesRoot = Parameters<typeof installListPagesPagination>[0]
const makeRoot = (
  options: { empty?: boolean; url?: string; route?: boolean; cookie?: boolean } = {}
): {
  root: FakeWindow
  document: FakeDocument
  box: FakeElement
  link: FakeAnchorElement
} => {
  const document = new FakeDocument(options.url)
  const box = document.createElement("div")
  box.setAttribute("class", "list-pages-box")
  box.setAttribute("data-lp-id", "one")
  box.setAttribute("data-lp-page", "page")
  box.setAttribute("data-lp-generation", "generation")
  box.setAttribute("data-lp-key", "p")
  if (options.route !== false) box.setAttribute("data-lp-route", "wiki")
  const pager = document.createElement("div")
  pager.setAttribute("class", "pager")
  pager.setAttribute("data-lp-key", "p")
  const item = document.createElement("span")
  const link = document.createElement("a") as FakeAnchorElement
  link.setAttribute("href", "/wiki/p/2")
  link.textContent = "2"
  item.appendChild(link)
  pager.appendChild(item)
  box.appendChild(pager)
  if (!options.empty) document.body.appendChild(box)
  document.cookie =
    options.cookie === false ? "" : "other=value; wikidot_token7=token=with=equals"
  return { root: document.defaultView, document, box, link }
}

const validAction = (type: "join" | "application" | "password" | "invitation") => ({
  type,
  page_id: 42,
  revision_id: 9,
  index: 0,
  fingerprint: "0123456789abcdef0123456789abcdef"
})

type MembershipAction = Parameters<typeof performWikidotMembershipAction>[1]
type MembershipRuntime = Parameters<typeof performWikidotMembershipAction>[2]

const performAction = (
  element: FakeElement,
  action: MembershipAction,
  runtime: MembershipRuntime
) => performWikidotMembershipAction(element as unknown as HTMLElement, action, runtime)

const planJoinBindings = (candidates: FakeElement[], actions: MembershipAction[]) =>
  planWikidotJoinActionBindings(candidates as unknown as HTMLElement[], actions)

const membershipActions = (
  root: FakeElement,
  parameters: Parameters<typeof wikidotMembershipActions>[1]
) => wikidotMembershipActions(root as unknown as HTMLElement, parameters)

let originalSetTimeout: typeof setTimeout
let originalClearTimeout: typeof clearTimeout
let fakeTimers: (() => void)[]

describe("list-pages pagination", () => {
  beforeEach(() => {
    originalSetTimeout = globalThis.setTimeout
    originalClearTimeout = globalThis.clearTimeout
    fakeTimers = []
  })

  afterEach(() => {
    globalThis.setTimeout = originalSetTimeout
    globalThis.clearTimeout = originalClearTimeout
  })

  test("fails closed when required browser APIs or list boxes are missing", () => {
    const missing = { history: null, document: null } as unknown as ListPagesRoot
    assert.doesNotThrow(() => installListPagesPagination(missing)())
    const empty = makeRoot({ empty: true })
    assert.doesNotThrow(() =>
      installListPagesPagination(empty.root as unknown as ListPagesRoot)()
    )
  })

  test("rewrites paginator links and preserves only safe relations", () => {
    const { root, document, link } = makeRoot()
    const second = document.createElement("a") as FakeAnchorElement
    second.setAttribute("href", "/other/p/3")
    second.setAttribute("rel", "nofollow alternate")
    const pager = document.querySelector(".pager")
    pager?.appendChild(second)
    const noKey = document.createElement("a") as FakeAnchorElement
    noKey.setAttribute("href", "https://foreign.test/wiki/p/4")
    pager?.appendChild(noKey)
    const bad = document.createElement("a") as FakeAnchorElement
    bad.setAttribute("href", "/wiki/p/0")
    pager?.appendChild(bad)
    const explicit = document.createElement("a") as FakeAnchorElement
    explicit.setAttribute("href", "/old")
    explicit.setAttribute("data-lp-link-key", "p")
    explicit.setAttribute("data-lp-link-value", "5")
    pager?.appendChild(explicit)
    const invalid = document.createElement("a") as FakeAnchorElement
    invalid.setAttribute("href", "http://[")
    pager?.appendChild(invalid)
    const throwing = document.createElement("a") as FakeAnchorElement
    throwing.setAttribute("href", "/wiki/p/6")
    Object.defineProperty(throwing, "href", {
      configurable: true,
      get: () => {
        throw new Error("broken href")
      }
    })
    pager?.appendChild(throwing)
    const noValue = document.createElement("a") as FakeAnchorElement
    noValue.setAttribute("href", "/old")
    noValue.setAttribute("data-lp-link-key", "p")
    pager?.appendChild(noValue)
    const otherKey = document.createElement("a") as FakeAnchorElement
    otherKey.setAttribute("href", "/old")
    otherKey.setAttribute("data-lp-link-key", "q")
    otherKey.setAttribute("data-lp-link-value", "3")
    pager?.appendChild(otherKey)
    const ambiguous = document.createElement("a") as FakeAnchorElement
    ambiguous.setAttribute("href", "/wiki/p/2/p/3")
    pager?.appendChild(ambiguous)
    const incomplete = document.createElement("a") as FakeAnchorElement
    incomplete.setAttribute("href", "/wiki/p")
    pager?.appendChild(incomplete)
    const stop = installListPagesPagination(root as unknown as ListPagesRoot)
    assert.equal(link.getAttribute("href"), "/wiki/p/2")
    assert.equal(link.getAttribute("data-lp-link-key"), "p")
    assert.equal(link.getAttribute("data-lp-link-value"), "2")
    assert.equal(second.getAttribute("href"), "/wiki/p/3")
    assert.equal(second.getAttribute("rel"), "alternate")
    assert.equal(explicit.getAttribute("href"), "/wiki/p/5")
    assert.equal(noKey.getAttribute("data-lp-link-key"), null)
    assert.equal(bad.getAttribute("data-lp-link-key"), null)
    assert.equal(invalid.getAttribute("data-lp-link-key"), null)
    assert.equal(throwing.getAttribute("data-lp-link-key"), null)
    assert.equal(noValue.getAttribute("href"), "/old")
    assert.equal(otherKey.getAttribute("href"), "/wiki/q/3")
    assert.equal(ambiguous.getAttribute("data-lp-link-key"), null)
    assert.equal(incomplete.getAttribute("data-lp-link-key"), null)
    stop()
  })

  test("adds nofollow when rewritten links contain multiple page patterns and root routes", () => {
    const nested = makeRoot({ url: "https://example.test/wiki/p/2/p/3" })
    const nestedStop = installListPagesPagination(nested.root as unknown as ListPagesRoot)
    assert.equal(nested.link.getAttribute("rel"), "nofollow")
    assert.equal(nested.link.getAttribute("href"), "/wiki/p/2/p/2")
    nestedStop()

    const root = makeRoot({ url: "https://example.test/" })
    const rootStop = installListPagesPagination(root.root as unknown as ListPagesRoot)
    assert.equal(root.link.getAttribute("href"), "/wiki/p/2")
    rootStop()
  })

  test("loads safe pages, initializes modules, focuses the current pager item, and cleans up", async () => {
    const { root, document, box, link } = makeRoot()
    const incoming = makeRoot().document
    const current = incoming.querySelector(".pager")
    const selected = incoming.createElement("a") as FakeAnchorElement
    selected.setAttribute("class", "current")
    selected.textContent = "2"
    current?.appendChild(selected)
    document.activeElement = link
    root.DOMParser = class {
      parseFromString(): FakeDocument {
        return incoming
      }
    }
    let initialized = 0
    root.WIKIDOT = { modules: { ListPagesModule: { init: () => (initialized += 1) } } }
    root.fetch = async () => ({ ok: true, text: async () => "safe" })
    const stop = installListPagesPagination(root as unknown as ListPagesRoot)
    const event = new FakeMouseEvent(link)
    document.dispatch("click", event as unknown as Record<string, unknown>)
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(event.defaultPrevented, true)
    assert.equal(document.querySelectorAll(".list-pages-box[data-lp-id]").length, 1)
    assert.equal(root.history.calls.at(-1)?.kind, "push")
    assert.equal(
      document.querySelector(".list-pages-status")?.textContent,
      "Page loaded."
    )
    assert.equal(initialized, 1)
    assert.equal(selected.getAttribute("tabindex"), "-1")
    assert.equal(document.activeElement, selected)
    assert.equal(box.parentNode, null)
    stop()
    stop()
    assert.equal(document.querySelectorAll("style").length, 0)
    assert.equal(document.querySelectorAll(".list-pages-status").length, 0)
  })

  test("handles invalid clicks, busy clicks, unsafe content, and response failures", async () => {
    const { root, document, link } = makeRoot()
    const incoming = makeRoot().document
    const nested = incoming.createElement("div")
    nested.setAttribute("class", "list-pages-box")
    incoming.querySelector(".list-pages-box")?.appendChild(nested)
    root.DOMParser = class {
      parseFromString(): FakeDocument {
        return incoming
      }
    }
    root.fetch = async () => ({ ok: true, text: async () => "unsafe" })
    const stop = installListPagesPagination(root as unknown as ListPagesRoot)
    const dispatch = (event: FakeMouseEvent) =>
      document.dispatch("click", event as unknown as Record<string, unknown>)
    dispatch(new FakeMouseEvent(link, { ctrlKey: true }))
    dispatch(new FakeMouseEvent(link, { button: 1 }))
    link.setAttribute("download", "")
    dispatch(new FakeMouseEvent(link))
    link.removeAttribute("download")
    link.setAttribute("target", "_blank")
    dispatch(new FakeMouseEvent(link))
    link.removeAttribute("target")
    document.cookie = ""
    dispatch(new FakeMouseEvent(link))
    document.cookie = "wikidot_token7=token"
    const first = new FakeMouseEvent(link)
    dispatch(first)
    const second = new FakeMouseEvent(link)
    dispatch(second)
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(root.location.href, "https://example.test/wiki/p/2")
    assert.equal(first.defaultPrevented, true)
    assert.equal(second.defaultPrevented, true)
    stop()

    const failed = makeRoot()
    let attempts = 0
    failed.root.fetch = async () => {
      attempts += 1
      return { ok: false, status: 503, text: async () => "" }
    }
    const failedStop = installListPagesPagination(failed.root as unknown as ListPagesRoot)
    failed.document.dispatch(
      "click",
      new FakeMouseEvent(failed.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    const status = failed.document.querySelector(".list-pages-status")
    assert.equal(
      status?.textContent,
      "Could not load this page. Retry Open page normally"
    )
    assert.equal(failed.document.querySelector("button")?.textContent, "Retry")
    assert.equal(
      failed.document.querySelector(".list-pages-status a")?.textContent,
      "Open page normally"
    )
    failed.document.querySelector("button")?.dispatch("click", {})
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(attempts, 2)
    assert.equal(
      failed.document.querySelector(".list-pages-status")?.textContent,
      "Could not load this page. Retry Open page normally"
    )
    failedStop()
  })

  test("reports fetch rejection, text rejection, parser mismatch, history failure, watchdog, and popstate", async () => {
    const installFakeTimers = () => {
      globalThis.setTimeout = ((callback: () => void) => {
        fakeTimers.push(callback)
        return fakeTimers.length as unknown as ReturnType<typeof setTimeout>
      }) as typeof setTimeout
      globalThis.clearTimeout = (() => undefined) as typeof clearTimeout
    }
    installFakeTimers()
    const rejected = makeRoot()
    rejected.root.fetch = async () => {
      throw new Error("network")
    }
    const rejectedStop = installListPagesPagination(
      rejected.root as unknown as ListPagesRoot
    )
    rejected.document.dispatch(
      "click",
      new FakeMouseEvent(rejected.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.match(
      rejected.document.querySelector(".list-pages-status")?.textContent ?? "",
      /Could not load/u
    )
    rejectedStop()

    const textFailure = makeRoot()
    textFailure.root.fetch = async () => ({
      ok: true,
      text: async () => {
        throw new Error("body")
      }
    })
    const textStop = installListPagesPagination(
      textFailure.root as unknown as ListPagesRoot
    )
    textFailure.document.dispatch(
      "click",
      new FakeMouseEvent(textFailure.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.match(
      textFailure.document.querySelector(".list-pages-status")?.textContent ?? "",
      /Could not load/u
    )
    textStop()

    const mismatch = makeRoot()
    mismatch.root.fetch = async () => ({ ok: true, text: async () => "body" })
    mismatch.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return makeRoot({ empty: true }).document
      }
    }
    const mismatchStop = installListPagesPagination(
      mismatch.root as unknown as ListPagesRoot
    )
    mismatch.document.dispatch(
      "click",
      new FakeMouseEvent(mismatch.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(mismatch.root.location.href, "https://example.test/wiki/p/2")
    mismatchStop()

    const historyFailure = makeRoot()
    historyFailure.root.history.fail = true
    assert.equal(
      installListPagesPagination(
        historyFailure.root as unknown as ListPagesRoot
      ) instanceof Function,
      true
    )

    const metadataMismatch = makeRoot()
    const wrongGeneration = makeRoot().document
    wrongGeneration
      .querySelector(".list-pages-box")
      ?.setAttribute("data-lp-generation", "wrong")
    metadataMismatch.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return wrongGeneration
      }
    }
    metadataMismatch.root.fetch = async () => ({ ok: true, text: async () => "body" })
    const metadataStop = installListPagesPagination(
      metadataMismatch.root as unknown as ListPagesRoot
    )
    metadataMismatch.document.dispatch(
      "click",
      new FakeMouseEvent(metadataMismatch.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(metadataMismatch.root.location.href, "https://example.test/wiki/p/2")
    metadataStop()

    const moduleFailure = makeRoot()
    const moduleResponse = makeRoot().document
    moduleFailure.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return moduleResponse
      }
    }
    moduleFailure.root.WIKIDOT = {
      modules: {
        ListPagesModule: {
          init: () => {
            throw new Error("init")
          }
        }
      }
    }
    moduleFailure.root.fetch = async () => ({ ok: true, text: async () => "body" })
    const moduleStop = installListPagesPagination(
      moduleFailure.root as unknown as ListPagesRoot
    )
    moduleFailure.document.dispatch(
      "click",
      new FakeMouseEvent(moduleFailure.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(
      moduleFailure.document.querySelector(".list-pages-status")?.textContent,
      "Page loaded."
    )
    moduleStop()

    const commitHistoryFailure = makeRoot()
    const commitResponse = makeRoot().document
    commitHistoryFailure.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return commitResponse
      }
    }
    commitHistoryFailure.root.fetch = async () => ({ ok: true, text: async () => "body" })
    const commitStop = installListPagesPagination(
      commitHistoryFailure.root as unknown as ListPagesRoot
    )
    commitHistoryFailure.root.history.fail = true
    commitHistoryFailure.document.dispatch(
      "click",
      new FakeMouseEvent(commitHistoryFailure.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(commitHistoryFailure.root.location.href, "https://example.test/wiki/p/2")
    commitStop()

    const invalidHref = makeRoot()
    Object.defineProperty(invalidHref.link, "href", {
      configurable: true,
      get: () => "%"
    })
    const invalidStop = installListPagesPagination(
      invalidHref.root as unknown as ListPagesRoot
    )
    invalidHref.document.dispatch(
      "click",
      new FakeMouseEvent(invalidHref.link) as unknown as Record<string, unknown>
    )
    invalidStop()

    const watchdog = makeRoot()
    watchdog.root.fetch = () => new Promise(() => undefined)
    const watchdogStop = installListPagesPagination(
      watchdog.root as unknown as ListPagesRoot
    )
    watchdog.document.dispatch(
      "click",
      new FakeMouseEvent(watchdog.link) as unknown as Record<string, unknown>
    )
    const timeoutCallback = fakeTimers.at(-1)
    assert.ok(timeoutCallback)
    timeoutCallback?.()
    const watchdogCallback = fakeTimers.at(-2)
    assert.ok(watchdogCallback)
    watchdogCallback?.()
    assert.match(
      watchdog.document.querySelector(".list-pages-status")?.textContent ?? "",
      /Could not load/u
    )
    watchdog.root.dispatch("popstate")
    assert.equal(watchdog.root.location.href, "https://example.test/wiki")
    watchdogStop()

    const staleWatchdog = makeRoot()
    staleWatchdog.root.fetch = () => new Promise(() => undefined)
    const staleStop = installListPagesPagination(
      staleWatchdog.root as unknown as ListPagesRoot
    )
    staleWatchdog.document.dispatch(
      "click",
      new FakeMouseEvent(staleWatchdog.link) as unknown as Record<string, unknown>
    )
    const staleStatus = staleWatchdog.document.querySelector(".list-pages-status")
    const staleCallback = fakeTimers.at(-2)
    assert.ok(staleCallback)
    staleStop()
    staleCallback?.()
    assert.equal(staleStatus?.textContent, "Loading page…")
    assert.equal(staleWatchdog.root.location.href, "https://example.test/wiki")
  })

  test("rejects unsafe event handlers and forbidden classes while allowing the user-info handler", async () => {
    const cases = [
      ["script", "", ""],
      ["div", "", "onclick=alert"],
      ["a", "", "WIKIDOT.page.listeners.userInfo(42); return false;"],
      ["div", "foldable-list-container", ""],
      ["div", "safe", ""]
    ] as const
    for (const [tag, className, onclick] of cases) {
      const { root, document, link } = makeRoot()
      const incoming = makeRoot().document
      const incomingBox = incoming.querySelector(".list-pages-box")
      const unsafe = incoming.createElement(tag)
      if (className) unsafe.setAttribute("class", className)
      if (onclick) unsafe.setAttribute("onclick", onclick)
      incomingBox?.appendChild(unsafe)
      root.DOMParser = class {
        parseFromString(): FakeDocument {
          return incoming
        }
      }
      root.fetch = async () => ({ ok: true, text: async () => "body" })
      const stop = installListPagesPagination(root as unknown as ListPagesRoot)
      document.dispatch(
        "click",
        new FakeMouseEvent(link) as unknown as Record<string, unknown>
      )
      await Promise.resolve()
      await Promise.resolve()
      if ((tag === "div" && className === "safe") || onclick.includes("userInfo")) {
        assert.equal(root.history.calls.at(-1)?.kind, "push")
      } else assert.equal(root.location.href, "https://example.test/wiki/p/2")
      stop()
    }
  })

  test("ignores clicks outside list boxes, malformed links, and missing box metadata", async () => {
    const { root, document, link } = makeRoot()
    const stop = installListPagesPagination(root as unknown as ListPagesRoot)
    const dispatch = (target: unknown) => {
      const event = new FakeMouseEvent(link, {})
      Object.defineProperty(event, "target", { configurable: true, value: target })
      document.dispatch("click", event as unknown as Record<string, unknown>)
      return event
    }
    const textEvent = dispatch(new FakeText(document, "text"))
    assert.equal(textEvent.defaultPrevented, false)
    const span = document.createElement("span")
    document.body.appendChild(span)
    assert.equal(dispatch(span).defaultPrevented, false)

    const pager = document.querySelector(".pager")
    const outside = document.createElement("div")
    outside.setAttribute("class", "pager")
    outside.setAttribute("data-lp-key", "p")
    const outsideLink = document.createElement("a") as FakeAnchorElement
    outsideLink.setAttribute("href", "/wiki/p/2")
    outside.appendChild(outsideLink)
    document.body.appendChild(outside)
    const outsideEvent = dispatch(outsideLink)
    assert.equal(outsideEvent.defaultPrevented, false)
    outside.removeChild(outsideLink)
    outside.parentNode?.removeChild(outside)

    const inner = document.createElement("div")
    const wrapper = document.createElement("div")
    inner.appendChild(wrapper)
    const deepLink = document.createElement("a") as FakeAnchorElement
    deepLink.setAttribute("href", "/wiki/p/2")
    wrapper.appendChild(deepLink)
    pager?.appendChild(inner)
    assert.equal(dispatch(deepLink).defaultPrevented, false)
    pager?.removeChild(inner)

    const foreign = document.createElement("a") as FakeAnchorElement
    foreign.setAttribute("href", "https://foreign.test/wiki/p/2")
    document.querySelector(".pager span")?.appendChild(foreign)
    assert.equal(dispatch(foreign).defaultPrevented, false)
    foreign.parentNode?.removeChild(foreign)

    const ambiguous = document.createElement("a") as FakeAnchorElement
    ambiguous.setAttribute("href", "/wiki/p/2/p/3")
    document.querySelector(".pager span")?.appendChild(ambiguous)
    assert.equal(dispatch(ambiguous).defaultPrevented, false)
    ambiguous.parentNode?.removeChild(ambiguous)

    link.parentNode?.parentNode?.removeChild(link.parentNode)
    stop()

    const anonymous = makeRoot()
    anonymous.box.removeAttribute("data-lp-key")
    const anonymousStop = installListPagesPagination(
      anonymous.root as unknown as ListPagesRoot
    )
    anonymous.document.dispatch(
      "click",
      new FakeMouseEvent(anonymous.link) as unknown as Record<string, unknown>
    )
    assert.equal(anonymous.root.location.href, "https://example.test/wiki")
    anonymousStop()
  })

  test("rejects duplicate or mismatched list boxes and handles missing routes", async () => {
    const duplicate = makeRoot()
    const duplicateBox = duplicate.document.createElement("div")
    duplicateBox.setAttribute("class", "list-pages-box")
    duplicateBox.setAttribute("data-lp-id", "one")
    duplicateBox.setAttribute("data-lp-page", "page")
    duplicateBox.setAttribute("data-lp-generation", "generation")
    duplicateBox.setAttribute("data-lp-key", "p")
    duplicateBox.setAttribute("data-lp-route", "wiki")
    duplicate.document.body.appendChild(duplicateBox)
    duplicate.root.fetch = async () => ({ ok: true, text: async () => "body" })
    duplicate.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return makeRoot().document
      }
    }
    const duplicateStop = installListPagesPagination(
      duplicate.root as unknown as ListPagesRoot
    )
    duplicate.document.dispatch(
      "click",
      new FakeMouseEvent(duplicate.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(duplicate.root.location.href, "https://example.test/wiki/p/2")
    duplicateStop()

    const mismatched = makeRoot()
    const wrongId = makeRoot().document
    wrongId.querySelector(".list-pages-box")?.setAttribute("data-lp-id", "other")
    mismatched.root.fetch = async () => ({ ok: true, text: async () => "body" })
    mismatched.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return wrongId
      }
    }
    const mismatchedStop = installListPagesPagination(
      mismatched.root as unknown as ListPagesRoot
    )
    mismatched.document.dispatch(
      "click",
      new FakeMouseEvent(mismatched.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(mismatched.root.location.href, "https://example.test/wiki/p/2")
    mismatchedStop()

    const routed = makeRoot({ route: false })
    routed.root.fetch = async () => ({ ok: true, text: async () => "body" })
    routed.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return makeRoot({ route: false }).document
      }
    }
    const routedStop = installListPagesPagination(routed.root as unknown as ListPagesRoot)
    routed.document.dispatch(
      "click",
      new FakeMouseEvent(routed.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(routed.root.history.calls.at(-1)?.kind, "push")
    routedStop()
  })

  test("ignores stale fetch, text, and rejection settlements", async () => {
    const staleFetch = makeRoot()
    let resolveFetch:
      ((value: { ok: boolean; text: () => Promise<string> }) => void) | undefined
    staleFetch.root.fetch = () =>
      new Promise((resolve) => {
        resolveFetch = resolve
      })
    const staleFetchStop = installListPagesPagination(
      staleFetch.root as unknown as ListPagesRoot
    )
    staleFetch.document.dispatch(
      "click",
      new FakeMouseEvent(staleFetch.link) as unknown as Record<string, unknown>
    )
    staleFetchStop()
    resolveFetch?.({ ok: true, text: async () => "body" })
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(staleFetch.root.location.href, "https://example.test/wiki")

    const staleReject = makeRoot()
    let rejectFetch: ((error: Error) => void) | undefined
    staleReject.root.fetch = () =>
      new Promise((_resolve, reject) => {
        rejectFetch = reject
      })
    const staleRejectStop = installListPagesPagination(
      staleReject.root as unknown as ListPagesRoot
    )
    staleReject.document.dispatch(
      "click",
      new FakeMouseEvent(staleReject.link) as unknown as Record<string, unknown>
    )
    staleRejectStop()
    rejectFetch?.(new Error("late failure"))
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(staleReject.root.location.href, "https://example.test/wiki")

    const staleText = makeRoot()
    staleText.root.fetch = async () => ({
      ok: true,
      text: async () => {
        await Promise.resolve()
        await Promise.resolve()
        return "body"
      }
    })
    staleText.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return makeRoot().document
      }
    }
    const staleTextStop = installListPagesPagination(
      staleText.root as unknown as ListPagesRoot
    )
    staleText.document.dispatch(
      "click",
      new FakeMouseEvent(staleText.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    await Promise.resolve()
    staleTextStop()
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(staleText.root.location.href, "https://example.test/wiki")

    const staleTextReject = makeRoot()
    staleTextReject.root.fetch = async () => ({
      ok: true,
      text: async () => {
        await Promise.resolve()
        throw new Error("late body")
      }
    })
    const staleTextRejectStop = installListPagesPagination(
      staleTextReject.root as unknown as ListPagesRoot
    )
    staleTextReject.document.dispatch(
      "click",
      new FakeMouseEvent(staleTextReject.link) as unknown as Record<string, unknown>
    )
    await Promise.resolve()
    staleTextRejectStop()
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(staleTextReject.root.location.href, "https://example.test/wiki")
  })

  test("skips pager anchors without keys and handles missing document cookies", () => {
    const missingKey = makeRoot()
    const pager = missingKey.document.querySelector(".pager")
    pager?.removeAttribute("data-lp-key")
    const anchor = missingKey.document.createElement("a") as FakeAnchorElement
    anchor.setAttribute("href", "/wiki/p/2")
    pager?.appendChild(anchor)
    const originalQuery = missingKey.document.querySelectorAll.bind(missingKey.document)
    missingKey.document.querySelectorAll = ((selector: string) => {
      if (selector.includes(".pager[data-lp-key] a[href]")) return [anchor]
      return originalQuery(selector)
    }) as typeof missingKey.document.querySelectorAll
    const stop = installListPagesPagination(missingKey.root as unknown as ListPagesRoot)
    assert.equal(anchor.getAttribute("href"), "/wiki/p/2")
    assert.equal(anchor.getAttribute("data-lp-link-key"), null)
    stop()

    const noDocument = makeRoot()
    const originalDocument = noDocument.document
    const noDocumentStop = installListPagesPagination(
      noDocument.root as unknown as ListPagesRoot
    )
    ;(noDocument.root as unknown as { document: FakeDocument | null }).document = null
    const event = new FakeMouseEvent(noDocument.link)
    originalDocument.dispatch("click", event as unknown as Record<string, unknown>)
    assert.equal(event.defaultPrevented, false)
    ;(noDocument.root as unknown as { document: FakeDocument | null }).document =
      originalDocument
    noDocumentStop()
  })

  test("falls back when route rewriting has no same-origin base", async () => {
    const root = makeRoot()
    let resolveFetch:
      ((value: { ok: boolean; text: () => Promise<string> }) => void) | undefined
    root.root.fetch = () =>
      new Promise((resolve) => {
        resolveFetch = resolve
      })
    root.root.DOMParser = class {
      parseFromString(): FakeDocument {
        return makeRoot().document
      }
    }
    const stop = installListPagesPagination(root.root as unknown as ListPagesRoot)
    root.document.dispatch(
      "click",
      new FakeMouseEvent(root.link) as unknown as Record<string, unknown>
    )
    ;(root.root as unknown as { location: unknown }).location = {
      href: "http://[",
      origin: "",
      assign: () => undefined
    }
    resolveFetch?.({ ok: true, text: async () => "body" })
    await Promise.resolve()
    await Promise.resolve()
    assert.equal(root.root.history.calls.at(-1)?.kind, "push")
    stop()
  })
})

describe("membership actions", () => {
  test("escapes invitation congratulations output and validates exact join bindings", () => {
    const html = membershipEmailInvitationCongratulationsHtml("<x>&\"'", "a&b")
    assert.match(html, /&lt;x&gt;&amp;&quot;&#39;/u)
    assert.match(html, /a&amp;b\.wikidot\.com/u)
    const candidateDocument = new FakeDocument()
    const candidateContainer = new FakeElement(candidateDocument, "div")
    const candidate = new FakeElement(candidateDocument, "a")
    candidate.setAttribute("href", "javascript:;")
    candidate.setAttribute("onclick", "WIKIDOT.page.listeners.join(event, 'unified')")
    candidateContainer.appendChild(candidate)
    const action = validAction("join")
    assert.equal(
      candidate.matches(
        `div > a[href="javascript:;"][onclick="WIKIDOT.page.listeners.join(event, 'unified')"]`
      ),
      true
    )
    assert.deepEqual(planJoinBindings([candidate], [action]), [[candidate, action]])
    assert.deepEqual(planJoinBindings([], [action]), [])
    assert.deepEqual(planJoinBindings([candidate], [{ ...action, type: "password" }]), [])
    assert.deepEqual(
      planJoinBindings([candidate], [{ ...action, fingerprint: "bad" }]),
      []
    )
    const lookalike = new FakeElement(new FakeDocument(), "a")
    assert.equal(
      lookalike.matches(
        `div > a[href="javascript:;"][onclick="WIKIDOT.page.listeners.join(event, 'unified')"]`
      ),
      false
    )
    assert.deepEqual(planJoinBindings([lookalike], [action]), [])
  })

  test("performs every action branch, returns server errors, and always clears busy state", async () => {
    const fingerprint = validAction("join").fingerprint
    const join = new FakeElement(new FakeDocument(), "a")
    const calls: unknown[] = []
    let reload: unknown
    assert.equal(
      await performAction(join, validAction("join"), {
        join: (...args) => {
          calls.push(args)
          return "joined"
        },
        reload: (result) => {
          reload = result
          return undefined
        }
      }),
      true
    )
    assert.equal(reload, "joined")
    assert.equal(join.getAttribute("aria-busy"), null)
    assert.deepEqual(calls[0], [42, 9, 0, fingerprint])
    assert.equal(await performAction(join, validAction("join"), {}), false)
    assert.equal(
      await performAction(
        join,
        { ...validAction("join"), page_id: 0 },
        { join: () => undefined }
      ),
      false
    )

    const apply = new FakeElement(new FakeDocument(), "button")
    const form = new FakeElement(apply.ownerDocument, "div")
    form.setAttribute("id", "membership-by-apply-form")
    const comment = new FakeElement(apply.ownerDocument, "textarea")
    comment.setAttribute("name", "comment")
    comment.value = "hello"
    form.appendChild(comment)
    apply.closest = (selector: string) =>
      selector === "#membership-by-apply-form" ? form : null
    const errors: unknown[] = []
    assert.equal(
      await performAction(apply, validAction("application"), {
        application: (...args) => {
          calls.push(args)
          return "no_text"
        },
        error: (error) => {
          errors.push(error)
        }
      }),
      true
    )
    assert.match((errors[0] as Error).message, /write something/u)
    assert.deepEqual(calls.at(-1), [42, 9, 0, fingerprint, "hello"])

    const applyNoForm = new FakeElement(new FakeDocument(), "button")
    assert.equal(
      await performAction(applyNoForm, validAction("application"), {
        application: (...args) => {
          calls.push(args)
        },
        reload: () => undefined
      }),
      true
    )
    assert.deepEqual(calls.at(-1), [42, 9, 0, fingerprint, ""])
    const applyEmptyForm = new FakeElement(new FakeDocument(), "button")
    const emptyApplyForm = new FakeElement(applyEmptyForm.ownerDocument, "div")
    applyEmptyForm.closest = (selector: string) =>
      selector === "#membership-by-apply-form" ? emptyApplyForm : null
    assert.equal(
      await performAction(applyEmptyForm, validAction("application"), {
        application: (...args) => {
          calls.push(args)
        },
        reload: () => undefined
      }),
      true
    )
    assert.deepEqual(calls.at(-1), [42, 9, 0, fingerprint, ""])

    const password = new FakeElement(new FakeDocument(), "button")
    const passwordForm = new FakeElement(password.ownerDocument, "div")
    const input = new FakeElement(password.ownerDocument, "input")
    input.setAttribute("name", "password")
    input.value = "secret"
    passwordForm.appendChild(input)
    const passwordBox = new FakeElement(password.ownerDocument, "div")
    const error = new FakeElement(password.ownerDocument, "span")
    error.setAttribute("id", "mbp-error")
    error.style.display = "none"
    passwordBox.appendChild(error)
    password.closest = (selector: string) =>
      selector === "#membership-by-password-form"
        ? passwordForm
        : selector === "#membership-by-password-box"
          ? passwordBox
          : null
    assert.equal(
      await performAction(password, validAction("password"), {
        password: (...args) => {
          calls.push(args)
          return "wrong_password"
        }
      }),
      true
    )
    assert.equal(error.style.display, "")
    assert.deepEqual(calls.at(-1), [42, 9, 0, fingerprint, "secret"])

    const passwordNoForm = new FakeElement(new FakeDocument(), "button")
    assert.equal(
      await performAction(passwordNoForm, validAction("password"), {
        password: (...args) => {
          calls.push(args)
          return "ok"
        },
        reload: () => undefined
      }),
      true
    )
    assert.deepEqual(calls.at(-1), [42, 9, 0, fingerprint, ""])
    const passwordEmptyForm = new FakeElement(new FakeDocument(), "button")
    const emptyPasswordForm = new FakeElement(passwordEmptyForm.ownerDocument, "div")
    passwordEmptyForm.closest = (selector: string) =>
      selector === "#membership-by-password-form" ? emptyPasswordForm : null
    assert.equal(
      await performAction(passwordEmptyForm, validAction("password"), {
        password: (...args) => {
          calls.push(args)
          return "ok"
        },
        reload: () => undefined
      }),
      true
    )
    assert.deepEqual(calls.at(-1), [42, 9, 0, fingerprint, ""])

    const invitation = new FakeElement(new FakeDocument(), "a")
    const invitationBox = new FakeElement(invitation.ownerDocument, "div")
    invitation.closest = () => invitationBox
    assert.equal(
      await performAction(invitation, validAction("invitation"), {
        invitation: () => ({
          status: "accepted",
          site_name: "<site>",
          site_slug: "slug&x"
        })
      }),
      true
    )
    assert.match(invitationBox.innerHTML, /&lt;site&gt;/u)
    const invitationNoBox = new FakeElement(new FakeDocument(), "a")
    invitationNoBox.closest = () => null
    assert.equal(
      await performAction(invitationNoBox, validAction("invitation"), {
        invitation: () => ({ status: "accepted", site_name: "site", site_slug: "slug" })
      }),
      true
    )
    const invitationErrors: string[] = []
    for (const status of ["already_member", "unavailable"]) {
      assert.equal(
        await performAction(invitation, validAction("invitation"), {
          invitation: () => ({ status }),
          error: (error) => invitationErrors.push((error as Error).message)
        }),
        true
      )
    }
    assert.deepEqual(invitationErrors, [
      "You are already a member of this site.",
      "Sorry, no invitation can be found."
    ])
    assert.equal(
      await performAction(invitation, validAction("invitation"), {
        invitation: () => ({ status: "other" }),
        reload: () => undefined
      }),
      true
    )

    const throwing = new FakeElement(new FakeDocument(), "a")
    let thrown: unknown
    assert.equal(
      await performAction(throwing, validAction("join"), {
        join: () => {
          throw new Error("boom")
        },
        error: (error) => {
          thrown = error
        }
      }),
      false
    )
    assert.match((thrown as Error).message, /boom/u)

    const unhandled = new FakeElement(new FakeDocument(), "a")
    assert.equal(
      await performAction(unhandled, validAction("join"), {
        join: () => {
          throw new Error("plain boom")
        }
      }),
      false
    )
    assert.equal(unhandled.getAttribute("aria-busy"), null)

    const doubleThrow = new FakeElement(new FakeDocument(), "a")
    await assert.rejects(
      performAction(doubleThrow, validAction("join"), {
        join: () => {
          throw new Error("boom")
        },
        error: () => {
          throw new Error("handler failed")
        }
      }),
      /handler failed/u
    )
    assert.equal(doubleThrow.getAttribute("aria-busy"), null)

    const cleanupThrow = new FakeElement(new FakeDocument(), "a")
    cleanupThrow.removeAttribute = () => {
      throw new Error("cleanup failed")
    }
    await assert.rejects(
      performAction(cleanupThrow, validAction("join"), {
        join: () => undefined
      }),
      /cleanup failed/u
    )
  })

  test("binds, activates, updates, and destroys membership controls", async () => {
    const root = new FakeElement(new FakeDocument(), "main")
    const join = new FakeElement(root.ownerDocument, "a")
    join.setAttribute("href", "javascript:;")
    join.setAttribute("onclick", "WIKIDOT.page.listeners.join(event, 'unified')")
    const joinContainer = new FakeElement(root.ownerDocument, "div")
    joinContainer.appendChild(join)
    const apply = new FakeElement(root.ownerDocument, "button")
    apply.setAttribute("id", "mba-apply")
    const applyForm = new FakeElement(root.ownerDocument, "div")
    applyForm.setAttribute("id", "membership-by-apply-form")
    applyForm.appendChild(apply)
    root.append(joinContainer, applyForm)
    root.querySelectorAll = ((selector: string) => {
      if (selector.includes("join")) return [join]
      if (selector.includes("mba-apply")) return [apply]
      return []
    }) as typeof root.querySelectorAll
    assert.equal(
      join.matches(
        `div > a[href="javascript:;"][onclick="WIKIDOT.page.listeners.join(event, 'unified')"]`
      ),
      true
    )
    const listeners = root.listeners
    let joined = 0
    const controller = membershipActions(root, {
      actions: [validAction("join")],
      runtime: {
        join: () => {
          joined += 1
        }
      }
    })
    root.dispatch("click", {
      target: root,
      preventDefault: () => undefined,
      stopPropagation: () => undefined
    })
    const child = new FakeElement(root.ownerDocument, "span")
    join.appendChild(child)
    let prevented = 0
    let stopped = 0
    root.dispatch("click", {
      target: child,
      preventDefault: () => {
        prevented += 1
      },
      stopPropagation: () => {
        stopped += 1
      }
    })
    await Promise.resolve()
    assert.equal(joined, 1)
    assert.equal(prevented, 1)
    assert.equal(stopped, 1)
    root.dispatch("keydown", {
      target: child,
      key: "Escape",
      preventDefault: () => undefined,
      stopPropagation: () => undefined
    })
    root.dispatch("keydown", {
      target: child,
      key: "Enter",
      preventDefault: () => undefined,
      stopPropagation: () => undefined
    })
    await Promise.resolve()
    assert.equal(joined, 2)
    controller.update({
      actions: [validAction("application"), validAction("application")],
      runtime: { application: () => undefined }
    })
    root.dispatch("click", {
      target: apply,
      preventDefault: () => undefined,
      stopPropagation: () => undefined
    })
    controller.destroy()
    assert.equal(listeners.get("click")?.length, 0)
    assert.equal(listeners.get("keydown")?.length, 0)
  })

  test("binds typed application, password, and invitation actions with validation", async () => {
    const document = new FakeDocument()
    const root = new FakeElement(document, "main")
    const applyForm = new FakeElement(document, "div")
    applyForm.setAttribute("id", "membership-by-apply-form")
    const apply = new FakeElement(document, "button")
    apply.setAttribute("id", "mba-apply")
    applyForm.appendChild(apply)
    const passwordForm = new FakeElement(document, "div")
    passwordForm.setAttribute("id", "membership-by-password-form")
    const password = new FakeElement(document, "button")
    password.setAttribute("id", "mbp-apply")
    passwordForm.appendChild(password)
    const invitationBox = new FakeElement(document, "div")
    invitationBox.setAttribute("id", "membership-email-invitation-box")
    const invitation = new FakeElement(document, "a")
    invitation.setAttribute("href", "javascript:;")
    invitation.setAttribute(
      "onclick",
      "WIKIDOT.modules.MembershipEmailInvitationModule.listeners.accept(event, 'token')"
    )
    invitationBox.appendChild(invitation)
    root.append(applyForm, passwordForm, invitationBox)
    let applied = 0
    let entered = 0
    let invited = 0
    const controller = membershipActions(root, {
      actions: [
        validAction("application"),
        validAction("password"),
        validAction("invitation")
      ],
      runtime: {
        application: () => {
          applied += 1
        },
        password: () => {
          entered += 1
        },
        invitation: () => {
          invited += 1
          return { status: "unavailable" }
        }
      }
    })
    const click = (target: FakeElement) => {
      root.dispatch("click", {
        target,
        preventDefault: () => undefined,
        stopPropagation: () => undefined
      })
    }
    click(apply)
    await Promise.resolve()
    click(password)
    await Promise.resolve()
    click(invitation)
    await Promise.resolve()
    assert.equal(applied, 1)
    assert.equal(entered, 1)
    assert.equal(invited, 1)

    let invalid = 0
    controller.update({
      actions: [{ ...validAction("application"), fingerprint: "bad" }],
      runtime: {
        application: () => {
          invalid += 1
        }
      }
    })
    click(apply)
    await Promise.resolve()
    assert.equal(invalid, 0)
    controller.destroy()

    const mismatchRoot = new FakeElement(new FakeDocument(), "main")
    const falseCandidate = new FakeElement(mismatchRoot.ownerDocument, "div")
    mismatchRoot.querySelectorAll = ((selector: string) =>
      selector.includes("mba-apply")
        ? [falseCandidate]
        : []) as typeof mismatchRoot.querySelectorAll
    let mismatched = 0
    const mismatchController = membershipActions(mismatchRoot, {
      actions: [validAction("application")],
      runtime: {
        application: () => {
          mismatched += 1
        }
      }
    })
    mismatchRoot.dispatch("click", {
      target: falseCandidate,
      preventDefault: () => undefined,
      stopPropagation: () => undefined
    })
    await Promise.resolve()
    assert.equal(mismatched, 0)
    mismatchController.destroy()
  })
})
