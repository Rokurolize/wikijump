import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, before, describe, it } from "node:test"
import { setImmediate } from "node:timers/promises"

import {
  DEFAULT_MAX_PRELOADED_OFFSETS,
  OfflinePageOffsetStore,
  buildOffsetUrl,
  createBrowserOfflineOffsetStore,
  extractOffsetLinksFromHtml,
  extractOffsetLinksFromRoot,
  extractPageContentFromDocumentHtml,
  installOfflineOffsetNavigation,
  parseOffsetFromPath,
  preloadPageOffsetsForOfflineReading,
  type OfflineOffsetStorageLike,
  type OfflinePageOffsetEntry
} from "../src/lib/wikidot/offline-page-offsets.ts"
import { wikidotCollapsibles } from "../src/lib/wikidot/wikidot-collapsibles.ts"
import {
  resolveForumPermalinkUrl,
  wikidotForumThread
} from "../src/lib/wikidot/wikidot-forum-thread.ts"

interface FakeEvent {
  target?: unknown
  key?: string
  defaultPrevented?: boolean
  button?: number
  metaKey?: boolean
  ctrlKey?: boolean
  shiftKey?: boolean
  altKey?: boolean
  preventDefault?: () => void
  stopPropagation?: () => void
  stopImmediatePropagation?: () => void
  [key: string]: unknown
}

type Listener = (event: FakeEvent) => void

class ListenerHost {
  readonly listeners = new Map<string, Set<Listener>>()

  addEventListener(type: string, listener: Listener, options?: { signal?: AbortSignal }) {
    if (options?.signal?.aborted) return
    const listeners = this.listeners.get(type) ?? new Set<Listener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
    if (options?.signal) {
      options.signal.addEventListener(
        "abort",
        () => {
          this.removeEventListener(type, listener)
        },
        { once: true }
      )
    }
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener)
  }

  dispatch(type: string, event: FakeEvent) {
    if (!("target" in event) || event.target === undefined) {
      Object.defineProperty(event, "target", {
        configurable: true,
        writable: true,
        value: this
      })
    }
    for (const listener of [...(this.listeners.get(type) ?? [])]) listener(event)
  }
}

class FakeElement extends ListenerHost {
  readonly tagName: string
  readonly ownerDocument: FakeDocument | null
  id = ""
  classes = new Set<string>()
  attributes = new Map<string, string>()
  readonly dataset: Record<string, string | undefined>
  style: Record<string, string | undefined> = {}
  children: FakeElement[] = []
  parentElement: FakeElement | null = null
  textContent = ""
  value = ""
  type = ""
  readOnly = false
  focused = false
  selected = false
  scrolled = false
  onInnerHtml?: (value: string) => void
  private innerHtmlValue = ""

  readonly classList = {
    contains: (name: string) => this.classes.has(name),
    add: (...names: string[]) => {
      for (const name of names) this.classes.add(name)
    },
    remove: (...names: string[]) => {
      for (const name of names) this.classes.delete(name)
    },
    toggle: (name: string, force?: boolean) => {
      const enabled = force ?? !this.classes.has(name)
      if (enabled) this.classes.add(name)
      else this.classes.delete(name)
      return enabled
    }
  }

  constructor(tagName = "div", ownerDocument: FakeDocument | null = null) {
    super()
    this.tagName = tagName.toUpperCase()
    this.ownerDocument = ownerDocument
    this.dataset = new Proxy(
      {},
      {
        get: (_target, property) => {
          const name = String(property).replace(
            /[A-Z]/gu,
            (char) => `-${char.toLowerCase()}`
          )
          return this.attributes.get(`data-${name}`)
        },
        set: (_target, property, value: string | undefined) => {
          const name = String(property).replace(
            /[A-Z]/gu,
            (char) => `-${char.toLowerCase()}`
          )
          if (value === undefined) this.attributes.delete(`data-${name}`)
          else this.attributes.set(`data-${name}`, value)
          return true
        }
      }
    )
  }

  get className() {
    return [...this.classes].join(" ")
  }

  set className(value: string) {
    this.classes = new Set(value.split(/\s+/u).filter(Boolean))
  }

  get innerHTML() {
    return this.innerHtmlValue
  }

  set innerHTML(value: string) {
    this.innerHtmlValue = value
    this.onInnerHtml?.(value)
  }

  append(...nodes: FakeElement[]) {
    for (const node of nodes) {
      node.parentElement?.children.splice(node.parentElement.children.indexOf(node), 1)
      node.parentElement = this
      this.children.push(node)
    }
  }

  remove() {
    if (!this.parentElement) return
    const index = this.parentElement.children.indexOf(this)
    if (index >= 0) this.parentElement.children.splice(index, 1)
    this.parentElement = null
  }

  replaceChildren(...nodes: FakeElement[]) {
    for (const child of this.children) child.parentElement = null
    this.children = []
    this.append(...nodes)
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, value)
    if (name === "id") this.id = value
    if (name === "class") this.className = value
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  hasAttribute(name: string) {
    return this.attributes.has(name)
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
  }

  contains(node: unknown): boolean {
    if (node === this) return true
    return this.children.some((child) => child.contains(node))
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    return this.parentElement?.closest(selector) ?? null
  }

  matches(selector: string): boolean {
    const trimmed = selector.trim()
    if (trimmed === ":scope" || trimmed === "*") return true
    if (trimmed.includes(",")) {
      return trimmed.split(",").some((part) => this.matches(part.trim()))
    }
    let rest = trimmed
    const tag = /^[A-Za-z][A-Za-z0-9-]*/u.exec(rest)
    if (tag) {
      if (this.tagName !== tag[0].toUpperCase()) return false
      rest = rest.slice(tag[0].length)
    }
    if (rest.length === 0) return tag !== null
    const token =
      /([#.])([A-Za-z0-9_-]+)|\[([^\]=]+)(?:=(?:"([^"]*)"|'([^']*)'|([^\]]*)))?\]/gu
    let consumed = 0
    let match: RegExpExecArray | null
    while ((match = token.exec(rest))) {
      if (match.index !== consumed) return false
      consumed = token.lastIndex
      if (match[1] === "#") {
        if (this.id !== match[2]) return false
      } else if (match[1] === ".") {
        if (!this.classes.has(match[2])) return false
      } else {
        const attr = match[3].trim()
        if (!this.attributes.has(attr)) return false
        const expected = match[4] ?? match[5] ?? match[6]
        if (expected !== undefined && this.attributes.get(attr) !== expected) {
          return false
        }
      }
    }
    return consumed === rest.length
  }

  querySelector(selector: string): FakeElement | null {
    return this.querySelectorAll(selector)[0] ?? null
  }

  querySelectorAll(selector: string): FakeElement[] {
    if (selector.includes(" > ")) {
      const parts = selector.split(" > ").map((part) => part.trim())
      if (parts[0] === ":scope") {
        let current: FakeElement[] = [this]
        for (const part of parts.slice(1)) {
          const next: FakeElement[] = []
          for (const parent of current) {
            for (const child of parent.children) {
              if (child.matches(part)) next.push(child)
            }
          }
          current = next
        }
        return current
      }
    }
    const results: FakeElement[] = []
    const visit = (node: FakeElement) => {
      for (const child of node.children) {
        if (child.matches(selector)) results.push(child)
        visit(child)
      }
    }
    visit(this)
    return results
  }

  focus() {
    this.focused = true
  }

  select() {
    this.selected = true
  }

  scrollIntoView() {
    this.scrolled = true
  }
}

class FakeHTMLElement extends FakeElement {}

class FakeDetailsElement extends FakeHTMLElement {
  open = false
}

class FakeTemplate extends FakeHTMLElement {
  readonly content: FakeElement

  constructor(ownerDocument: FakeDocument) {
    super("template", ownerDocument)
    this.content = new FakeElement("fragment", ownerDocument)
    this.onInnerHtml = (value) => {
      for (const child of [...this.content.children]) child.remove()
      ownerDocument.templateBuilder?.(value, this.content)
    }
  }
}

class FakeDocument {
  defaultView: FakeWindow | null
  title = ""
  created: FakeHTMLElement[] = []
  templateBuilder?: (html: string, content: FakeElement) => void

  constructor(defaultView: FakeWindow | null = null) {
    this.defaultView = defaultView
  }

  createElement(tagName: string): FakeHTMLElement {
    const lower = tagName.toLowerCase()
    const element =
      lower === "template"
        ? new FakeTemplate(this)
        : lower === "details"
          ? new FakeDetailsElement(tagName, this)
          : new FakeHTMLElement(tagName, this)
    this.created.push(element)
    return element
  }
}

class FakeWindow extends ListenerHost {
  location: { hash: string; origin: string }
  navigator: {
    clipboard?: { writeText?: (text: string) => Promise<void> }
    onLine?: boolean
  } = {}
  fetch?: (url: string, init?: RequestInit) => Promise<Response>
  history?: { pushState?: (data: unknown, unused: string, url?: string) => void }
  scrollTo?: (x: number, y: number) => void

  constructor(options: { hash?: string; origin?: string } = {}) {
    super()
    this.location = {
      hash: options.hash ?? "",
      origin: options.origin ?? "https://site.example"
    }
  }
}

const installDomGlobals = (values: Record<string, unknown>) => {
  const globals = globalThis as Record<string, unknown>
  const previous = new Map<string, PropertyDescriptor | undefined>()
  for (const [key, value] of Object.entries(values)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globals, key))
    Object.defineProperty(globals, key, {
      configurable: true,
      writable: true,
      value
    })
  }
  return () => {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globals, key, descriptor)
      else Reflect.deleteProperty(globals, key)
    }
  }
}

const baseDom = (extra: Record<string, unknown> = {}) => ({
  Element: FakeElement,
  HTMLElement: FakeHTMLElement,
  HTMLDetailsElement: FakeDetailsElement,
  ...extra
})

const runWithGlobals = async (
  values: Record<string, unknown>,
  body: () => Promise<void> | void
) => {
  const restore = installDomGlobals(values)
  try {
    await body()
  } finally {
    restore()
  }
}

const makeElement = (
  documentObject: FakeDocument,
  tagName = "div",
  options: { id?: string; className?: string; parent?: FakeElement } = {}
) => {
  const element = documentObject.createElement(tagName)
  if (options.id) element.id = options.id
  if (options.className) element.className = options.className
  options.parent?.append(element)
  return element
}

const makePlainElement = (
  documentObject: FakeDocument,
  tagName = "div",
  options: { id?: string; className?: string; parent?: FakeElement } = {}
) => {
  const element = new FakeElement(tagName, documentObject)
  if (options.id) element.id = options.id
  if (options.className) element.className = options.className
  options.parent?.append(element)
  return element
}

interface ResponseOptions {
  ok?: boolean
  status?: number
  jsonError?: boolean
}

const fakeResponse = (body: unknown, options: ResponseOptions = {}): Response => {
  const ok = options.ok ?? true
  return {
    ok,
    status: options.status ?? (ok ? 200 : 500),
    json: async () => {
      if (options.jsonError) throw new Error("invalid json")
      return body
    },
    text: async () => (typeof body === "string" ? body : JSON.stringify(body))
  } as unknown as Response
}

