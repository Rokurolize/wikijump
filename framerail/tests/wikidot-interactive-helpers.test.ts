import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, before, test } from "node:test"

const preloadCalls = () => {
  const calls = (globalThis as { __preloadCalls?: string[] }).__preloadCalls
  return calls ?? []
}

const moduleHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$app/navigation") {
      return {
        url: "data:text/javascript,export const preloadData=async href=>globalThis.__preloadCalls.push(href)",
        shortCircuit: true
      }
    }
    if (specifier === "$lib/article-preload") {
      return {
        url: new URL("../src/lib/article-preload.ts", import.meta.url).href,
        shortCircuit: true
      }
    }
    if (specifier === "jquery") {
      return {
        url: "data:text/javascript,export default (...args)=>globalThis.__testJquery(...args)",
        shortCircuit: true
      }
    }
    if (specifier.startsWith("jquery-ui/")) {
      return { url: "data:text/javascript,export default {}", shortCircuit: true }
    }
    if (specifier.endsWith(".css") || specifier.includes(".css?")) {
      return {
        url: `data:text/javascript,export default ${JSON.stringify("")}`,
        shortCircuit: true
      }
    }
    return nextResolve(specifier, context)
  }
})

let editMeta: typeof import("../src/lib/wikidot/wikidot-edit-meta.ts")
let flagUser: typeof import("../src/lib/wikidot/wikidot-flag-user.ts")
let banSearch: typeof import("../src/lib/wikidot/wikidot-ban-search.ts")
let datePicker: typeof import("../src/lib/wikidot/wikidot-date-picker.ts")
let readonlyDialog: typeof import("../src/lib/wikidot/wikidot-readonly-dialog.ts")
let articlePreload: typeof import("../src/lib/wikidot/wikidot-article-preload.ts")

before(async () => {
  ;[editMeta, flagUser, banSearch, datePicker, readonlyDialog, articlePreload] =
    await Promise.all([
      import("../src/lib/wikidot/wikidot-edit-meta.ts"),
      import("../src/lib/wikidot/wikidot-flag-user.ts"),
      import("../src/lib/wikidot/wikidot-ban-search.ts"),
      import("../src/lib/wikidot/wikidot-date-picker.ts"),
      import("../src/lib/wikidot/wikidot-readonly-dialog.ts"),
      import("../src/lib/wikidot/wikidot-article-preload.ts")
    ])
})

after(() => moduleHooks.deregister())

type Listener = (event: Event) => void

class FakeClassList {
  private readonly values = new Set<string>()

  constructor(value = "") {
    this.set(value)
  }

  set(value: string) {
    this.values.clear()
    for (const item of value.split(/\s+/u).filter(Boolean)) this.values.add(item)
  }

  add(...items: string[]) {
    items.forEach((item) => this.values.add(item))
  }

  contains(item: string) {
    return this.values.has(item)
  }

  toString() {
    return [...this.values].join(" ")
  }
}

class FakeElement {
  readonly style: Record<string, string> = {}
  readonly attributes = new Map<string, string>()
  readonly listeners = new Map<string, Set<Listener>>()
  readonly children: FakeElement[] = []
  parentElement: FakeElement | null = null
  id = ""
  hidden = false
  disabled = false
  value = ""
  classList = new FakeClassList()
  textContent = ""
  innerHTML = ""
  isConnected = true
  offsetWidth = 100
  offsetHeight = 40
  rect = { x: 10, y: 20 }
  tagName: string

  constructor(tagName = "div", className = "") {
    this.tagName = tagName.toUpperCase()
    this.classList.set(className)
  }

  get className() {
    return this.classList.toString()
  }

  set className(value: string) {
    this.classList.set(value)
  }

  append(...nodes: FakeElement[]) {
    for (const node of nodes) {
      node.parentElement?.removeChild(node)
      node.parentElement = this
      node.isConnected = true
      this.children.push(node)
    }
  }

  appendChild(node: FakeElement) {
    this.append(node)
    return node
  }

