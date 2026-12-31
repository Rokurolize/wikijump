import assert from "node:assert/strict"
import test from "node:test"
import vm from "node:vm"

import { _BRIDGE_SOURCE, GET } from "../src/routes/-/compare-pane-bridge.js/+server.ts"

type AnyRecord = Record<string, unknown>
type Listener = (event: AnyRecord) => void

class FakeElement {
  readonly tagName: string
  readonly children: FakeElement[] = []
  readonly classSet = new Set<string>()
  readonly attributes = new Map<string, string>()
  readonly style: Record<string, string> = {}
  scrollHeight = 0
  parentElement: FakeElement | null = null
  textContent = ""
  id = ""
  scrollIntoViewCalls: AnyRecord[] = []
  clickCalls = 0
  onClick: (() => void) | undefined

  constructor(tagName: string, className = "") {
    this.tagName = tagName.toUpperCase()
    for (const name of className.split(/\s+/u).filter(Boolean)) this.classSet.add(name)
  }

  get classList() {
    return {
      add: (...names: string[]) => names.forEach((name) => this.classSet.add(name)),
      remove: (...names: string[]) => names.forEach((name) => this.classSet.delete(name)),
      contains: (name: string) => this.classSet.has(name),
      replace: (oldName: string, newName: string) => {
        if (!this.classSet.has(oldName)) return false
        this.classSet.delete(oldName)
        this.classSet.add(newName)
        return true
      }
    }
  }

  appendChild(child: FakeElement) {
    child.parentElement = this
    this.children.push(child)
    return child
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, String(value))
    if (name === "id") this.id = String(value)
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  hasAttribute(name: string) {
    return this.attributes.has(name)
  }

  matches(selector: string) {
    const simple = selector.trim()
    const tag = /^[a-z]+/iu.exec(simple)?.[0]
    if (tag && this.tagName !== tag.toUpperCase()) return false
    for (const cls of simple.matchAll(/\.([\w-]+)/gu)) {
      if (!this.classSet.has(cls[1])) return false
    }
    if (simple.includes("[href]") && !this.attributes.has("href")) return false
    return true
  }

  closest(selector: string): FakeElement | null {
    const find = (node: FakeElement | null): FakeElement | null => {
      if (!node) return null
      if (
        selector === "a.collapsible-block-link" &&
        node.matches("a.collapsible-block-link")
      ) {
        return node
      }
      if (selector === "div.collapsible-block" && node.matches("div.collapsible-block")) {
        return node
      }
      if (
        selector === ".collapsible-block-unfolded-link" &&
        node.matches(".collapsible-block-unfolded-link")
      ) {
        return node
      }
      if (selector === ".yui-nav > li > a" && node.matches("a")) {
        if (node.parentElement?.parentElement?.matches(".yui-nav")) return node
      }
      if (selector === ".yui-navset" && node.matches(".yui-navset")) return node
      if (
        selector === "ul.modal-wrapper > li.unfolded .foldable-list-container" &&
        node.matches(".foldable-list-container")
      ) {
        if (
          node.parentElement?.matches("li.unfolded") &&
          node.parentElement.parentElement?.matches("ul.modal-wrapper")
        ) {
          return node
        }
      }
      if (selector === "li" && node.matches("li")) return node
      if (selector === "a[href]" && node.matches("a[href]")) return node
      return find(node.parentElement)
    }
    return find(this)
  }

  querySelectorAll(selector: string): FakeElement[] {
    const direct = selector.startsWith(":scope > ")
    const query = direct ? selector.slice(9) : selector
    const descendants = direct
      ? this.children
      : this.children.flatMap((child) => [child, ...child.querySelectorAll(selector)])
    if (query === ".yui-nav > li") {
      return this.children
        .filter((child) => child.matches(".yui-nav"))
        .flatMap((nav) => nav.children.filter((item) => item.matches("li")))
    }
    if (
      query === ".collapsible-block-folded" ||
      query === ".collapsible-block-unfolded" ||
      query === ".collapsible-block-unfolded-link"
    ) {
      return descendants.filter((child) => child.matches(query))
    }
    if (
      query === "a.collapsible-block-link" ||
      query === ".collapsible-block-unfolded-link > a.collapsible-block-link"
    ) {
      if (query.includes("unfolded-link >")) {
        return descendants.flatMap((child) =>
          child.matches(".collapsible-block-unfolded-link")
            ? child.children.filter((link) => link.matches("a.collapsible-block-link"))
            : []
        )
      }
      return descendants.filter((child) => child.matches("a.collapsible-block-link"))
    }
    if (query === "a") return descendants.filter((child) => child.matches("a"))
    return descendants.filter((child) => child.matches(query))
  }

  querySelector(selector: string) {
    return this.querySelectorAll(selector)[0] ?? null
  }