const clickEvent = (
  target: unknown,
  options: {
    withImmediate?: boolean
    key?: string
    defaultPrevented?: boolean
    button?: number
    metaKey?: boolean
    ctrlKey?: boolean
    shiftKey?: boolean
    altKey?: boolean
  } = {}
) => {
  const calls = {
    preventDefault: 0,
    stopPropagation: 0,
    stopImmediatePropagation: 0
  }
  const event: FakeEvent = {
    target,
    defaultPrevented: options.defaultPrevented ?? false,
    button: options.button ?? 0,
    metaKey: options.metaKey ?? false,
    ctrlKey: options.ctrlKey ?? false,
    shiftKey: options.shiftKey ?? false,
    altKey: options.altKey ?? false,
    key: options.key,
    preventDefault() {
      calls.preventDefault += 1
      event.defaultPrevented = true
    },
    stopPropagation() {
      calls.stopPropagation += 1
    }
  }
  if (options.withImmediate !== false) {
    event.stopImmediatePropagation = () => {
      calls.stopImmediatePropagation += 1
    }
  }
  return { event, calls }
}

const makeThreadLink = (
  documentObject: FakeDocument,
  onclick: string,
  parent?: FakeElement
) => {
  const link = makeElement(documentObject, "a", { parent })
  link.setAttribute("onclick", onclick)
  return link
}

const createForumRoot = (documentObject: FakeDocument) =>
  makeElement(documentObject, "div", { id: "forum-root" })