  removeChild(node: FakeElement) {
    const index = this.children.indexOf(node)
    if (index >= 0) this.children.splice(index, 1)
    node.parentElement = null
    node.isConnected = false
    return node
  }

  remove() {
    this.parentElement?.removeChild(this)
  }

  replaceChildren(...nodes: FakeElement[]) {
    for (const child of this.children) {
      child.parentElement = null
      child.isConnected = false
    }
    this.children.length = 0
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

  addEventListener(type: string, listener: Listener) {
    const listeners = this.listeners.get(type) ?? new Set<Listener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener)
  }

  dispatch(type: string, event: Event & { target?: unknown }) {
    if (!event.target) {
      Object.defineProperty(event, "target", { configurable: true, value: this })
    }
    for (const listener of this.listeners.get(type) ?? []) listener(event)
    this.parentElement?.dispatch(type, event)
  }

  contains(node: unknown): boolean {
    if (node === this) return true
    return this.children.some((child) => child.contains(node))
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    for (let current = this.parentElement; current; current = current.parentElement) {
      if (current.matches(selector)) return current
    }
    return null
  }

  matches(selector: string) {
    if (selector === "a[href]") return this.tagName === "A" && this.hasAttribute("href")
    if (selector === "button[type=submit]") {
      return this.tagName === "BUTTON" && this.getAttribute("type") === "submit"
    }
    if (selector === 'input[name="user"]') {
      return this.tagName === "INPUT" && this.getAttribute("name") === "user"
    }
    if (selector === '[data-sveltekit-reload]:not([data-sveltekit-reload="off"])') {
      return (
        this.hasAttribute("data-sveltekit-reload") &&
        this.getAttribute("data-sveltekit-reload") !== "off"
      )
    }
    if (selector === '[class="title"]') return this.className === "title"
    if (selector === ".button-bar a") {
      return this.tagName === "A" && this.parentElement?.classList.contains("button-bar")
    }
    if (selector.includes("a.flag-user-abusive")) {
      return (
        this.tagName === "A" &&
        (this.classList.contains("flag-user-abusive") ||
          this.classList.contains("unflag-user-ok"))
      )
    }
    if (selector.startsWith("#")) return this.id === selector.slice(1)
    if (selector.startsWith(".")) return this.classList.contains(selector.slice(1))
    return this.tagName === selector.toUpperCase()
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    for (const child of this.children) {
      if (child.matches(selector)) return child as T
      const found = child.querySelector<T>(selector)
      if (found) return found
    }
    return null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    return this.children.flatMap((child) => {
      const matches = child.matches(selector) ? [child as T] : []
      return [...matches, ...child.querySelectorAll<T>(selector)]
    })
  }

  getBoundingClientRect() {
    return { ...this.rect, width: this.offsetWidth, height: this.offsetHeight }
  }

  focus() {
    ;(this as FakeElement & { focused?: boolean }).focused = true
  }
}

class FakeAnchor extends FakeElement {
  href = ""
  target = ""

  constructor(href: string, className = "") {
    super("a", className)
    this.href = href
    this.setAttribute("href", href)
  }
}

class FakeForm extends FakeElement {
  constructor(className = "") {
    super("form", className)
  }
}

class FakeDocument {
  readonly body = new FakeElement("body")
  readonly documentElement = new FakeElement("html")
  readonly elements: FakeElement[] = []
  defaultView: FakeWindow | null
  cookie = ""

  constructor(defaultView: FakeWindow | null = null) {
    this.defaultView = defaultView
    this.documentElement.append(this.body)
  }

  createElement(tagName: string) {
    const element = new FakeElement(tagName)
    if (tagName === "template") {
      const content = new FakeElement("fragment")
      Object.defineProperty(element, "content", { value: content })
      Object.defineProperty(element, "innerHTML", {
        set(value: string) {
          const title = new FakeElement("div", "title")
          const bar = new FakeElement("div", "button-bar")
          const close = new FakeAnchor("#close")
          bar.append(close)
          if (value.includes("title")) {
            if (value.includes("flag-user-abusive")) {
              bar.append(
                new FakeAnchor("#flag", "flag-user-abusive"),
                new FakeAnchor("#unflag", "unflag-user-ok")
              )
            }
            content.append(title, bar)
          }
        },
        get() {
          return ""
        }
      })
    }
    return element
  }