  click() {
    this.clickCalls += 1
    this.onClick?.()
  }

  scrollIntoView(options: AnyRecord) {
    this.scrollIntoViewCalls.push(options)
  }

  contains(node: FakeElement | null) {
    for (
      let current: FakeElement | null = node;
      current;
      current = current.parentElement
    ) {
      if (current === this) return true
    }
    return false
  }
}

class FakeDocument {
  readonly documentElement = new FakeElement("html")
  readonly head = new FakeElement("head")
  readonly body = new FakeElement("body")
  readonly listeners = new Map<string, Listener[]>()
  readonly elementsByName = new Map<string, FakeElement[]>()
  readyState = "complete"
  title = "Example"
  constructor() {
    this.documentElement.appendChild(this.head)
    this.documentElement.appendChild(this.body)
    this.documentElement.scrollHeight = 2000
    this.body.scrollHeight = 2000
  }
  addEventListener(type: string, listener: Listener) {
    const list = this.listeners.get(type) ?? []
    list.push(listener)
    this.listeners.set(type, list)
  }
  emit(type: string, event: AnyRecord) {
    for (const listener of this.listeners.get(type) ?? []) listener(event)
  }
  createElement(tagName: string) {
    return new FakeElement(tagName)
  }
  getElementById(id: string) {
    return this.all().find((element) => element.id === id) ?? null
  }
  getElementsByName(name: string) {
    return this.elementsByName.get(name) ?? []
  }
  querySelectorAll(selector: string) {
    if (selector === "div.collapsible-block") {
      return this.all().filter((element) => element.matches("div.collapsible-block"))
    }
    if (selector === ".yui-navset") {
      return this.all().filter((element) => element.matches(".yui-navset"))
    }
    if (selector === "ul.modal-wrapper > li") {
      return this.all().filter(
        (element) =>
          element.matches("li") && element.parentElement?.matches("ul.modal-wrapper")
      )
    }
    return this.all().filter((element) => element.matches(selector))
  }
  all() {
    return [
      this.documentElement,
      ...this.documentElement.children.flatMap((child) => [
        child,
        ...child.querySelectorAll("*")
      ])
    ]
  }
}

function makeElement(tagName: string, className = "", parent?: FakeElement) {
  const element = new FakeElement(tagName, className)
  parent?.appendChild(element)
  return element
}

function harness(
  href: string,
  options: { readyState?: string; frameCount?: number } = {}
) {
  const url = new URL(href)
  const document = new FakeDocument()
  document.readyState = options.readyState ?? "complete"
  const posted: AnyRecord[] = []
  const scrollCalls: AnyRecord[] = []
  const peerMessages: AnyRecord[] = []
  const windowListeners = new Map<string, Listener[]>()
  const rafQueue: (() => void)[] = []
  let now = 1000
  const parent: AnyRecord = {
    frames: [] as AnyRecord[],
    postMessage(message: AnyRecord, targetOrigin: string) {
      assert.equal(targetOrigin, "*")
      posted.push({ ...message })
    }
  }
  const window: AnyRecord = {
    parent,
    location: {
      href: url.href,
      pathname: url.pathname,
      search: url.search,
      hash: url.hash,
      hostname: url.hostname
    },
    innerHeight: 800,
    scrollY: 400,
    addEventListener(type: string, listener: Listener) {
      const list = windowListeners.get(type) ?? []
      list.push(listener)
      windowListeners.set(type, list)
    },
    requestAnimationFrame(callback: () => void) {
      rafQueue.push(callback)
      return rafQueue.length
    },
    scrollTo(input: AnyRecord) {
      scrollCalls.push({ ...input })
      window.scrollY = Number(input.top)
    }
  }
  window.window = window
  const frames: AnyRecord[] = Array.from({ length: options.frameCount ?? 2 }, () => ({}))
  parent.frames = frames
  frames[0] = window
  const peer = frames.length === 2 ? frames[1] : null
  if (peer) peer.postMessage = (message: AnyRecord) => peerMessages.push({ ...message })
  const context = vm.createContext({
    window,
    document,
    URL,
    URLSearchParams,
    Number,
    Math,
    String,
    Boolean,
    RegExp,
    performance: { now: () => now }
  })
  vm.runInContext(_BRIDGE_SOURCE, context, { filename: "compare-pane-bridge.js" })
  return {
    window,
    document,
    parent,
    peer,
    posted,
    peerMessages,
    scrollCalls,
    flushRaf() {
      while (rafQueue.length) rafQueue.shift()?.()
    },
    setNow(value: number) {
      now = value
    },
    emitWindow(type: string, event: AnyRecord) {
      for (const listener of windowListeners.get(type) ?? []) listener(event)
    },
    emitDocument(type: string, event: AnyRecord) {
      document.emit(type, event)
    },
    load() {
      for (const listener of windowListeners.get("load") ?? []) listener({})
    }
  }
}