describe("wikidot forum thread coverage", () => {
  const toastCalls: [string, string][] = []
  let hook: ReturnType<typeof registerHooks> | undefined

  before(() => {
    ;(globalThis as { __wjTestToastCalls?: [string, string][] }).__wjTestToastCalls =
      toastCalls
    const source =
      "export const toast = (...args) => globalThis.__wjTestToastCalls?.push(args)"
    hook = registerHooks({
      resolve(specifier, context, nextResolve) {
        if (
          specifier === "../component/scripts/toasts.svelte.ts" &&
          context.parentURL?.endsWith("/src/lib/wikidot/wikidot-forum-thread.ts")
        ) {
          return {
            url: `data:text/javascript,${encodeURIComponent(source)}`,
            shortCircuit: true
          }
        }
        return nextResolve(specifier, context)
      }
    })
  })

  after(() => {
    hook?.deregister()
    delete (globalThis as { __wjTestToastCalls?: unknown }).__wjTestToastCalls
  })

  it("resolves permalink URLs and rejects malformed inputs", () => {
    assert.equal(
      resolveForumPermalinkUrl("/forum/t-12/thread#post-7", "https://site.example"),
      "https://site.example/forum/t-12/thread#post-7"
    )
    assert.equal(resolveForumPermalinkUrl("http://[", "https://site.example"), null)
  })

  it("shows posts, updates parameters, and removes listeners on destroy", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow({ hash: "" })
      const documentObject = new FakeDocument(view)
      const root = createForumRoot(documentObject)
      const posts = makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: root
      })
      const postOne = makeElement(documentObject, "div", { id: "post-1", parent: posts })
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 12,
        copiedMessage: "copied"
      })
      assert.equal(posts.style.display, "block")
      assert.equal(view.listeners.get("hashchange")?.size, 1)
      assert.equal(root.listeners.get("click")?.size, 1)

      posts.style.display = "none"
      action.update({ threadId: 12, copiedMessage: "updated" })
      assert.equal(posts.style.display, "block")
      assert.equal(postOne.scrolled, false)

      view.location.hash = "#post-1"
      action.update({ threadId: 13 })
      assert.equal(postOne.scrolled, true)

      action.destroy()
      assert.equal(view.listeners.get("hashchange")?.size, 0)
      assert.equal(root.listeners.get("click")?.size, 0)
      action.destroy()
    })
  })

  it("guards missing view, missing posts, and invalid thread ids", async () => {
    await runWithGlobals(baseDom(), async () => {
      const documentObject = new FakeDocument(null)
      const root = createForumRoot(documentObject)
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 12
      })
      action.update({ threadId: 13 })
      action.destroy()
      const posts = makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: root
      })
      assert.equal(posts.style.display, undefined)

      const view = new FakeWindow({ hash: "#post-1" })
      const docWithView = new FakeDocument(view)
      const rootWithView = createForumRoot(docWithView)
      const rootPosts = makeElement(docWithView, "div", {
        id: "thread-container-posts",
        parent: rootWithView
      })
      const postOne = makeElement(docWithView, "div", {
        id: "post-1",
        parent: rootPosts
      })
      for (const threadId of [undefined, null, 0, Infinity, 1.5, -1]) {
        const instance = wikidotForumThread(rootWithView as unknown as HTMLElement, {
          threadId
        })
        await setImmediate()
        assert.equal(postOne.scrolled, false)
        instance.destroy()
      }
      for (const threadId of [1, 5]) {
        const instance = wikidotForumThread(rootWithView as unknown as HTMLElement, {
          threadId: threadId
        })
        await setImmediate()
        instance.destroy()
      }
      assert.equal(postOne.scrolled, true)
    })
  })

  it("handles pager parsing and malformed pager ranges", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow({ hash: "#post-99" })
      const documentObject = new FakeDocument(view)
      const root = createForumRoot(documentObject)
      const fetchPages: number[] = []
      view.fetch = async (_url, init) => {
        const page = new URLSearchParams(String(init?.body)).get("pageNo")
        fetchPages.push(Number(page))
        return fakeResponse({ status: "ok", body: `page-${page}` })
      }
      documentObject.templateBuilder = () => {}

      const posts = makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: root
      })
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 5
      })
      await setImmediate()
      assert.deepEqual(fetchPages, [])

      const invalidPagers = ["page x of 3", "page 1 of 9007199254740993", "page 3 of 2"]
      for (const text of invalidPagers) {
        const pager = makeElement(documentObject, "div", {
          className: "pager",
          parent: posts
        })
        const pagerNo = makeElement(documentObject, "span", {
          className: "pager-no",
          parent: pager
        })
        pagerNo.textContent = text
        view.location.hash = `#post-${100 + fetchPages.length}`
        view.dispatch("hashchange", { target: view })
        await setImmediate()
        pager.remove()
      }
      assert.deepEqual(fetchPages, [])

      const pager = makeElement(documentObject, "div", {
        className: "pager",
        parent: posts
      })
      const pagerNo = makeElement(documentObject, "span", {
        className: "pager-no",
        parent: pager
      })
      pagerNo.textContent = "page 2 of 4"
      documentObject.templateBuilder = (html, content) => {
        if (html === "template-2") {
          makeElement(documentObject, "div", {
            id: "post-201",
            parent: content
          })
        }
      }
      view.location.hash = "#post-201"
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(fetchPages, [1, 3, 4])
      action.destroy()
    })
  })

  it("navigates through success, failures, explicit pages, and hash changes", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow({ hash: "" })
      const documentObject = new FakeDocument(view)
      const root = createForumRoot(documentObject)
      const posts = makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: root
      })
      const pager = makeElement(documentObject, "div", {
        className: "pager",
        parent: posts
      })
      const pagerNo = makeElement(documentObject, "span", {
        className: "pager-no",
        parent: pager
      })
      pagerNo.textContent = "page 1 of 3"
      const threadContainer = makeElement(documentObject, "div", {
        id: "thread-container",
        parent: root
      })
      const requests: string[] = []
      let replacement: FakeElement | null = null
      const originalReplaceChildren = posts.replaceChildren.bind(posts)
      posts.replaceChildren = (...nodes: FakeElement[]) => {
        replacement = nodes[0] ?? null
        originalReplaceChildren(...nodes)
      }
      let queue: ((url: string, init?: RequestInit) => Promise<Response>)[] = []
      view.fetch = async (url, init) => {
        requests.push(String(new URLSearchParams(String(init?.body)).get("pageNo")))
        const next = queue.shift()
        if (!next) throw new Error("unexpected fetch")
        return next(url, init)
      }
      documentObject.templateBuilder = (html, content) => {
        if (html === "hit-post-30") {
          makeElement(documentObject, "div", { id: "post-30", parent: content })
        }
        if (html === "hit-page") {
          makeElement(documentObject, "div", { id: "page-result", parent: content })
        }
      }
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 8
      })
      await setImmediate()
      assert.deepEqual(requests, [])

      view.location.hash = "#post-30"
      queue = [async () => fakeResponse({ status: "error" }, { ok: false })]
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, ["2"])
      assert.equal(replacement, null)

      requests.length = 0
      view.location.hash = "#post-31"
      queue = [async () => fakeResponse({ status: "error", body: "x" })]
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, ["2"])
      assert.equal(replacement, null)

      requests.length = 0
      view.location.hash = "#post-32"
      queue = [async () => fakeResponse({ status: "ok", body: 42 })]
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, ["2"])
      assert.equal(replacement, null)

      requests.length = 0
      view.location.hash = "#post-30"
      queue = [
        async () => fakeResponse({ status: "ok", body: "miss" }),
        async () => fakeResponse({ status: "ok", body: "hit-post-30" })
      ]
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, ["2", "3"])
      assert.notEqual(replacement, null)
      assert.equal(view.listeners.size > 0, true)

      requests.length = 0
      const post30 = posts.querySelector("#post-30")
      assert.ok(post30)
      view.location.hash = "#post-30"
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, [])
      assert.equal(post30.scrolled, true)

      requests.length = 0
      view.location.hash = "#other"
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, [])

      requests.length = 0
      const updateLink = makeThreadLink(
        documentObject,
        "WIKIDOT.modules.ForumViewThreadPostsModule.listeners.updateList(7)",
        root
      )
      queue = [async () => fakeResponse({ status: "ok", body: "hit-page" })]
      const { event: updateEvent, calls: updateCalls } = clickEvent(updateLink)
      root.dispatch("click", updateEvent)
      await setImmediate()
      assert.deepEqual(requests, ["7"])
      assert.equal(updateCalls.preventDefault, 1)
      assert.equal(threadContainer.scrolled, true)

      requests.length = 0
      queue = [async () => fakeResponse({ status: "ok", body: "hit-page" })]
      threadContainer.remove()
      const updateLinkTwo = makeThreadLink(
        documentObject,
        "WIKIDOT.modules.ForumViewThreadPostsModule.listeners.updateList(8)",
        root
      )
      const { event: updateEventTwo } = clickEvent(updateLinkTwo, {
        withImmediate: false
      })
      root.dispatch("click", updateEventTwo)
      await setImmediate()
      assert.deepEqual(requests, ["8"])

      requests.length = 0
      queue = [async () => Promise.reject(new Error("network"))]
      const updateLinkThree = makeThreadLink(
        documentObject,
        "WIKIDOT.modules.ForumViewThreadPostsModule.listeners.updateList(9)",
        root
      )
      root.dispatch("click", clickEvent(updateLinkThree).event)
      await setImmediate()
      assert.deepEqual(requests, ["9"])

      posts.append(pager)
      requests.length = 0
      queue = [async () => fakeResponse(null, { jsonError: true })]
      view.location.hash = "#post-33"
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, ["2"])

      requests.length = 0
      queue = [
        async () => fakeResponse({ status: "ok", body: "miss" }),
        async () => fakeResponse({ status: "ok", body: "miss" })
      ]
      view.location.hash = "#post-77"
      view.dispatch("hashchange", { target: view })
      await setImmediate()
      assert.deepEqual(requests, ["2", "3"])

      action.destroy()
    })
  })

  it("aborts pending navigation on new requests, hash changes, and destroy", async () => {
    await runWithGlobals(baseDom(), async () => {
      const makeHarness = () => {
        const view = new FakeWindow({ hash: "#post-30" })
        const documentObject = new FakeDocument(view)
        const root = createForumRoot(documentObject)
        const posts = makeElement(documentObject, "div", {
          id: "thread-container-posts",
          parent: root
        })
        const pager = makeElement(documentObject, "div", {
          className: "pager",
          parent: posts
        })
        const pagerNo = makeElement(documentObject, "span", {
          className: "pager-no",
          parent: pager
        })
        pagerNo.textContent = "page 1 of 2"
        const signals: (AbortSignal | undefined)[] = []
        const gates: (() => void)[] = []
        view.fetch = async (_url, init) => {
          signals.push(init?.signal ?? undefined)
          await new Promise<void>((resolve) => gates.push(resolve))
          return fakeResponse({ status: "ok", body: "page" })
        }
        documentObject.templateBuilder = () => {}
        return { view, documentObject, root, signals, gates }
      }

      const abortOnHash = makeHarness()
      const actionOne = wikidotForumThread(abortOnHash.root as unknown as HTMLElement, {
        threadId: 4
      })
      await setImmediate()
      assert.equal(abortOnHash.signals.length, 1)
      abortOnHash.view.dispatch("hashchange", {
        target: abortOnHash.view
      })
      assert.equal(abortOnHash.signals[0]?.aborted, true)
      assert.equal(abortOnHash.signals.length, 2)
      abortOnHash.gates[0]?.()
      await setImmediate()
      actionOne.destroy()
      abortOnHash.gates[1]?.()
      await setImmediate()

      const hashChangeOnly = makeHarness()
      const actionTwo = wikidotForumThread(
        hashChangeOnly.root as unknown as HTMLElement,
        { threadId: 4 }
      )
      await setImmediate()
      hashChangeOnly.view.location.hash = "#post-99"
      hashChangeOnly.gates[0]?.()
      await setImmediate()
      actionTwo.destroy()

      const destroyPending = makeHarness()
      const actionThree = wikidotForumThread(
        destroyPending.root as unknown as HTMLElement,
        { threadId: 4 }
      )
      await setImmediate()
      actionThree.destroy()
      assert.equal(destroyPending.signals[0]?.aborted, true)
      destroyPending.gates[0]?.()
      await setImmediate()
    })
  })

  it("handles click targets, folds, options, thread options, and unmatched actions", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow({ hash: "" })
      const documentObject = new FakeDocument(view)
      const root = createForumRoot(documentObject)
      makeElement(documentObject, "div", { id: "thread-container-posts", parent: root })
      const postFold = makeElement(documentObject, "div", { id: "post-12", parent: root })
      const postPost = makeElement(documentObject, "div", {
        className: "post",
        parent: root
      })
      const options = makeElement(documentObject, "div", {
        id: "post-options-12",
        parent: root
      })
      const optionsTemplate = makeElement(documentObject, "div", {
        id: "post-options-template",
        parent: root
      })
      optionsTemplate.innerHTML = '<a href="#">Post %POST_ID%</a>'
      const permalinkTemplate = makeElement(documentObject, "span", {
        id: "post-options-permalink-template",
        parent: root
      })
      permalinkTemplate.textContent = "https://site.example/forum/post/"
      options.onInnerHtml = () => {
        const matching = makeElement(documentObject, "a", { parent: options })
        matching.setAttribute("onclick", "showPermalink(event,'12')")
        const noOnclick = makeElement(documentObject, "a", { parent: options })
        noOnclick.textContent = "plain"
        const other = makeElement(documentObject, "a", { parent: options })
        other.setAttribute("onclick", "otherAction()")
      }
      const threadOptions = makeElement(documentObject, "div", {
        id: "thread-options-2",
        parent: root
      })
      const threadControl = makeThreadLink(
        documentObject,
        "WIKIDOT.modules.ForumViewThreadModule.listeners.toggleThreadOptions(event)",
        root
      )
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 3
      })
      await setImmediate()

      root.dispatch("click", clickEvent({}).event)
      assert.equal(root.listeners.get("click")?.size, 1)

      const plain = makeElement(documentObject, "div", { parent: root })
      root.dispatch("click", clickEvent(plain).event)

      const outsideLink = makeThreadLink(documentObject, "togglePostFold(event,12)")
      root.dispatch("click", clickEvent(outsideLink).event)

      const noAction = makeThreadLink(documentObject, "unknownAction()", root)
      const { event: noActionEvent, calls: noActionCalls } = clickEvent(noAction)
      root.dispatch("click", noActionEvent)
      assert.equal(noActionCalls.preventDefault, 0)

      const nullOnclickControl = makeElement(documentObject, "a", { parent: root })
      const originalGetAttribute =
        nullOnclickControl.getAttribute.bind(nullOnclickControl)
      nullOnclickControl.closest = (selector: string) =>
        selector === "a[onclick]" ? nullOnclickControl : null
      nullOnclickControl.getAttribute = (name: string) =>
        name === "onclick" ? null : originalGetAttribute(name)
      const nullOnclickEvent = clickEvent(nullOnclickControl)
      root.dispatch("click", nullOnclickEvent.event)
      assert.equal(nullOnclickEvent.calls.preventDefault, 0)

      const foldLink = makeThreadLink(documentObject, "togglePostFold(event,12)", root)
      const { event: foldEvent, calls: foldCalls } = clickEvent(foldLink)
      root.dispatch("click", foldEvent)
      assert.equal(postFold.classes.has("folded"), true)
      assert.equal(foldCalls.preventDefault, 1)
      assert.equal(foldCalls.stopPropagation, 1)
      assert.equal(foldCalls.stopImmediatePropagation, 1)

      const missingFold = makeThreadLink(documentObject, "togglePostFold(event,99)", root)
      root.dispatch("click", clickEvent(missingFold, { withImmediate: false }).event)

      postPost.classes.add("folded")
      const foldAll = makeThreadLink(
        documentObject,
        "WIKIDOT.modules.ForumViewThreadModule.listeners.foldAll(event)",
        root
      )
      root.dispatch("click", clickEvent(foldAll).event)
      assert.equal(postPost.classes.has("folded"), true)

      const unfoldAll = makeThreadLink(
        documentObject,
        "WIKIDOT.modules.ForumViewThreadModule.listeners.unfoldAll(event)",
        root
      )
      root.dispatch("click", clickEvent(unfoldAll).event)
      assert.equal(postPost.classes.has("folded"), false)

      threadOptions.style.display = "none"
      root.dispatch("click", clickEvent(threadControl).event)
      assert.equal(threadOptions.style.display, "block")
      assert.equal(threadControl.innerHTML, "- Less Options")
      root.dispatch("click", clickEvent(threadControl).event)
      assert.equal(threadOptions.style.display, "none")
      assert.equal(threadControl.innerHTML, "+ More Options")
      threadOptions.remove()
      root.dispatch("click", clickEvent(threadControl).event)
      assert.equal(threadControl.innerHTML, "+ More Options")

      const plainThreadOptions = makePlainElement(documentObject, "div", {
        id: "thread-options-2",
        parent: root
      })
      root.dispatch("click", clickEvent(threadControl).event)
      assert.equal(plainThreadOptions.style.display, undefined)
      plainThreadOptions.remove()

      const optionsLink = makeThreadLink(
        documentObject,
        "togglePostOptions(event,12)",
        root
      )
      root.dispatch("click", clickEvent(optionsLink).event)
      assert.equal(options.style.display, "block")
      assert.equal(options.innerHTML, '<a href="#">Post 12</a>')
      const matchingLink = options.querySelector("a[onclick]")
      assert.equal(
        matchingLink?.getAttribute("href"),
        "https://site.example/forum/post/12"
      )
      assert.equal(options.querySelectorAll("a")[1]?.getAttribute("href"), null)
      root.dispatch("click", clickEvent(optionsLink).event)
      assert.equal(options.style.display, "none")

      const missingOptions = makeThreadLink(
        documentObject,
        "togglePostOptions(event,98)",
        root
      )
      root.dispatch("click", clickEvent(missingOptions).event)

      const noTemplateRoot = createForumRoot(documentObject)
      makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: noTemplateRoot
      })
      const noTemplateOptions = makeElement(documentObject, "div", {
        id: "post-options-97",
        parent: noTemplateRoot
      })
      const noTemplateLink = makeThreadLink(
        documentObject,
        "togglePostOptions(event,97)",
        noTemplateRoot
      )
      const noTemplateAction = wikidotForumThread(
        noTemplateRoot as unknown as HTMLElement,
        { threadId: 3 }
      )
      await setImmediate()
      noTemplateRoot.dispatch("click", clickEvent(noTemplateLink).event)
      assert.equal(noTemplateOptions.style.display, undefined)

      const missingPermalinkRoot = createForumRoot(documentObject)
      makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: missingPermalinkRoot
      })
      const optionsNoPermalink = makeElement(documentObject, "div", {
        id: "post-options-13",
        parent: missingPermalinkRoot
      })
      const templateNoPermalink = makeElement(documentObject, "div", {
        id: "post-options-template",
        parent: missingPermalinkRoot
      })
      templateNoPermalink.innerHTML = "<p>%POST_ID%</p>"
      optionsNoPermalink.onInnerHtml = () => {
        const link = makeElement(documentObject, "a", { parent: optionsNoPermalink })
        link.setAttribute("onclick", "showPermalink(event,'13')")
      }
      const linkNoPermalink = makeThreadLink(
        documentObject,
        "togglePostOptions(event,13)",
        missingPermalinkRoot
      )
      const missingPermalinkAction = wikidotForumThread(
        missingPermalinkRoot as unknown as HTMLElement,
        { threadId: 3 }
      )
      await setImmediate()
      missingPermalinkRoot.dispatch("click", clickEvent(linkNoPermalink).event)
      assert.equal(optionsNoPermalink.style.display, "block")
      assert.equal(optionsNoPermalink.querySelector("a")?.getAttribute("href"), null)

      const plainOptionsRoot = createForumRoot(documentObject)
      makeElement(documentObject, "div", {
        id: "thread-container-posts",
        parent: plainOptionsRoot
      })
      makeElement(documentObject, "div", {
        id: "post-options-template",
        parent: plainOptionsRoot
      })
      makePlainElement(documentObject, "div", {
        id: "post-options-14",
        parent: plainOptionsRoot
      })
      const plainOptionsLink = makeThreadLink(
        documentObject,
        "togglePostOptions(event,14)",
        plainOptionsRoot
      )
      const plainOptionsAction = wikidotForumThread(
        plainOptionsRoot as unknown as HTMLElement,
        { threadId: 3 }
      )
      await setImmediate()
      plainOptionsRoot.dispatch("click", clickEvent(plainOptionsLink).event)

      action.destroy()
      noTemplateAction.destroy()
      missingPermalinkAction.destroy()
      plainOptionsAction.destroy()
    })
  })

  it("copies permalinks and falls back to a selectable input", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow({ origin: "https://site.example" })
      const documentObject = new FakeDocument(view)
      const root = createForumRoot(documentObject)
      makeElement(documentObject, "div", { id: "thread-container-posts", parent: root })
      makeElement(documentObject, "div", {
        id: "post-options-12",
        parent: root
      })
      const link = makeThreadLink(documentObject, "showPermalink(event,'12')", root)
      link.setAttribute("href", "/forum/t-12/thread#post-7")
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 12,
        copiedMessage: "Link copied"
      })
      await setImmediate()

      const copied: string[] = []
      view.navigator.clipboard = {
        writeText: async (text) => {
          copied.push(text)
        }
      }
      toastCalls.length = 0
      const { event, calls } = clickEvent(link)
      root.dispatch("click", event)
      await setImmediate()
      assert.deepEqual(copied, ["https://site.example/forum/t-12/thread#post-7"])
      assert.deepEqual(toastCalls, [["success", "Link copied"]])
      assert.equal(calls.preventDefault, 1)
      assert.equal(calls.stopPropagation, 1)
      assert.equal(calls.stopImmediatePropagation, 1)

      action.update({ threadId: 12 })
      view.navigator.clipboard = undefined
      const noClipboard = clickEvent(link, { withImmediate: false })
      root.dispatch("click", noClipboard.event)
      await setImmediate()
      const createdInputs = documentObject.created.filter(
        (element) => element.tagName === "INPUT"
      )
      assert.equal(createdInputs.length, 1)
      const input = createdInputs[0]
      assert.equal(input.type, "text")
      assert.equal(input.readOnly, true)
      assert.equal(input.className, "wj-forum-permalink-copy")
      assert.equal(input.value, "https://site.example/forum/t-12/thread#post-7")
      assert.equal(input.focused, true)
      assert.equal(input.selected, true)

      view.navigator.clipboard = {}
      root.dispatch("click", clickEvent(link).event)
      await setImmediate()
      assert.equal(
        documentObject.created.filter((element) => element.tagName === "INPUT").length,
        1
      )
      assert.equal(input.value, "https://site.example/forum/t-12/thread#post-7")

      view.navigator.clipboard = {
        writeText: async () => {
          throw new Error("denied")
        }
      }
      toastCalls.length = 0
      root.dispatch("click", clickEvent(link).event)
      await setImmediate()
      assert.deepEqual(toastCalls, [])

      view.navigator.clipboard = {
        writeText: async (text) => {
          copied.push(text)
        }
      }
      action.update({ threadId: 12 })
      toastCalls.length = 0
      root.dispatch("click", clickEvent(link).event)
      await setImmediate()
      assert.deepEqual(toastCalls, [["success", ""]])

      const badHrefLink = makeThreadLink(
        documentObject,
        "showPermalink(event,'12')",
        root
      )
      badHrefLink.setAttribute("href", "http://[")
      root.dispatch("click", clickEvent(badHrefLink).event)
      await setImmediate()

      const missingHrefLink = makeThreadLink(
        documentObject,
        "showPermalink(event,'12')",
        root
      )
      root.dispatch("click", clickEvent(missingHrefLink).event)
      await setImmediate()

      const missingOptionsLink = makeThreadLink(
        documentObject,
        "showPermalink(event,'98')",
        root
      )
      missingOptionsLink.setAttribute("href", "/forum/t-12/thread#post-8")
      root.dispatch("click", clickEvent(missingOptionsLink).event)
      await setImmediate()

      const plainOptions = makePlainElement(documentObject, "div", {
        id: "post-19",
        parent: root
      })
      plainOptions.id = "post-options-19"
      const plainOptionsLink = makeThreadLink(
        documentObject,
        "showPermalink(event,'19')",
        root
      )
      plainOptionsLink.setAttribute("href", "/forum/t-12/thread#post-9")
      root.dispatch("click", clickEvent(plainOptionsLink).event)
      await setImmediate()

      const noViewDoc = new FakeDocument(null)
      const noViewRoot = createForumRoot(noViewDoc)
      makeElement(noViewDoc, "div", {
        id: "thread-container-posts",
        parent: noViewRoot
      })
      makeElement(noViewDoc, "div", { id: "post-options-12", parent: noViewRoot })
      const noViewLink = makeThreadLink(
        noViewDoc,
        "showPermalink(event,'12')",
        noViewRoot
      )
      noViewLink.setAttribute("href", "/forum/t-12/thread#post-10")
      const noViewAction = wikidotForumThread(noViewRoot as unknown as HTMLElement, {
        threadId: 12
      })
      await setImmediate()
      noViewRoot.dispatch("click", clickEvent(noViewLink).event)
      await setImmediate()

      action.destroy()
      noViewAction.destroy()
    })
  })

  it("loads forum post sources with every response shape", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow()
      const documentObject = new FakeDocument(view)
      const root = createForumRoot(documentObject)
      makeElement(documentObject, "div", { id: "thread-container-posts", parent: root })
      const optionsById = new Map<string, FakeHTMLElement>()
      for (const id of ["12", "13", "14", "15", "16", "17", "18"]) {
        optionsById.set(
          id,
          makeElement(documentObject, "div", {
            id: `post-options-${id}`,
            parent: root
          })
        )
      }
      const loadingOptions = optionsById.get("18")!
      const existingLoading = makeElement(documentObject, "span", {
        className: "wj-forum-post-source-loading",
        parent: loadingOptions
      })
      existingLoading.textContent = "Loading source..."
      const plainOptions = makePlainElement(documentObject, "div", {
        id: "post-options-19",
        parent: root
      })
      plainOptions.id = "post-options-19"
      const requests: { url: string; init?: RequestInit }[] = []
      view.fetch = async (url, init) => {
        requests.push({ url, init })
        const body = new URLSearchParams(String(init?.body))
        const postId = body.get("postId")
        switch (postId) {
          case "12":
            return fakeResponse("missing", { ok: false })
          case "13":
            return fakeResponse({ status: "ok", body: "<div>source</div>" })
          case "14":
            return fakeResponse({ status: "error", body: "bad" })
          case "15":
            return fakeResponse({ status: "ok", body: 12 })
          case "16":
            return fakeResponse(null, { jsonError: true })
          case "17":
            throw new Error("network")
          default:
            return fakeResponse({ status: "ok", body: "unexpected" })
        }
      }
      const action = wikidotForumThread(root as unknown as HTMLElement, {
        threadId: 2
      })
      await setImmediate()

      const clickSource = async (postId: string, withImmediate = true) => {
        const link = makeThreadLink(
          documentObject,
          `showPostSource(event,'${postId}')`,
          root
        )
        const { event, calls } = clickEvent(link, { withImmediate })
        root.dispatch("click", event)
        await setImmediate()
        return calls
      }

      const firstCalls = await clickSource("12")
      assert.equal(firstCalls.preventDefault, 1)
      assert.equal(firstCalls.stopPropagation, 1)
      assert.equal(firstCalls.stopImmediatePropagation, 1)
      const unavailable = optionsById
        .get("12")!
        .querySelector(".wj-forum-post-source-container")
      assert.ok(unavailable)
      assert.match(unavailable.innerHTML, /Source unavailable/u)
      assert.equal(
        optionsById.get("12")!.querySelector(".wj-forum-post-source-loading"),
        null
      )

      await clickSource("12", false)
      assert.equal(unavailable.style.display, "none")
      await clickSource("12")
      assert.equal(unavailable.style.display, "block")

      await clickSource("13")
      const sourceContainer = optionsById
        .get("13")!
        .querySelector(".wj-forum-post-source-container")
      assert.equal(sourceContainer?.innerHTML, "<div>source</div>")

      await clickSource("14")
      assert.match(
        optionsById.get("14")!.querySelector(".wj-forum-post-source-container")
          ?.innerHTML ?? "",
        /Source unavailable/u
      )

      await clickSource("15")
      assert.match(
        optionsById.get("15")!.querySelector(".wj-forum-post-source-container")
          ?.innerHTML ?? "",
        /Source unavailable/u
      )

      await clickSource("16")
      assert.match(
        optionsById.get("16")!.querySelector(".wj-forum-post-source-container")
          ?.innerHTML ?? "",
        /Source unavailable/u
      )

      await clickSource("17")
      assert.match(
        optionsById.get("17")!.querySelector(".wj-forum-post-source-container")
          ?.innerHTML ?? "",
        /Source unavailable/u
      )

      const requestsBefore = requests.length
      await clickSource("18")
      assert.equal(requests.length, requestsBefore)
      assert.equal(
        optionsById.get("18")!.querySelectorAll(".wj-forum-post-source-container").length,
        0
      )

      await clickSource("19")
      assert.equal(requests.length, requestsBefore)

      const firstRequest = requests[0]
      assert.equal(firstRequest.url, "/ajax-module-connector.php")
      assert.equal(firstRequest.init?.method, "POST")
      assert.equal(firstRequest.init?.credentials, "same-origin")
      assert.deepEqual(firstRequest.init?.headers, {
        "content-type": "application/x-www-form-urlencoded"
      })
      const form = new URLSearchParams(String(firstRequest.init?.body))
      assert.equal(form.get("moduleName"), "forum/ForumPostSourceModule")
      assert.equal(form.get("postId"), "12")

      const noViewDoc = new FakeDocument(null)
      const noViewRoot = createForumRoot(noViewDoc)
      makeElement(noViewDoc, "div", {
        id: "thread-container-posts",
        parent: noViewRoot
      })
      makeElement(noViewDoc, "div", {
        id: "post-options-12",
        parent: noViewRoot
      })
      const noViewLink = makeThreadLink(
        noViewDoc,
        "showPostSource(event,'12')",
        noViewRoot
      )
      const noViewAction = wikidotForumThread(noViewRoot as unknown as HTMLElement, {
        threadId: 2
      })
      await setImmediate()
      noViewRoot.dispatch("click", clickEvent(noViewLink).event)
      await setImmediate()

      action.destroy()
      noViewAction.destroy()
    })
  })
})