  getElementById(id: string) {
    return this.documentElement.querySelector(`#${id}`)
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string) {
    return this.documentElement.querySelector<T>(selector)
  }
}

class FakeWindow {
  readonly listeners = new Map<string, Set<Listener>>()
  scrollX = 0
  scrollY = 25
  setTimeout = (callback: () => void) => {
    callback()
    return 1
  }
  clearTimeout = () => {}
  setInterval = (callback: () => void) => {
    callback()
    return 2
  }
  clearInterval = () => {}
  location = { pathname: "/current", origin: "https://site.example" }

  addEventListener(type: string, listener: Listener) {
    const listeners = this.listeners.get(type) ?? new Set<Listener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener)
  }

  getComputedStyle(element: FakeElement) {
    return {
      position: element.style.position ?? "relative",
      left: element.style.left ?? "0",
      top: element.style.top ?? "0"
    }
  }
}

const installDomGlobals = (document: FakeDocument) => {
  const globals = globalThis as Record<string, unknown>
  const keys = [
    "document",
    "window",
    "Element",
    "Node",
    "HTMLAnchorElement",
    "HTMLFormElement"
  ]
  const previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
  Object.assign(globals, {
    document,
    window: document.defaultView,
    Element: FakeElement,
    Node: FakeElement,
    HTMLAnchorElement: FakeAnchor,
    HTMLFormElement: FakeForm
  })
  return () => Object.assign(globals, previous)
}

const response = (body: unknown) => ({ json: async () => body }) as Response

test("Edit Meta parses rows and sends exact connector fields for load, save, and delete", async () => {
  class Parser {
    parseFromString(value: string) {
      const meta = /<meta\s+name="([^"]+)"\s+content="([^"]+)"/u.exec(value)
      const row = {
        textContent: value,
        querySelector: (selector: string) =>
          selector === "meta[name][content]" && meta
            ? { getAttribute: (name: string) => (name === "name" ? meta[1] : meta[2]) }
            : null
      }
      return {
        querySelectorAll: (selector: string) =>
          selector === 'div[style="padding-left:3em;"] > div'
            ? [
                {
                  textContent:
                    /<div[^>]*style="padding-left:3em;"[^>]*><div>([\s\S]*?)<\/div>/u.exec(
                      value
                    )?.[1] ?? ""
                }
              ]
            : [],
        querySelector: () => row.querySelector("meta[name][content]")
      }
    }
  }

  assert.deepEqual(
    editMeta.parseWikidotEditMetaRows(
      '<div style="padding-left:3em;"><div>remove <meta name="description" content="A page"> (all pages)</div></div>',
      Parser as never
    ),
    [{ name: "description", content: "A page", all_pages: true }]
  )
  assert.throws(
    () =>
      editMeta.parseWikidotEditMetaRows(
        "ignored",
        class {
          parseFromString() {
            return {
              querySelectorAll: () => [{ textContent: "bad" }],
              querySelector: () => null
            }
          }
        } as never
      ),
    /malformed/u
  )

  const requests: RequestInit[] = []
  const globals = globalThis as Record<string, unknown>
  const previousParser = globals.DOMParser
  globals.DOMParser = Parser
  const fetchImplementation = (async (_url: string, init?: RequestInit) => {
    requests.push(init ?? {})
    return response({
      status: "ok",
      body: '<div style="padding-left:3em;"><div><meta name="robots" content="noindex"></div></div>'
    })
  }) as typeof fetch
  try {
    assert.deepEqual(await editMeta.loadWikidotEditMetaRows(fetchImplementation, 17), [
      { name: "robots", content: "noindex", all_pages: false }
    ])
    await editMeta.saveWikidotMetaTag(fetchImplementation, {
      pageId: 17,
      name: "description",
      content: "A & B",
      allPages: true
    })
    await editMeta.deleteWikidotMetaTag(fetchImplementation, {
      pageId: 17,
      name: "description",
      allPages: false
    })
    assert.deepEqual(
      requests.map((request) => request.body?.toString()),
      [
        "moduleName=edit%2FEditMetaModule&pageId=17",
        "action=WikiPageAction&event=saveMetaTag&pageId=17&metaName=description&metaContent=A+%26+B&allPages=true&moduleName=edit%2FEditMetaModule",
        "action=WikiPageAction&event=deleteMetaTag&pageId=17&metaName=description&moduleName=edit%2FEditMetaModule"
      ]
    )
    await assert.rejects(
      editMeta.loadWikidotEditMetaRows(
        (async () => response({ status: "error" })) as typeof fetch,
        17
      ),
      /Edit Meta request failed/u
    )
    await assert.rejects(
      editMeta.loadWikidotEditMetaRows(
        (async () => response({ status: "ok", body: 4 })) as typeof fetch,
        17
      ),
      /body is malformed/u
    )
  } finally {
    globals.DOMParser = previousParser
  }
})