function clickEvent(target: FakeElement, extra: AnyRecord = {}) {
  let prevented = false
  return {
    event: {
      target,
      defaultPrevented: false,
      button: 0,
      metaKey: false,
      ctrlKey: false,
      shiftKey: false,
      altKey: false,
      preventDefault() {
        prevented = true
      },
      ...extra
    },
    prevented: () => prevented
  }
}

test("GET returns the bridge source with cacheable JavaScript headers", async () => {
  const response = await GET({} as never)
  assert.equal(response.status, 200)
  assert.equal(
    response.headers.get("content-type"),
    "application/javascript; charset=utf-8"
  )
  assert.equal(response.headers.get("cache-control"), "public, max-age=3600")
  assert.equal(await response.text(), _BRIDGE_SOURCE)
})

test("bridge applies initial display and ready metrics, including delayed load", () => {
  const ready = harness(
    "https://scp-wiki.wikijump.localhost/scp-173?_wj_compare_focus=1&_wj_compare_zoom=85"
  )
  assert.equal(
    ready.document.documentElement.classList.contains("wj-compare-focus"),
    true
  )
  assert.equal(ready.document.documentElement.style.zoom, "0.85")
  assert.equal(ready.posted[0].type, "wj-compare-ready")

  const delayed = harness(
    "https://scp-wiki.wikijump.localhost/scp-173?_wj_compare_zoom=999",
    { readyState: "loading" }
  )
  assert.equal(delayed.posted.length, 0)
  delayed.load()
  assert.equal(delayed.posted[0].type, "wj-compare-ready")
})

test("bridge synchronizes scrolling, display, fragments, navigation, and hash changes", () => {
  const h = harness(
    "https://scp-wiki.wikijump.localhost/scp-173/offset/1?_wj_compare_pane=1&_wj_compare_sync_controls=1#old"
  )
  h.posted.length = 0
  h.emitWindow("scroll", {})
  h.emitWindow("scroll", {})
  h.flushRaf()
  assert.equal(h.posted[0].type, "wj-compare-scroll")
  assert.equal(h.posted[0].ratio, 400 / 1200)

  h.emitWindow("message", {
    source: h.parent,
    origin: "https://evil.example",
    data: { type: "wj-compare-query-metrics" }
  })
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-query-metrics" }
  })
  assert.equal(h.posted.at(-1)?.type, "wj-compare-ready")
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-scroll-to", ratio: 2 }
  })
  assert.deepEqual(h.scrollCalls.at(-1), { top: 1200, behavior: "auto" })
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-scroll-to", ratio: -1 }
  })
  assert.deepEqual(h.scrollCalls.at(-1), { top: 0, behavior: "auto" })
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-display", focus: true, zoom: 50, syncControls: false }
  })
  assert.equal(h.document.documentElement.classList.contains("wj-compare-focus"), true)
  assert.equal(h.document.documentElement.style.zoom, "0.5")
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-display", focus: false, zoom: 151 }
  })
  assert.equal(h.document.documentElement.classList.contains("wj-compare-focus"), false)
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-fragment", fragment: "missing" }
  })

  const target = makeElement("h2", "")
  target.id = "section 2"
  h.document.body.appendChild(target)
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-fragment", fragment: "section%202" }
  })
  assert.equal(target.scrollIntoViewCalls.length, 1)
  assert.equal(target.scrollIntoViewCalls[0].block, "start")
  assert.equal(target.scrollIntoViewCalls[0].behavior, "auto")
  const named = makeElement("a")
  h.document.elementsByName.set("named", [named])
  h.emitWindow("message", {
    source: h.parent,
    origin: "https://localhost",
    data: { type: "wj-compare-fragment", fragment: "named" }
  })
  assert.equal(named.scrollIntoViewCalls.length, 1)

  const anchor = makeElement("a")
  anchor.setAttribute("href", "/scp-173/offset/2#new")
  const navigation = clickEvent(anchor)
  h.emitDocument("click", navigation.event)
  assert.equal(navigation.prevented(), true)
  assert.deepEqual(h.posted.at(-1), {
    type: "wj-compare-navigate",
    offset: 2,
    fragment: "new"
  })
  h.emitWindow("hashchange", {})
  assert.deepEqual(h.posted.at(-1), {
    type: "wj-compare-navigate",
    offset: 1,
    fragment: "old"
  })
  for (const flags of ["metaKey", "ctrlKey", "shiftKey", "altKey"] as const) {
    const skipped = clickEvent(anchor, { [flags]: true })
    h.emitDocument("click", skipped.event)
    assert.equal(skipped.prevented(), false)
  }
  h.emitDocument("click", clickEvent(anchor, { button: 1 }).event)
  h.emitDocument("click", clickEvent(makeElement("span")).event)
})