const buildCollapsible = (documentObject: FakeDocument, parent: FakeElement) => {
  const root = makeElement(documentObject, "div", {
    className: "collapsible-block",
    parent
  })
  const folded = makeElement(documentObject, "div", {
    className: "collapsible-block-folded",
    parent: root
  })
  const unfolded = makeElement(documentObject, "div", {
    className: "collapsible-block-unfolded",
    parent: root
  })
  const showLink = makeElement(documentObject, "a", {
    className: "collapsible-block-link",
    parent: folded
  })
  const hideControl = makeElement(documentObject, "div", {
    className: "collapsible-block-unfolded-link",
    parent: unfolded
  })
  const hideLink = makeElement(documentObject, "a", {
    className: "collapsible-block-link",
    parent: hideControl
  })
  return { root, folded, unfolded, showLink, hideControl, hideLink }
}

describe("wikidot collapsibles coverage", () => {
  it("toggles collapsibles and rejects invalid structures", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow()
      const documentObject = new FakeDocument(view)
      const node = makeElement(documentObject, "div")
      const valid = buildCollapsible(documentObject, node)
      valid.unfolded.style.display = "none"
      const action = wikidotCollapsibles(node as unknown as HTMLElement)

      const showEvent = clickEvent(valid.showLink)
      node.dispatch("click", showEvent.event)
      assert.equal(valid.folded.style.display, "none")
      assert.equal(valid.unfolded.style.display, "block")
      assert.equal(showEvent.calls.preventDefault, 1)

      const hideEvent = clickEvent(valid.hideLink)
      node.dispatch("click", hideEvent.event)
      assert.equal(valid.folded.style.display, "block")
      assert.equal(valid.unfolded.style.display, "none")
      assert.equal(hideEvent.calls.preventDefault, 1)

      const outsideLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: node
      })
      const outsideEvent = clickEvent(outsideLink)
      node.dispatch("click", outsideEvent.event)
      assert.equal(outsideEvent.calls.preventDefault, 0)

      const missingFoldedRoot = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: node
      })
      const missingFoldedUnfolded = makeElement(documentObject, "div", {
        className: "collapsible-block-unfolded",
        parent: missingFoldedRoot
      })
      const missingFoldedLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: missingFoldedUnfolded
      })
      const missingFoldedEvent = clickEvent(missingFoldedLink)
      node.dispatch("click", missingFoldedEvent.event)
      assert.equal(missingFoldedEvent.calls.preventDefault, 0)

      const missingUnfoldedRoot = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: node
      })
      const missingUnfoldedFolded = makeElement(documentObject, "div", {
        className: "collapsible-block-folded",
        parent: missingUnfoldedRoot
      })
      const missingUnfoldedLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: missingUnfoldedFolded
      })
      const missingUnfoldedEvent = clickEvent(missingUnfoldedLink)
      node.dispatch("click", missingUnfoldedEvent.event)
      assert.equal(missingUnfoldedEvent.calls.preventDefault, 0)

      const noHideControlRoot = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: node
      })
      makeElement(documentObject, "div", {
        className: "collapsible-block-folded",
        parent: noHideControlRoot
      })
      makeElement(documentObject, "div", {
        className: "collapsible-block-unfolded",
        parent: noHideControlRoot
      })
      const directLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: noHideControlRoot
      })
      const directEvent = clickEvent(directLink)
      node.dispatch("click", directEvent.event)
      assert.equal(directEvent.calls.preventDefault, 0)

      const staleHideRoot = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: node
      })
      makeElement(documentObject, "div", {
        className: "collapsible-block-folded",
        parent: staleHideRoot
      })
      makeElement(documentObject, "div", {
        className: "collapsible-block-unfolded",
        parent: staleHideRoot
      })
      const staleHideControl = makeElement(documentObject, "div", {
        className: "collapsible-block-unfolded-link",
        parent: staleHideRoot
      })
      const staleHideLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: staleHideControl
      })
      const staleHideEvent = clickEvent(staleHideLink)
      node.dispatch("click", staleHideEvent.event)
      assert.equal(staleHideEvent.calls.preventDefault, 0)

      const plainChildRoot = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: node
      })
      const plainFolded = makePlainElement(documentObject, "div", {
        className: "collapsible-block-folded",
        parent: plainChildRoot
      })
      makeElement(documentObject, "div", {
        className: "collapsible-block-unfolded",
        parent: plainChildRoot
      })
      const plainFoldedLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: plainFolded
      })
      const plainFoldedEvent = clickEvent(plainFoldedLink)
      node.dispatch("click", plainFoldedEvent.event)
      assert.equal(plainFoldedEvent.calls.preventDefault, 0)

      action.destroy()
      assert.equal(node.listeners.get("click")?.size ?? 0, 0)
      assert.equal(node.listeners.get("keydown")?.size ?? 0, 0)
    })
  })

  it("handles accordion clicks, keyboard activation, and invalid selectors", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow()
      const documentObject = new FakeDocument(view)
      const node = makeElement(documentObject, "div")
      const link = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      link.setAttribute("data-toggle", "collapse")
      link.setAttribute("href", "#collapseOne")
      const panel = makeElement(documentObject, "div", {
        id: "collapseOne",
        className: "collapse",
        parent: node
      })
      const action = wikidotCollapsibles(node as unknown as HTMLElement)

      const firstClick = clickEvent(link)
      node.dispatch("click", firstClick.event)
      assert.equal(panel.classes.has("in"), true)
      assert.equal(link.getAttribute("aria-expanded"), "true")
      assert.equal(firstClick.calls.preventDefault, 1)

      const secondClick = clickEvent(link)
      node.dispatch("click", secondClick.event)
      assert.equal(panel.classes.has("in"), false)
      assert.equal(link.getAttribute("aria-expanded"), "false")

      let expandedAfterKey = false
      for (const key of [" ", "Spacebar", "Enter"]) {
        const keyboard = clickEvent(link, { key })
        node.dispatch("keydown", keyboard.event)
        expandedAfterKey = !expandedAfterKey
        assert.equal(panel.classes.has("in"), expandedAfterKey)
        assert.equal(keyboard.calls.preventDefault, 1)
      }

      const otherKey = clickEvent(link, { key: "Tab" })
      node.dispatch("keydown", otherKey.event)
      assert.equal(otherKey.calls.preventDefault, 0)

      const nonElementClick = clickEvent({})
      node.dispatch("click", nonElementClick.event)
      assert.equal(nonElementClick.calls.preventDefault, 0)

      const plainDiv = makeElement(documentObject, "div", { parent: node })
      const plainClick = clickEvent(plainDiv)
      node.dispatch("click", plainClick.event)
      assert.equal(plainClick.calls.preventDefault, 0)

      const outsideAccordion = makeElement(documentObject, "a", {
        className: "accordion-toggle"
      })
      outsideAccordion.setAttribute("data-toggle", "collapse")
      outsideAccordion.setAttribute("href", "#collapseOne")
      const outsideClick = clickEvent(outsideAccordion)
      node.dispatch("click", outsideClick.event)
      assert.equal(outsideClick.calls.preventDefault, 0)

      const noHref = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      noHref.setAttribute("data-toggle", "collapse")
      const noHrefClick = clickEvent(noHref)
      node.dispatch("click", noHrefClick.event)
      assert.equal(noHrefClick.calls.preventDefault, 0)

      const nonHash = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      nonHash.setAttribute("data-toggle", "collapse")
      nonHash.setAttribute("href", "https://site.example")
      const nonHashClick = clickEvent(nonHash)
      node.dispatch("click", nonHashClick.event)
      assert.equal(nonHashClick.calls.preventDefault, 0)

      const badSelector = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      badSelector.setAttribute("data-toggle", "collapse")
      badSelector.setAttribute("href", "#[")
      const originalQuerySelector = node.querySelector.bind(node)
      node.querySelector = (selector: string) => {
        if (selector === "#[") throw new Error("invalid selector")
        return originalQuerySelector(selector)
      }
      const badClick = clickEvent(badSelector)
      node.dispatch("click", badClick.event)
      assert.equal(badClick.calls.preventDefault, 0)
      node.querySelector = originalQuerySelector

      const plainPanelLink = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      plainPanelLink.setAttribute("data-toggle", "collapse")
      plainPanelLink.setAttribute("href", "#plainPanel")
      const plainPanel = makePlainElement(documentObject, "div", {
        id: "plainPanel",
        parent: node
      })
      const plainPanelClick = clickEvent(plainPanelLink)
      node.dispatch("click", plainPanelClick.event)
      assert.equal(plainPanel.classes.has("in"), false)
      assert.equal(plainPanelClick.calls.preventDefault, 0)

      const missingPanelLink = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      missingPanelLink.setAttribute("data-toggle", "collapse")
      missingPanelLink.setAttribute("href", "#missing")
      const missingPanelClick = clickEvent(missingPanelLink)
      node.dispatch("click", missingPanelClick.event)
      assert.equal(missingPanelClick.calls.preventDefault, 0)

      panel.classes.delete("in")
      const defaultPrevented = clickEvent(link, { defaultPrevented: true })
      node.dispatch("click", defaultPrevented.event)
      assert.equal(panel.classes.has("in"), false)

      const defaultPreventedKey = clickEvent(link, {
        key: "Enter",
        defaultPrevented: true
      })
      node.dispatch("keydown", defaultPreventedKey.event)
      assert.equal(panel.classes.has("in"), false)

      action.destroy()
    })
  })

  it("collapses and expands every collapsible form in the nearest scope", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow()
      const documentObject = new FakeDocument(view)
      const node = makeElement(documentObject, "div")
      const scope = makeElement(documentObject, "div", {
        className: "forum-post-body",
        parent: node
      })
      const divCollapsible = buildCollapsible(documentObject, scope)
      divCollapsible.unfolded.style.display = "none"
      const detailsCollapsible = makeElement(documentObject, "details", {
        className: "collapsible-block",
        parent: scope
      }) as FakeDetailsElement
      detailsCollapsible.open = false
      const detailsWj = makeElement(documentObject, "details", {
        className: "wj-collapsible",
        parent: scope
      }) as FakeDetailsElement
      detailsWj.open = true
      const brokenDiv = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: scope
      })
      const missingUnfoldedDiv = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: scope
      })
      makeElement(documentObject, "div", {
        className: "collapsible-block-folded",
        parent: missingUnfoldedDiv
      })
      const plainChildrenDiv = makeElement(documentObject, "div", {
        className: "collapsible-block",
        parent: scope
      })
      makePlainElement(documentObject, "div", {
        className: "collapsible-block-folded",
        parent: plainChildrenDiv
      })
      makePlainElement(documentObject, "div", {
        className: "collapsible-block-unfolded",
        parent: plainChildrenDiv
      })
      const action = wikidotCollapsibles(node as unknown as HTMLElement)

      const expandButton = makeElement(documentObject, "button", { parent: scope })
      expandButton.dataset.wjCollapseAction = "expand"
      const expandEvent = clickEvent(expandButton)
      node.dispatch("click", expandEvent.event)
      assert.equal(divCollapsible.folded.style.display, "none")
      assert.equal(divCollapsible.unfolded.style.display, "block")
      assert.equal(detailsCollapsible.open, true)
      assert.equal(detailsWj.open, true)
      assert.equal(brokenDiv.style.display, undefined)
      assert.equal(expandEvent.calls.preventDefault, 1)
      assert.equal(expandEvent.calls.stopPropagation, 0)

      const collapseButton = makeElement(documentObject, "button", { parent: scope })
      collapseButton.dataset.wjCollapseAction = "collapse"
      const collapseEvent = clickEvent(collapseButton)
      node.dispatch("click", collapseEvent.event)
      assert.equal(divCollapsible.folded.style.display, "block")
      assert.equal(divCollapsible.unfolded.style.display, "none")
      assert.equal(detailsCollapsible.open, false)
      assert.equal(detailsWj.open, false)

      const toggleButton = makeElement(documentObject, "button", { parent: scope })
      toggleButton.dataset.wjCollapseAction = "toggle"
      toggleButton.dataset.wjCollapseText = "Collapse all"
      toggleButton.dataset.wjExpandText = "Expand all"
      const toggleOpen = clickEvent(toggleButton)
      node.dispatch("click", toggleOpen.event)
      assert.equal(divCollapsible.unfolded.style.display, "block")
      assert.equal(detailsCollapsible.open, true)
      assert.equal(detailsWj.open, true)
      assert.equal(toggleButton.textContent, "Collapse all")

      const toggleClosed = clickEvent(toggleButton)
      node.dispatch("click", toggleClosed.event)
      assert.equal(divCollapsible.unfolded.style.display, "none")
      assert.equal(detailsCollapsible.open, false)
      assert.equal(detailsWj.open, false)
      assert.equal(toggleButton.textContent, "Expand all")

      const silentToggle = makeElement(documentObject, "button", { parent: scope })
      silentToggle.dataset.wjCollapseAction = "toggle"
      silentToggle.textContent = "unchanged"
      node.dispatch("click", clickEvent(silentToggle).event)
      assert.equal(silentToggle.textContent, "unchanged")

      const invalidButton = makeElement(documentObject, "button", { parent: scope })
      invalidButton.dataset.wjCollapseAction = "invalid"
      const invalidEvent = clickEvent(invalidButton)
      node.dispatch("click", invalidEvent.event)
      assert.equal(invalidEvent.calls.preventDefault, 0)

      const fallbackScopeButton = makeElement(documentObject, "button", { parent: node })
      fallbackScopeButton.dataset.wjCollapseAction = "expand"
      const fallbackEvent = clickEvent(fallbackScopeButton)
      node.dispatch("click", fallbackEvent.event)
      assert.equal(fallbackEvent.calls.preventDefault, 1)
      assert.equal(divCollapsible.unfolded.style.display, "block")

      const outsideButton = makeElement(documentObject, "button")
      outsideButton.dataset.wjCollapseAction = "expand"
      const outsideEvent = clickEvent(outsideButton)
      node.dispatch("click", outsideEvent.event)
      assert.equal(outsideEvent.calls.preventDefault, 0)

      const nonElementEvent = clickEvent({})
      node.dispatch("click", nonElementEvent.event)
      assert.equal(nonElementEvent.calls.preventDefault, 0)

      const innerTarget = makeElement(documentObject, "span", {
        parent: expandButton
      })
      const innerClick = clickEvent(innerTarget)
      node.dispatch("click", innerClick.event)
      assert.equal(innerClick.calls.preventDefault, 1)

      action.destroy()
    })
  })

  it("handles keyboard collapsible activation and non-activating keys", async () => {
    await runWithGlobals(baseDom(), async () => {
      const view = new FakeWindow()
      const documentObject = new FakeDocument(view)
      const node = makeElement(documentObject, "div")
      const collapsible = buildCollapsible(documentObject, node)
      collapsible.unfolded.style.display = "none"
      const action = wikidotCollapsibles(node as unknown as HTMLElement)

      const showKey = clickEvent(collapsible.showLink, { key: " " })
      node.dispatch("keydown", showKey.event)
      assert.equal(collapsible.folded.style.display, "none")
      assert.equal(collapsible.unfolded.style.display, "block")
      assert.equal(showKey.calls.preventDefault, 1)

      const hideKey = clickEvent(collapsible.hideLink, { key: "Spacebar" })
      node.dispatch("keydown", hideKey.event)
      assert.equal(collapsible.folded.style.display, "block")
      assert.equal(collapsible.unfolded.style.display, "none")
      assert.equal(hideKey.calls.preventDefault, 1)

      const enterKey = clickEvent(collapsible.showLink, { key: "Enter" })
      node.dispatch("keydown", enterKey.event)
      assert.equal(enterKey.calls.preventDefault, 0)

      const otherKey = clickEvent(collapsible.showLink, { key: "a" })
      node.dispatch("keydown", otherKey.event)
      assert.equal(otherKey.calls.preventDefault, 0)

      const plainTarget = makeElement(documentObject, "div", { parent: node })
      const plainKey = clickEvent(plainTarget, { key: " " })
      node.dispatch("keydown", plainKey.event)
      assert.equal(plainKey.calls.preventDefault, 0)

      const invalidLink = makeElement(documentObject, "a", {
        className: "collapsible-block-link",
        parent: node
      })
      const invalidKey = clickEvent(invalidLink, { key: " " })
      node.dispatch("keydown", invalidKey.event)
      assert.equal(invalidKey.calls.preventDefault, 0)

      const nonElementKey = clickEvent({}, { key: " " })
      node.dispatch("keydown", nonElementKey.event)
      assert.equal(nonElementKey.calls.preventDefault, 0)

      const accordionLink = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      accordionLink.setAttribute("data-toggle", "collapse")
      accordionLink.setAttribute("href", "#panel")
      makeElement(documentObject, "div", { id: "panel", parent: node })
      const accordionEnter = clickEvent(accordionLink, { key: "Enter" })
      node.dispatch("keydown", accordionEnter.event)
      assert.equal(accordionEnter.calls.preventDefault, 1)

      const accordionInvalidTarget = clickEvent({}, { key: "Enter" })
      node.dispatch("keydown", accordionInvalidTarget.event)
      assert.equal(accordionInvalidTarget.calls.preventDefault, 0)

      const plainAccordionPanel = makeElement(documentObject, "div", { parent: node })
      assert.ok(plainAccordionPanel)

      const missingAccordionLink = makeElement(documentObject, "a", {
        className: "accordion-toggle",
        parent: node
      })
      missingAccordionLink.setAttribute("data-toggle", "collapse")
      missingAccordionLink.setAttribute("href", "#missingPanel")
      const missingAccordionEnter = clickEvent(missingAccordionLink, { key: "Enter" })
      node.dispatch("keydown", missingAccordionEnter.event)
      assert.equal(missingAccordionEnter.calls.preventDefault, 0)

      action.destroy()
    })
  })
})