test("Ban Search validates, maps outcomes, appends public reasons, and cleans up", async () => {
  const form = new FakeForm("ban-search-form")
  const input = new FakeElement("input")
  input.setAttribute("name", "user")
  const result = new FakeElement("div", "ban-search-result")
  const submit = new FakeElement("button")
  submit.setAttribute("type", "submit")
  form.append(input, result, submit)
  const root = new FakeElement("section")
  root.append(form)
  const restoreDom = installDomGlobals(new FakeDocument(null))
  const originalFetch = globalThis.fetch
  const requests: RequestInit[] = []
  globalThis.fetch = (async (_url: string, init?: RequestInit) => {
    requests.push(init ?? {})
    return response({ outcome: "banned", public_reason: "Public reason" })
  }) as typeof fetch
  const cleanup = banSearch.listenForBanSearch(root as never, {
    "wiki-page-module-ban-search-invalid": "Invalid user"
  })
  const submitEvent = (target: FakeElement) =>
    ({
      target,
      preventDefault() {}
    }) as unknown as SubmitEvent
  input.value = "   "
  form.dispatch("submit", submitEvent(form))
  assert.equal(result.textContent, "Invalid user")
  input.value = " target-user "
  form.dispatch("submit", submitEvent(form))
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(result.textContent, "This user is banned from the site. Public reason")
  assert.equal(submit.disabled, false)
  assert.equal(new URLSearchParams(requests[0].body as string).get("user"), "target-user")

  const outcomes = [
    "member",
    "guest",
    "unavailable",
    "rate_limited",
    "sign_in",
    "unknown"
  ]
  for (const outcome of outcomes) {
    globalThis.fetch = async () => response({ outcome, public_reason: null })
    form.dispatch("submit", submitEvent(form))
    await new Promise((resolve) => setImmediate(resolve))
    assert.equal(result.hidden, false)
  }
  globalThis.fetch = async () => {
    throw new Error("network")
  }
  form.dispatch("submit", submitEvent(form))
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(result.textContent, "Invalid user")
  cleanup()
  globalThis.fetch = originalFetch
  restoreDom()
  const before = result.textContent
  form.dispatch("submit", submitEvent(form))
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(result.textContent, before)
})