test("bridge mirrors controls, warning dismissal, and peer message validation", () => {
  const h = harness(
    "https://left.wikijump.localhost/article?_wj_compare_pane=1&_wj_compare_sync_controls=1"
  )
  const blocks = [0, 1].map(() =>
    makeElement("div", "collapsible-block", h.document.body)
  )
  const folded = makeElement("div", "collapsible-block-folded", blocks[0])
  const show = makeElement("a", "collapsible-block-link", folded)
  show.setAttribute("href", "#show")
  const unfolded = makeElement("div", "collapsible-block-unfolded", blocks[0])
  unfolded.style.display = "none"
  const hideWrap = makeElement("div", "collapsible-block-unfolded-link", unfolded)
  const hide = makeElement("a", "collapsible-block-link", hideWrap)
  show.onClick = () => {
    unfolded.style.display = "block"
  }
  hide.onClick = () => {
    unfolded.style.display = "none"
  }
  const view = makeElement("div", "yui-navset", h.document.body)
  const nav = makeElement("ul", "yui-nav", view)
  const selected = makeElement("li", "selected", nav)
  const first = makeElement("a", "", selected)
  const secondItem = makeElement("li", "", nav)
  const second = makeElement("a", "", secondItem)
  first.setAttribute("href", "#first")
  second.setAttribute("href", "#second")
  h.emitDocument("click", clickEvent(show).event)
  assert.equal(h.peer?.posted, undefined)
  assert.equal(h.posted.length > 0, true)
  h.emitWindow("message", {
    source: h.peer,
    origin: "https://left.localhost",
    data: { type: "wj-compare-tab", index: 0, tabIndex: 1 }
  })
  assert.equal(second.clickCalls, 1)
  h.emitWindow("message", {
    source: h.peer,
    origin: "https://left.localhost",
    data: { type: "wj-compare-collapsible", index: 0, open: true }
  })
  assert.equal(show.clickCalls, 1)
  h.emitWindow("message", {
    source: h.peer,
    origin: "https://left.localhost",
    data: { type: "wj-compare-collapsible", index: 0, open: false }
  })
  assert.equal(hide.clickCalls, 1)
  for (const data of [
    { type: "wj-compare-tab", index: -1, tabIndex: 0 },
    { type: "wj-compare-tab", index: 0, tabIndex: -1 },
    { type: "wj-compare-tab", index: 0, tabIndex: 4 },
    { type: "wj-compare-collapsible", index: 8, open: true },
    { type: "unknown", index: 0 }
  ]) {
    h.emitWindow("message", { source: h.peer, origin: "https://left.localhost", data })
  }
  const warningList = makeElement("ul", "modal-wrapper", h.document.body)
  const warningItem = makeElement("li", "unfolded", warningList)
  const warning = makeElement("div", "foldable-list-container", warningItem)
  const warningEvent = clickEvent(warning, { isTrusted: true })
  h.emitDocument("click", warningEvent.event)
  warningItem.classList.replace("unfolded", "folded")
  h.flushRaf()
  assert.equal(
    h.posted.some((message) => message.type === "wj-compare-dismiss"),
    true
  )
  h.emitDocument("click", clickEvent(warning, { isTrusted: false }).event)
  h.emitWindow("message", {
    source: {},
    origin: "https://left.localhost",
    data: { type: "wj-compare-tab", index: 0, tabIndex: 1 }
  })
})

test("bridge accepts only valid loopback navigation and ignores unsafe controls", () => {
  const h = harness("https://scp-wiki.wikidot.com/scp-173")
  const cases = [
    "https://evil.example/scp-173",
    "https://scp-wiki.wikidot.com/other",
    "https://scp-wiki.wikidot.com/scp-173/edit",
    "https://scp-wiki.wikidot.com/scp-173/offset/100",
    ["java", "script:alert(1)"].join(""),
    "mailto:test@example.com"
  ]
  for (const href of cases) {
    const anchor = makeElement("a")
    anchor.setAttribute("href", href)
    const event = clickEvent(anchor)
    h.emitDocument("click", event.event)
    assert.equal(event.prevented(), false)
  }
  const download = makeElement("a")
  download.setAttribute("href", "/scp-173/offset/1")
  download.setAttribute("download", "file")
  const target = clickEvent(download)
  h.emitDocument("click", target.event)
  assert.equal(target.prevented(), false)
  const external = makeElement("a")
  external.setAttribute("href", "/scp-173/offset/1")
  external.setAttribute("target", "_blank")
  const externalEvent = clickEvent(external)
  h.emitDocument("click", externalEvent.event)
  assert.equal(externalEvent.prevented(), false)
})