interface MemoryStorage extends OfflineOffsetStorageLike {
  readonly data: Map<string, string>
  getItemCalls: number
  setItemCalls: number
  removeItemCalls: number
}

const createMemoryStorage = (initial: Record<string, string> = {}): MemoryStorage => {
  const data = new Map<string, string>(Object.entries(initial))
  const storage: MemoryStorage = {
    data,
    getItemCalls: 0,
    setItemCalls: 0,
    removeItemCalls: 0,
    getItem(key) {
      storage.getItemCalls += 1
      return data.get(key) ?? null
    },
    setItem(key, value) {
      storage.setItemCalls += 1
      data.set(key, value)
    },
    removeItem(key) {
      storage.removeItemCalls += 1
      data.delete(key)
    }
  }
  return storage
}

const entry = (
  slug: string,
  offset: number,
  overrides: Partial<OfflinePageOffsetEntry> = {}
): OfflinePageOffsetEntry => ({
  slug,
  offset,
  url: buildOffsetUrl(slug, offset),
  title: `Title ${offset}`,
  html: `<p>${offset}</p>`,
  cachedAt: 1000 + offset,
  ...overrides
})

describe("offline page offsets coverage", () => {
  it("builds offset URLs and parses offset paths with strict guards", () => {
    assert.equal(DEFAULT_MAX_PRELOADED_OFFSETS, 50)
    assert.equal(buildOffsetUrl("  /SCP-2998/ ", 3), "/scp-2998/offset/3")
    const origin = "https://scp-wiki.example"
    assert.equal(parseOffsetFromPath("/scp-2998/offset/0", "scp-2998", origin), 0)
    assert.equal(parseOffsetFromPath("/SCP-2998/OFFSET/3/", "scp-2998", origin), 3)
    assert.equal(
      parseOffsetFromPath(
        "https://scp-wiki.example/scp-2998/offset/2",
        "scp-2998",
        origin
      ),
      2
    )
    assert.equal(parseOffsetFromPath("/scp-2998/offset/1", "   ", origin), null)
    assert.equal(parseOffsetFromPath("http://[", "scp-2998", origin), null)
    assert.equal(parseOffsetFromPath("/scp-2998/offset/1", "scp-2998", "not a url"), null)
    assert.equal(
      parseOffsetFromPath("https://evil.example/scp-2998/offset/1", "scp-2998", origin),
      null
    )
    assert.equal(parseOffsetFromPath("/scp-2998/offset", "scp-2998", origin), null)
    assert.equal(
      parseOffsetFromPath("/scp-2998/offset/1/extra", "scp-2998", origin),
      null
    )
    assert.equal(parseOffsetFromPath("/other/offset/1", "scp-2998", origin), null)
    assert.equal(parseOffsetFromPath("/scp-2998/other/1", "scp-2998", origin), null)
    assert.equal(parseOffsetFromPath("/scp-2998/offset/abc", "scp-2998", origin), null)
    assert.equal(
      parseOffsetFromPath("/scp-2998/offset/9007199254740992", "scp-2998", origin),
      null
    )
  })

  it("extracts offset links from HTML and DOM roots", async () => {
    await runWithGlobals(baseDom(), async () => {
      const html = `
        <a href="/scp-2998/offset/2">two</a>
        <a href='/scp-2998/offset/1'>one</a>
        <a href="/scp-2998/offset/2">dup</a>
        <a href="/other/offset/9">other</a>
        <a href="/scp-2998/offset/3">three</a>
      `
      assert.deepEqual(
        extractOffsetLinksFromHtml(html, "scp-2998", "https://scp-wiki.example"),
        [1, 2, 3]
      )
      assert.deepEqual(
        extractOffsetLinksFromHtml(html, "scp-2998", "https://scp-wiki.example", 2),
        [1, 2]
      )
      assert.deepEqual(
        extractOffsetLinksFromHtml(
          "<a href='/scp-2998/offset/0'>zero</a>",
          "scp-2998",
          "https://scp-wiki.example"
        ),
        [0]
      )

      const view = new FakeWindow()
      const documentObject = new FakeDocument(view)
      const root = makeElement(documentObject, "div")
      const validOne = makeElement(documentObject, "a", { parent: root })
      validOne.setAttribute("href", "/scp-2998/offset/2")
      const duplicate = makeElement(documentObject, "a", { parent: root })
      duplicate.setAttribute("href", "/scp-2998/offset/2")
      const emptyHref = makeElement(documentObject, "a", { parent: root })
      emptyHref.setAttribute("href", "")
      const invalid = makeElement(documentObject, "a", { parent: root })
      invalid.setAttribute("href", "/scp-2998/offset/no")
      const missingAttr = makeElement(documentObject, "a")
      const validZero = makeElement(documentObject, "a", { parent: root })
      validZero.setAttribute("href", "/scp-2998/offset/0")
      const anchors = [missingAttr, validOne, emptyHref, duplicate, invalid, validZero]
      const originalQuery = root.querySelectorAll.bind(root)
      root.querySelectorAll = (selector: string) =>
        selector === "a[href]" ? anchors : originalQuery(selector)
      assert.deepEqual(
        extractOffsetLinksFromRoot(
          root as unknown as ParentNode,
          "scp-2998",
          "https://scp-wiki.example"
        ),
        [0, 2]
      )
      assert.deepEqual(
        extractOffsetLinksFromRoot(
          root as unknown as ParentNode,
          "scp-2998",
          "https://scp-wiki.example",
          1
        ),
        [2]
      )
    })
  })

  it("extracts page content through DOMParser and the regex fallback", async () => {
    class FakeDOMParser {
      static parsed: { html: string; type: string }[] = []
      result: { title?: string; content: { innerHTML: string } | null } = {
        title: "Parsed title",
        content: { innerHTML: "<p>parsed</p>" }
      }
      parseFromString(html: string, type: string) {
        FakeDOMParser.parsed.push({ html, type })
        return {
          title: this.result.title,
          getElementById: (id: string) =>
            id === "page-content" ? this.result.content : null
        }
      }
    }
    await runWithGlobals(baseDom({ DOMParser: FakeDOMParser }), async () => {
      assert.deepEqual(extractPageContentFromDocumentHtml("<html></html>"), {
        title: "Parsed title",
        html: "<p>parsed</p>"
      })
      assert.equal(FakeDOMParser.parsed[0].type, "text/html")
      assert.equal(FakeDOMParser.parsed[0].html, "<html></html>")
    })
    class UntitledDOMParser extends FakeDOMParser {
      override result: { title?: string; content: { innerHTML: string } | null } = {
        title: undefined,
        content: { innerHTML: "<p>parsed</p>" }
      }
    }
    await runWithGlobals(baseDom({ DOMParser: UntitledDOMParser }), async () => {
      assert.deepEqual(extractPageContentFromDocumentHtml("<html></html>"), {
        title: "",
        html: "<p>parsed</p>"
      })
    })
    class MissingContentDOMParser extends FakeDOMParser {
      override result: { title?: string; content: { innerHTML: string } | null } = {
        title: undefined,
        content: null
      }
    }
    await runWithGlobals(baseDom({ DOMParser: MissingContentDOMParser }), async () => {
      assert.equal(extractPageContentFromDocumentHtml("<html></html>"), null)
    })

    await runWithGlobals(baseDom({ DOMParser: undefined }), async () => {
      const nested =
        '<html><head></head><body><div id="page-content"><div class="self"/><p>ok</p></div><div id="footer">Footer</div></body></html>'
      assert.deepEqual(extractPageContentFromDocumentHtml(nested), {
        title: "",
        html: '<div class="self"/><p>ok</p>'
      })
      const titled = `<title>  Spaced Title  </title><div id='page-content'><p>single</p></div>`
      assert.deepEqual(extractPageContentFromDocumentHtml(titled), {
        title: "Spaced Title",
        html: "<p>single</p>"
      })
      assert.equal(
        extractPageContentFromDocumentHtml("<div><p>no content</p></div>"),
        null
      )
      assert.equal(
        extractPageContentFromDocumentHtml('<div id="page-content"><div>unclosed'),
        null
      )
      assert.equal(
        extractPageContentFromDocumentHtml("<div id=page-content><p>x</p></div>"),
        null
      )
    })
  })

  it("stores, reads, overwrites, clears, and reports storage failures", async () => {
    await runWithGlobals(baseDom(), async () => {
      const storage = createMemoryStorage()
      const store = new OfflinePageOffsetStore(storage, "https://scp-wiki.example")
      assert.deepEqual(store.getAllForPage("scp-2998"), {})
      assert.equal(store.get("scp-2998", 0), null)

      const first = entry("/SCP-2998/", 0)
      assert.equal(store.set(first), true)
      assert.equal(storage.setItemCalls, 1)
      assert.equal(
        storage.data.has("wikijump:offline-offsets:v1:https://scp-wiki.example:scp-2998"),
        true
      )
      assert.deepEqual(store.get("scp-2998", 0), first)
      assert.equal(store.get("scp-2998", 1), null)

      const second = entry("scp-2998", 2)
      assert.equal(store.set(second), true)
      assert.deepEqual(store.getAllForPage("scp-2998"), {
        0: first,
        2: second
      })

      const overwritten = entry("scp-2998", 0, { title: "Overwritten" })
      assert.equal(store.set(overwritten), true)
      assert.equal(store.get("scp-2998", 0)?.title, "Overwritten")

      store.clearForPage("scp-2998")
      assert.equal(storage.removeItemCalls, 1)
      assert.equal(store.get("scp-2998", 0), null)

      const nullStore = new OfflinePageOffsetStore(null)
      assert.deepEqual(nullStore.getAllForPage("scp-2998"), {})
      assert.equal(nullStore.get("scp-2998", 0), null)
      assert.equal(nullStore.set(entry("scp-2998", 0)), false)
      nullStore.clearForPage("scp-2998")

      const throwingGet = createMemoryStorage()
      throwingGet.getItem = () => {
        throw new Error("get failed")
      }
      assert.deepEqual(
        new OfflinePageOffsetStore(throwingGet).getAllForPage("scp-2998"),
        {}
      )

      const throwingSet = createMemoryStorage()
      throwingSet.setItem = () => {
        throw new Error("set failed")
      }
      assert.equal(
        new OfflinePageOffsetStore(throwingSet).set(entry("scp-2998", 0)),
        false
      )

      const throwingRemove = createMemoryStorage()
      throwingRemove.removeItem = () => {
        throw new Error("remove failed")
      }
      assert.doesNotThrow(() =>
        new OfflinePageOffsetStore(throwingRemove).clearForPage("scp-2998")
      )

      const rawStorage = (value: string | null): OfflineOffsetStorageLike => ({
        getItem: () => value,
        setItem: () => {},
        removeItem: () => {}
      })
      assert.deepEqual(
        new OfflinePageOffsetStore(rawStorage(null)).getAllForPage("scp-2998"),
        {}
      )
      assert.deepEqual(
        new OfflinePageOffsetStore(rawStorage("not json")).getAllForPage("scp-2998"),
        {}
      )
      assert.deepEqual(
        new OfflinePageOffsetStore(rawStorage("null")).getAllForPage("scp-2998"),
        {}
      )
      assert.deepEqual(
        new OfflinePageOffsetStore(rawStorage("5")).getAllForPage("scp-2998"),
        {}
      )

      const mixed = {
        abc: entry("scp-2998", 1),
        "1": entry("scp-2998", 1),
        "2": { html: "no url" },
        "3": { url: "/url" },
        "4": null,
        "5": "not an entry",
        "6": entry("scp-2998", 6)
      }
      const mixedStore = new OfflinePageOffsetStore(rawStorage(JSON.stringify(mixed)))
      assert.deepEqual(Object.keys(mixedStore.getAllForPage("scp-2998")), ["1", "6"])
    })
  })

  it("creates browser offset stores across storage and window availability", async () => {
    await runWithGlobals(baseDom(), async () => {
      const storage = createMemoryStorage()
      const restore = installDomGlobals({
        localStorage: storage,
        window: { location: { origin: "https://scp-wiki.example" } }
      })
      try {
        const store = createBrowserOfflineOffsetStore()
        const value = entry("scp-2998", 0)
        assert.equal(store.set(value), true)
        assert.equal(
          storage.data.has(
            "wikijump:offline-offsets:v1:https://scp-wiki.example:scp-2998"
          ),
          true
        )
        assert.deepEqual(store.get("scp-2998", 0), value)
      } finally {
        restore()
      }

      const restoreNoGlobals = installDomGlobals({
        localStorage: undefined,
        window: undefined
      })
      try {
        const store = createBrowserOfflineOffsetStore()
        assert.equal(store.set(entry("scp-2998", 0)), false)
      } finally {
        restoreNoGlobals()
      }

      const storageOnly = createMemoryStorage()
      const restoreStorageOnly = installDomGlobals({
        localStorage: storageOnly,
        window: undefined
      })
      try {
        const store = createBrowserOfflineOffsetStore()
        assert.equal(store.set(entry("scp-2998", 0)), true)
        assert.equal(storageOnly.data.has("wikijump:offline-offsets:v1::scp-2998"), true)
      } finally {
        restoreStorageOnly()
      }

      const restoreWindowOnly = installDomGlobals({
        localStorage: undefined,
        window: { location: { origin: "https://scp-wiki.example" } }
      })
      try {
        const store = createBrowserOfflineOffsetStore()
        assert.equal(store.set(entry("scp-2998", 0)), false)
      } finally {
        restoreWindowOnly()
      }
    })
  })

  it("preloads chained offsets with failures, fallbacks, limits, and signals", async () => {
    await runWithGlobals(baseDom(), async () => {
      const origin = "https://scp-wiki.example"
      const storage = createMemoryStorage()
      const store = new OfflinePageOffsetStore(storage, origin)
      const requested: string[] = []
      const fetcher: typeof fetch = async (input) => {
        const url = typeof input === "string" ? input : input.toString()
        requested.push(url)
        if (url.endsWith("/offset/1")) {
          return new Response("missing", { status: 404 })
        }
        if (url.endsWith("/offset/3")) {
          return new Response("<html><body><p>no page content here</p></body></html>", {
            status: 200
          })
        }
        if (url.endsWith("/offset/2")) {
          return new Response(
            `<html><head><title>Page 2</title></head><body><div id="page-content"><p>two</p><a href="/scp-2998/offset/3">three</a><a href="/scp-2998/offset/4">four</a><a href="/scp-2998/offset/5">five</a></div></body></html>`,
            { status: 200 }
          )
        }
        if (url.endsWith("/offset/4")) {
          return new Response(
            `<html><head></head><body><div id="page-content"><p>four</p></div></body></html>`,
            { status: 200 }
          )
        }
        return new Response("other", { status: 404 })
      }
      const controller = new AbortController()
      const stored = await preloadPageOffsetsForOfflineReading({
        slug: "SCP-2998/",
        currentOffset: 5,
        currentTitle: "Current",
        currentHtml:
          '<a href="/scp-2998/offset/1">1</a><a href="/scp-2998/offset/2">2</a><a href="/scp-2998/offset/5">5</a>',
        baseOrigin: origin,
        store,
        fetcher,
        signal: controller.signal,
        maxOffsets: 10
      })
      assert.deepEqual(stored, [2, 4, 5])
      assert.deepEqual(requested, [
        "/scp-2998/offset/1",
        "/scp-2998/offset/2",
        "/scp-2998/offset/3",
        "/scp-2998/offset/4"
      ])
      assert.equal(store.get("scp-2998", 5)?.title, "Current")
      assert.equal(store.get("scp-2998", 2)?.title, "Page 2")
      assert.equal(store.get("scp-2998", 4)?.title, "Current")
      assert.equal(store.get("scp-2998", 1), null)
    })

    await runWithGlobals(baseDom({ fetch: undefined }), async () => {
      const store = new OfflinePageOffsetStore(createMemoryStorage())
      const fetcher: typeof fetch = async () => new Response("ok", { status: 200 })
      assert.deepEqual(
        await preloadPageOffsetsForOfflineReading({
          slug: "   ",
          currentOffset: 0,
          currentTitle: "Current",
          currentHtml: "",
          baseOrigin: "https://scp-wiki.example",
          store,
          fetcher
        }),
        []
      )
      assert.deepEqual(
        await preloadPageOffsetsForOfflineReading({
          slug: "scp-2998",
          currentOffset: 0,
          currentTitle: "Current",
          currentHtml: "",
          baseOrigin: "https://scp-wiki.example",
          store
        }),
        []
      )
    })

    await runWithGlobals(
      baseDom({
        fetch: async () =>
          new Response('<div id="page-content">ok</div>', { status: 200 })
      }),
      async () => {
        const store = new OfflinePageOffsetStore(createMemoryStorage())
        const stored = await preloadPageOffsetsForOfflineReading({
          slug: "scp-2998",
          currentOffset: 0,
          currentTitle: "Current",
          currentHtml: '<a href="/scp-2998/offset/1">1</a>',
          baseOrigin: "https://scp-wiki.example",
          store
        })
        assert.deepEqual(stored, [0, 1])
      }
    )

    await runWithGlobals(baseDom(), async () => {
      const store = new OfflinePageOffsetStore(createMemoryStorage())
      let fetchCalls = 0
      const fetcher: typeof fetch = async () => {
        fetchCalls += 1
        return new Response('<div id="page-content">ok</div>', { status: 200 })
      }
      const limited = await preloadPageOffsetsForOfflineReading({
        slug: "scp-2998",
        currentOffset: 0,
        currentTitle: "Current",
        currentHtml: '<a href="/scp-2998/offset/1">1</a>',
        baseOrigin: "https://scp-wiki.example",
        store,
        fetcher,
        maxOffsets: 1
      })
      assert.deepEqual(limited, [0])
      assert.equal(fetchCalls, 0)

      const abortedController = new AbortController()
      abortedController.abort()
      const aborted = await preloadPageOffsetsForOfflineReading({
        slug: "scp-2998",
        currentOffset: 0,
        currentTitle: "Current",
        currentHtml: '<a href="/scp-2998/offset/1">1</a>',
        baseOrigin: "https://scp-wiki.example",
        store,
        fetcher,
        signal: abortedController.signal
      })
      assert.deepEqual(aborted, [0])
      assert.equal(fetchCalls, 0)

      const nullStore = new OfflinePageOffsetStore(null)
      const falseCurrent = await preloadPageOffsetsForOfflineReading({
        slug: "scp-2998",
        currentOffset: 0,
        currentTitle: "Current",
        currentHtml: "",
        baseOrigin: "https://scp-wiki.example",
        store: nullStore,
        fetcher
      })
      assert.deepEqual(falseCurrent, [])
      assert.equal(fetchCalls, 0)

      const caughtStore = new OfflinePageOffsetStore(createMemoryStorage())
      const continued = await preloadPageOffsetsForOfflineReading({
        slug: "scp-2998",
        currentOffset: 0,
        currentTitle: "Current",
        currentHtml:
          '<a href="/scp-2998/offset/1">1</a><a href="/scp-2998/offset/2">2</a>',
        baseOrigin: "https://scp-wiki.example",
        store: caughtStore,
        maxOffsets: 3,
        fetcher: async (input) => {
          const url = typeof input === "string" ? input : input.toString()
          if (url.endsWith("/offset/1")) throw new Error("network")
          return new Response('<div id="page-content"><p>two</p></div>', { status: 200 })
        }
      })
      assert.deepEqual(continued, [0, 2])

      const abortingController = new AbortController()
      let abortedFetchCalls = 0
      const stopped = await preloadPageOffsetsForOfflineReading({
        slug: "scp-2998",
        currentOffset: 0,
        currentTitle: "Current",
        currentHtml:
          '<a href="/scp-2998/offset/1">1</a><a href="/scp-2998/offset/2">2</a>',
        baseOrigin: "https://scp-wiki.example",
        store,
        signal: abortingController.signal,
        maxOffsets: 3,
        fetcher: async () => {
          abortedFetchCalls += 1
          abortingController.abort()
          throw new Error("aborted")
        }
      })
      assert.deepEqual(stopped, [0])
      assert.equal(abortedFetchCalls, 1)

      const partiallyFailingStorage = createMemoryStorage()
      const failingStore = new OfflinePageOffsetStore(partiallyFailingStorage)
      const originalSetItem = partiallyFailingStorage.setItem.bind(
        partiallyFailingStorage
      )
      let writes = 0
      partiallyFailingStorage.setItem = (key, value) => {
        writes += 1
        if (writes > 1) throw new Error("quota")
        originalSetItem(key, value)
      }
      const partial = await preloadPageOffsetsForOfflineReading({
        slug: "scp-2998",
        currentOffset: 0,
        currentTitle: "Current",
        currentHtml: '<a href="/scp-2998/offset/1">1</a>',
        baseOrigin: "https://scp-wiki.example",
        store: failingStore,
        fetcher: async () =>
          new Response(
            '<div id="page-content"><a href="/scp-2998/offset/2">2</a></div>',
            { status: 200 }
          )
      })
      assert.deepEqual(partial, [0])
      assert.equal(failingStore.get("scp-2998", 0)?.title, "Current")
      assert.equal(failingStore.get("scp-2998", 1), null)
    })
  })

  it("installs offline click navigation with guards, history, and cleanup", async () => {
    await runWithGlobals(
      baseDom({
        navigator: { onLine: false },
        document: { title: "Original" },
        window: {
          history: { pushState: () => {} },
          scrollTo: () => {}
        }
      }),
      async () => {
        const storage = createMemoryStorage()
        const store = new OfflinePageOffsetStore(storage, "https://scp-wiki.example")
        const cached = entry("scp-2998", 2, {
          title: "Cached title",
          html: "<p>cached</p>"
        })
        store.set(cached)
        const root = makeElement(new FakeDocument(new FakeWindow()), "div")
        const pushed: [unknown, string, string | undefined][] = []
        const scrolled: [number, number][] = []
        const documentObject = globalThis.document as { title: string }
        const windowObject = globalThis.window as {
          history: { pushState: (data: unknown, unused: string, url?: string) => void }
          scrollTo: (x: number, y: number) => void
        }
        windowObject.history.pushState = (data, unused, url) => {
          pushed.push([data, unused, url])
        }
        windowObject.scrollTo = (x, y) => {
          scrolled.push([x, y])
        }
        const swaps: OfflinePageOffsetEntry[] = []
        const cleanup = installOfflineOffsetNavigation({
          root: root as unknown as HTMLElement,
          slug: "scp-2998",
          baseOrigin: "https://scp-wiki.example",
          store,
          onSwap: (swapped) => swaps.push(swapped)
        })

        const anchor = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        anchor.setAttribute("href", "/scp-2998/offset/2")
        const click = clickEvent(anchor)
        root.dispatch("click", click.event)
        assert.equal(click.calls.preventDefault, 1)
        assert.equal(root.innerHTML, "<p>cached</p>")
        assert.equal(documentObject.title, "Cached title")
        assert.deepEqual(pushed, [[null, "", cached.url]])
        assert.deepEqual(scrolled, [[0, 0]])
        assert.deepEqual(swaps, [cached])

        const guards: Record<string, unknown>[] = [
          { defaultPrevented: true },
          { button: 1 },
          { metaKey: true },
          { ctrlKey: true },
          { shiftKey: true },
          { altKey: true }
        ]
        for (const guard of guards) {
          root.innerHTML = "unchanged"
          const event = clickEvent(anchor, guard)
          root.dispatch("click", event.event)
          assert.equal(event.calls.preventDefault, 0)
          assert.equal(root.innerHTML, "unchanged")
        }

        root.innerHTML = "unchanged"
        const nonElement = clickEvent({})
        root.dispatch("click", nonElement.event)
        assert.equal(nonElement.calls.preventDefault, 0)

        const plain = makeElement(new FakeDocument(new FakeWindow()), "div", {
          parent: root
        })
        const plainClick = clickEvent(plain)
        root.dispatch("click", plainClick.event)
        assert.equal(plainClick.calls.preventDefault, 0)

        const emptyHref = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        emptyHref.setAttribute("href", "")
        const emptyClick = clickEvent(emptyHref)
        root.dispatch("click", emptyClick.event)
        assert.equal(emptyClick.calls.preventDefault, 0)

        const wrongSlug = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        wrongSlug.setAttribute("href", "/other/offset/2")
        const wrongSlugClick = clickEvent(wrongSlug)
        root.dispatch("click", wrongSlugClick.event)
        assert.equal(wrongSlugClick.calls.preventDefault, 0)

        const uncached = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        uncached.setAttribute("href", "/scp-2998/offset/9")
        const uncachedClick = clickEvent(uncached)
        root.dispatch("click", uncachedClick.event)
        assert.equal(uncachedClick.calls.preventDefault, 0)

        cleanup()
        assert.equal(root.listeners.get("click")?.size ?? 0, 0)
        root.innerHTML = "after cleanup"
        root.dispatch("click", clickEvent(anchor).event)
        assert.equal(root.innerHTML, "after cleanup")
      }
    )

    await runWithGlobals(
      baseDom({
        navigator: { onLine: true },
        document: { title: "Online" },
        window: undefined
      }),
      async () => {
        const store = new OfflinePageOffsetStore(createMemoryStorage())
        store.set(entry("scp-2998", 1, { title: "" }))
        const root = makeElement(new FakeDocument(new FakeWindow()), "div")
        const anchor = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        anchor.setAttribute("href", "/scp-2998/offset/1")
        const cleanup = installOfflineOffsetNavigation({
          root: root as unknown as HTMLElement,
          slug: "scp-2998",
          baseOrigin: "https://scp-wiki.example",
          store
        })
        const event = clickEvent(anchor)
        root.dispatch("click", event.event)
        assert.equal(event.calls.preventDefault, 0)

        const cleanupForced = installOfflineOffsetNavigation({
          root: root as unknown as HTMLElement,
          slug: "scp-2998",
          baseOrigin: "https://scp-wiki.example",
          store,
          isOffline: () => true
        })
        const forcedEvent = clickEvent(anchor)
        root.dispatch("click", forcedEvent.event)
        assert.equal(forcedEvent.calls.preventDefault, 1)
        assert.equal(root.innerHTML, entry("scp-2998", 1).html)
        assert.equal((globalThis.document as { title: string }).title, "Online")
        cleanup()
        cleanupForced()
      }
    )

    await runWithGlobals(
      baseDom({
        navigator: undefined,
        document: undefined,
        window: {
          history: {},
          scrollTo: undefined
        }
      }),
      async () => {
        const store = new OfflinePageOffsetStore(createMemoryStorage())
        const cached = entry("scp-2998", 3, {
          title: "Title",
          html: "<p>three</p>"
        })
        store.set(cached)
        const root = makeElement(new FakeDocument(new FakeWindow()), "div")
        const anchor = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        anchor.setAttribute("href", "/scp-2998/offset/3")
        const cleanup = installOfflineOffsetNavigation({
          root: root as unknown as HTMLElement,
          slug: "scp-2998",
          baseOrigin: "https://scp-wiki.example",
          store,
          isOffline: () => true
        })
        const event = clickEvent(anchor)
        root.dispatch("click", event.event)
        assert.equal(event.calls.preventDefault, 1)
        assert.equal(root.innerHTML, "<p>three</p>")
        cleanup()
      }
    )

    await runWithGlobals(
      baseDom({
        navigator: { onLine: false },
        document: undefined,
        window: {
          history: { pushState: () => {} },
          scrollTo: undefined
        }
      }),
      async () => {
        const store = new OfflinePageOffsetStore(createMemoryStorage())
        const cached = entry("scp-2998", 4, {
          title: "Title",
          html: "<p>four</p>"
        })
        store.set(cached)
        const root = makeElement(new FakeDocument(new FakeWindow()), "div")
        const anchor = makeElement(new FakeDocument(new FakeWindow()), "a", {
          parent: root
        })
        anchor.setAttribute("href", "/scp-2998/offset/4")
        const cleanup = installOfflineOffsetNavigation({
          root: root as unknown as HTMLElement,
          slug: "scp-2998",
          baseOrigin: "https://scp-wiki.example",
          store
        })
        const event = clickEvent(anchor)
        root.dispatch("click", event.event)
        assert.equal(event.calls.preventDefault, 1)
        assert.equal(root.innerHTML, "<p>four</p>")
        cleanup()
      }
    )
  })
})