test("Readonly dialog replaces, drags, focuses errors, and closes through its button", () => {
  const view = new FakeWindow()
  const document = new FakeDocument(view)
  const restore = installDomGlobals(document)
  try {
    readonlyDialog.showWikidotReadonlyDialog(
      document as never,
      "<div class='title'>Title</div>"
    )
    const container = document.getElementById("odialog-container")!
    assert.equal(container.style.display, "block")
    const firstWindow = container.children[0]
    assert.equal(firstWindow.id, "owindow-1")
    readonlyDialog.showWikidotReadonlyDialog(
      document as never,
      "<div class='title'>Replacement</div>",
      true
    )
    assert.equal(container.children.length, 1)
    const errorWindow = container.children[0]
    assert.equal(errorWindow.className, "owindow error")
    const title = errorWindow.querySelector('[class="title"]')!
    title.dispatch("mousedown", {
      button: 0,
      pageX: 1,
      pageY: 2,
      preventDefault() {}
    } as never)
    view.listeners
      .get("mousemove")
      ?.forEach((listener) => listener({ pageX: 5, pageY: 6 } as never))
    view.listeners.get("mouseup")?.forEach((listener) => listener({} as never))
    const link = errorWindow.querySelector(".button-bar a")!
    assert.equal((link as FakeElement & { focused?: boolean }).focused, true)
    link.dispatch("click", {
      preventDefault() {},
      stopImmediatePropagation() {}
    } as never)
    assert.equal(container.style.display, "none")
  } finally {
    restore()
  }
})

test("Flag User installs listeners, carries token/path, guards sign-in, and toggles controls", async () => {
  const view = new FakeWindow()
  const document = new FakeDocument(view)
  const flag = new FakeElement("a", "flag-user-options-flag")
  const unflag = new FakeElement("a", "flag-user-options-unflag")
  flag.id = "flag-user-options-flag"
  unflag.id = "flag-user-options-unflag"
  document.body.append(flag, unflag)
  document.cookie = "wikidot_token7=token-value; other=x"
  const restore = installDomGlobals(document)
  const globals = globalThis as { WIKIDOT?: unknown }
  const previousWikidot = globals.WIKIDOT
  const requests: RequestInit[] = []
  let responseBody: unknown = {
    status: "no_permission",
    message: "Please create a Wikidot account and/or sign in first"
  }
  let guarded = 0
  try {
    const runtime = flagUser.installWikidotFlagUserRuntime({
      document: document as never,
      fetchImplementation: async (_url, init) => {
        requests.push(init ?? {})
        return response(responseBody)
      },
      showAuthenticationGuard: () => {
        guarded += 1
      }
    })
    assert.equal(
      (
        globalThis as {
          WIKIDOT?: {
            modules?: {
              UserInfoModule?: {
                listeners?: { flagUser?: (event: Event, id: number) => boolean }
              }
            }
          }
        }
      ).WIKIDOT?.modules?.UserInfoModule?.listeners?.flagUser?.(new Event("click"), 5),
      false
    )
    await new Promise((resolve) => setImmediate(resolve))
    assert.equal(guarded, 1)
    assert.equal(runtime.setFlag(new Event("click"), 0, true), false)
    assert.equal(flag.style.display, undefined)
    assert.equal(runtime.setFlag(new Event("click"), 5, true), false)
    assert.equal(flag.style.display, "none")
    assert.equal(unflag.style.display, "block")
    assert.equal(
      new URLSearchParams(requests.at(-1)!.body as string).get("wikidot_token7"),
      "token-value"
    )
    responseBody = {
      status: "ok",
      body: '<div class="title">Flag user</div><div class="button-bar"><a class="flag-user-abusive" href="#">Flag</a><a class="unflag-user-ok" href="#">Unflag</a></div>'
    }
    await runtime.flagUser(5)
    const dialog = document.getElementById("owindow-1")!
    const control = dialog.querySelector("a.flag-user-abusive")!
    control.dispatch("click", {
      preventDefault() {},
      stopPropagation() {},
      stopImmediatePropagation() {}
    } as never)
    await new Promise((resolve) => setImmediate(resolve))
    assert.equal(flag.style.display, "none")
  } finally {
    globals.WIKIDOT = previousWikidot
    restore()
  }
})

test("Date Picker mounts asynchronously, initializes timestamps, emits selections, and destroys", async () => {
  const input = new FakeElement("input") as FakeElement & { value: string }
  input.value = "1700000000"
  const calls: { method: string; value?: unknown }[] = []
  const date = new Date(1700000000 * 1000)
  const globals = globalThis as Record<string, unknown>
  const previousJquery = globals.jQuery
  const previousTestJquery = globals.__testJquery
  const jquery = () => ({
    datepicker(methodOrOptions: unknown, value?: unknown) {
      if (typeof methodOrOptions === "string") {
        calls.push({ method: methodOrOptions, value })
        if (methodOrOptions === "getDate") return date
        return undefined
      }
      calls.push({ method: "mount", value: methodOrOptions })
      return undefined
    }
  })
  globals.jQuery = jquery
  globals.__testJquery = jquery
  const selected: { display: string; timestamp: string }[] = []
  const initial: string[] = []
  try {
    const destroy = datePicker.mountWikidotDatePicker(
      input as never,
      { minDate: 0 },
      (value) => selected.push(value),
      (value) => initial.push(value)
    )
    await new Promise((resolve) => setImmediate(resolve))
    assert.equal(calls[0].method, "mount")
    assert.equal(
      calls.some((call) => call.method === "setDate"),
      true
    )
    assert.deepEqual(initial, ["1700000000"])
    const options = calls[0].value as {
      onSelect: (display: string, instance: { input: FakeElement[] }) => void
    }
    options.onSelect("Nov 14", { input: [input] })
    assert.deepEqual(selected, [{ display: "Nov 14", timestamp: "1700000000" }])
    destroy()
    assert.equal(calls.at(-1)?.method, "destroy")
  } finally {
    globals.jQuery = previousJquery
    globals.__testJquery = previousTestJquery
  }
})

test("Article preload schedules only eligible mouse hover anchors and cleans up", async () => {
  const view = new FakeWindow()
  const document = new FakeDocument(view)
  const restore = installDomGlobals(document)
  const globals = globalThis as Record<string, unknown>
  const previousSetTimeout = globals.setTimeout
  const previousClearTimeout = globals.clearTimeout
  const timers = new Map<number, () => void>()
  let nextTimer = 1
  globals.setTimeout = (callback: () => void) => {
    const id = nextTimer++
    timers.set(id, callback)
    return id
  }
  globals.clearTimeout = (id: number) => {
    timers.delete(id)
  }
  globals.__preloadCalls = []
  const root = new FakeElement("main")
  const valid = new FakeAnchor("https://site.example/article")
  const external = new FakeAnchor("https://other.example/article")
  const reload = new FakeAnchor("https://site.example/reload")
  reload.setAttribute("data-sveltekit-reload", "true")
  root.append(valid, external, reload)
  try {
    const cleanup = articlePreload.installArticleDataPreload(root as never)
    const pointer = (
      target: FakeElement,
      pointerType = "mouse",
      relatedTarget: unknown = null
    ) => ({ target, pointerType, relatedTarget }) as never
    root.dispatch("pointerover", pointer(valid))
    assert.equal(timers.size, 1)
    root.dispatch("pointerout", pointer(valid, "mouse", valid))
    assert.equal(timers.size, 1)
    const timer = timers.keys().next().value!
    const callback = timers.get(timer)!
    timers.delete(timer)
    callback()
    await new Promise((resolve) => setImmediate(resolve))
    assert.deepEqual(preloadCalls(), ["https://site.example/article"])
    root.dispatch("pointerover", pointer(valid))
    assert.equal(timers.size, 0)
    root.dispatch("pointerover", pointer(external))
    assert.equal(timers.size, 0)
    root.dispatch("pointerover", pointer(reload))
    assert.equal(timers.size, 0)
    root.dispatch("pointerover", pointer(valid, "touch"))
    root.dispatch("pointerdown", pointer(valid, "touch"))
    valid.isConnected = false
    cleanup()
    assert.equal(root.listeners.get("pointerover")?.size ?? 0, 0)
  } finally {
    globals.setTimeout = previousSetTimeout
    globals.clearTimeout = previousClearTimeout
    delete globals.__preloadCalls
    restore()
  }
})
