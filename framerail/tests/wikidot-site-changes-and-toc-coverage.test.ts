import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, test } from "node:test"

import { wikidotSiteChanges } from "../src/lib/wikidot/wikidot-site-changes.ts"
import { wikidotToc } from "../src/lib/wikidot/wikidot-toc.ts"

type Listener = (event: Event) => void

type AttributeCheck = {
  name: string
  operator?: string
  value?: string
}

type CompoundSelector = {
  tagName?: string
  id?: string
  classes: string[]
  attributes: AttributeCheck[]
}

const splitSelectorList = (selector: string): string[] => {
  const parts: string[] = []
  let start = 0
  let bracketDepth = 0
  let quote: string | null = null
  for (let index = 0; index < selector.length; index++) {
    const character = selector[index]
    if (quote) {
      if (character === quote) quote = null
      continue
    }
    if (character === '"' || character === "'") {
      quote = character
    } else if (character === "[") {
      bracketDepth++
    } else if (character === "]") {
      bracketDepth--
    } else if (character === "," && bracketDepth === 0) {
      parts.push(selector.slice(start, index).trim())
      start = index + 1
    }
  }
  parts.push(selector.slice(start).trim())
  return parts.filter(Boolean)
}

const splitDescendantParts = (selector: string): string[] => {
  const parts: string[] = []
  let start = 0
  let bracketDepth = 0
  let quote: string | null = null
  for (let index = 0; index < selector.length; index++) {
    const character = selector[index]
    if (quote) {
      if (character === quote) quote = null
      continue
    }
    if (character === '"' || character === "'") {
      quote = character
    } else if (character === "[") {
      bracketDepth++
    } else if (character === "]") {
      bracketDepth--
    } else if (/\s/u.test(character) && bracketDepth === 0) {
      const part = selector.slice(start, index).trim()
      if (part) parts.push(part)
      start = index + 1
    }
  }
  const last = selector.slice(start).trim()
  if (last) parts.push(last)
  return parts
}

const parseCompoundSelector = (text: string): CompoundSelector => {
  let index = 0
  let tagName: string | undefined
  const classes: string[] = []
  const attributes: AttributeCheck[] = []
  let id: string | undefined

  if (text[index] === "*") {
    index++
  } else if (/[A-Za-z]/u.test(text[index] ?? "")) {
    const tagStart = index
    while (/[\w-]/u.test(text[index] ?? "")) index++
    tagName = text.slice(tagStart, index).toLowerCase()
  }

  while (index < text.length) {
    const character = text[index]
    if (character === "#" || character === ".") {
      index++
      const nameStart = index
      while (/[\w-]/u.test(text[index] ?? "")) index++
      const name = text.slice(nameStart, index)
      if (character === "#") id = name
      else classes.push(name)
    } else if (character === "[") {
      index++
      const contentStart = index
      let quote: string | null = null
      while (index < text.length) {
        const current = text[index]
        if (quote) {
          if (current === quote) quote = null
        } else if (current === '"' || current === "'") {
          quote = current
        } else if (current === "]") {
          break
        }
        index++
      }
      const content = text.slice(contentStart, index)
      index++
      const match = /^([\w-]+)(?:([*^$|~]?=)(?:"([^"]*)"|'([^']*)'|([^"']*)))?$/u.exec(
        content
      )
      if (match) {
        attributes.push({
          name: match[1],
          operator: match[2],
          value: match[3] ?? match[4] ?? match[5] ?? ""
        })
      }
    } else {
      index++
    }
  }

  return { tagName, id, classes, attributes }
}

const matchesCompound = (element: FakeElement, selector: CompoundSelector): boolean => {
  if (selector.tagName && element.tagName.toLowerCase() !== selector.tagName) {
    return false
  }
  if (selector.id && element.id !== selector.id) return false
  for (const className of selector.classes) {
    if (!element.classes.has(className)) return false
  }
  for (const attribute of selector.attributes) {
    const actual = element.getAttribute(attribute.name)
    if (actual === null) return false
    if (attribute.operator === "=" && actual !== attribute.value) return false
    if (attribute.operator === "*=" && !actual.includes(attribute.value ?? "")) {
      return false
    }
  }
  return true
}

class FakeText {
  readonly nodeType = 3
  readonly data: string

  constructor(data: string) {
    this.data = data
  }
}

type FakeClickEvent = {
  target: unknown
  defaultPrevented: boolean
  propagationStopped: boolean
  immediatePropagationStopped: boolean
  preventDefault: () => void
  stopPropagation: () => void
  stopImmediatePropagation?: () => void
}

class FakeElement {
  readonly tagName: string
  readonly attributes = new Map<string, string>()
  readonly classes = new Set<string>()
  readonly children: FakeElement[] = []
  readonly listeners = new Map<string, Set<Listener>>()
  readonly style: Record<string, string> = { display: "" }
  parentElement: FakeElement | null = null
  ownerDocument: FakeDocument | undefined
  value = ""
  checked = false
  innerHTML = ""

  constructor(tagName = "div", className = "", ownerDocument?: FakeDocument) {
    this.tagName = tagName.toUpperCase()
    if (className) this.className = className
    this.ownerDocument = ownerDocument
  }

  get id() {
    return this.attributes.get("id") ?? ""
  }

  set id(value: string) {
    this.attributes.set("id", value)
  }

  get className() {
    return [...this.classes].join(" ")
  }

  set className(value: string) {
    this.classes.clear()
    for (const name of value.split(/\s+/u).filter(Boolean)) this.classes.add(name)
    this.attributes.set("class", value)
  }

  get childElementCount() {
    return this.children.length
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string) {
    const text = String(value)
    this.attributes.set(name, text)
    if (name === "class") this.className = text
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
  }

  append(...nodes: FakeElement[]) {
    for (const node of nodes) {
      node.parentElement?.removeChild(node)
      node.parentElement = this
      node.ownerDocument ??= this.ownerDocument
      this.children.push(node)
    }
  }

  removeChild(node: FakeElement) {
    const index = this.children.indexOf(node)
    if (index !== -1) this.children.splice(index, 1)
    if (node.parentElement === this) node.parentElement = null
    return node
  }

  remove() {
    this.parentElement?.removeChild(this)
  }

  contains(node: unknown): boolean {
    if (!(node instanceof FakeElement)) return false
    let current: FakeElement | null = node
    while (current) {
      if (current === this) return true
      current = current.parentElement
    }
    return false
  }

  matches(selector: string): boolean {
    return splitSelectorList(selector).some((part) => {
      const compounds = splitDescendantParts(part).map(parseCompoundSelector)
      if (compounds.length === 0) return false
      const matchAt = (element: FakeElement | null, compoundIndex: number): boolean => {
        if (!element) return false
        if (!matchesCompound(element, compounds[compoundIndex])) return false
        if (compoundIndex === 0) return true
        return matchAt(element.parentElement, compoundIndex - 1)
      }
      return matchAt(this, compounds.length - 1)
    })
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    return this.parentElement?.closest(selector) ?? null
  }

  descendants(): FakeElement[] {
    const result: FakeElement[] = []
    const visit = (element: FakeElement) => {
      for (const child of element.children) {
        result.push(child)
        visit(child)
      }
    }
    visit(this)
    return result
  }

  querySelectorAll(selector: string): FakeElement[] {
    return this.descendants().filter((element) => element.matches(selector))
  }

  querySelector(selector: string): FakeElement | null {
    return this.querySelectorAll(selector)[0] ?? null
  }

  addEventListener(
    type: string,
    listener: Listener,
    options?: boolean | AddEventListenerOptions
  ) {
    const listeners = this.listeners.get(type) ?? new Set<Listener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
    if (typeof options === "object" && options?.signal) {
      const signal = options.signal
      if (signal.aborted) {
        listeners.delete(listener)
      } else {
        signal.addEventListener("abort", () => listeners.delete(listener), {
          once: true
        })
      }
    }
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener)
  }

  click(target: unknown = this, immediate = true): FakeClickEvent {
    const event: FakeClickEvent = {
      target,
      defaultPrevented: false,
      propagationStopped: false,
      immediatePropagationStopped: false,
      preventDefault: () => {
        event.defaultPrevented = true
      },
      stopPropagation: () => {
        event.propagationStopped = true
      }
    }
    if (immediate) {
      event.stopImmediatePropagation = () => {
        event.immediatePropagationStopped = true
      }
    }
    for (const listener of [...(this.listeners.get("click") ?? [])]) {
      listener(event as unknown as Event)
    }
    return event
  }
}

type FakeResponse = {
  ok: boolean
  json: () => Promise<unknown>
}

type FetchCall = {
  input: string
  init?: RequestInit
}

type FetchImplementation = (input: string, init?: RequestInit) => Promise<FakeResponse>

class FakeWindow {
  readonly fetch: FetchImplementation

  constructor(fetchImplementation: FetchImplementation) {
    this.fetch = fetchImplementation
  }
}

class FakeDocument {
  defaultView: FakeWindow | null = null
}

class FakeMutationObserver {
  static instances: FakeMutationObserver[] = []
  readonly callback: (records: MutationRecord[]) => void
  target: unknown
  options: MutationObserverInit | undefined
  disconnected = false

  constructor(callback: (records: MutationRecord[]) => void) {
    this.callback = callback
    FakeMutationObserver.instances.push(this)
  }

  observe(target: unknown, options: MutationObserverInit) {
    this.target = target
    this.options = options
  }

  disconnect() {
    this.disconnected = true
  }
}

const installGlobal = (key: string, value: unknown): (() => void) => {
  const globals = globalThis as Record<string, unknown>
  const previous = Object.getOwnPropertyDescriptor(globalThis, key)
  Object.defineProperty(globalThis, key, {
    configurable: true,
    writable: true,
    value
  })
  return () => {
    if (previous) Object.defineProperty(globalThis, key, previous)
    else delete globals[key]
  }
}

const mutationRecord = (
  target: unknown,
  addedNodes: unknown[] = [],
  removedNodes: unknown[] = []
) =>
  ({
    type: "childList",
    target,
    addedNodes,
    removedNodes
  }) as unknown as MutationRecord

const flushAsync = async () => {
  await new Promise<void>((resolve) => setImmediate(resolve))
}

type OptionName = "all" | "source" | "files" | "new" | "title" | "move" | "tags" | "meta"

const optionNames: OptionName[] = [
  "all",
  "source",
  "files",
  "new",
  "title",
  "move",
  "tags",
  "meta"
]

const defaultOptionValues: Record<OptionName, boolean> = {
  all: true,
  source: false,
  files: false,
  new: false,
  title: false,
  move: false,
  tags: false,
  meta: false
}

const jsonResponse = (value: unknown): FakeResponse => ({
  ok: true,
  json: async () => value
})

const buildSiteChanges = (
  config: {
    fetchImplementation?: FetchImplementation
    pageId?: number | string
    options?: Partial<Record<OptionName, boolean>>
    omit?: string[]
    categoryValue?: string
    perpageValue?: string
    buttonOnclick?: string | null
    noWindow?: boolean
  } = {}
) => {
  const calls: FetchCall[] = []
  const response =
    config.fetchImplementation ??
    (async () => jsonResponse({ status: "ok", body: "<div>fresh</div>" }))
  const fetchImplementation: FetchImplementation = (input, init) => {
    calls.push({ input, init })
    return response(input, init)
  }
  const document = new FakeDocument()
  if (!config.noWindow) document.defaultView = new FakeWindow(fetchImplementation)

  const root = new FakeElement("section", "", document)
  const box = new FakeElement("div", "site-changes-box", document)
  const omitted = new Set(config.omit ?? [])
  const controls = new Map<OptionName, FakeElement>()
  const optionValues = config.options ?? defaultOptionValues

  for (const name of optionNames) {
    const id = `rev-type-${name}`
    if (omitted.has(id)) continue
    const control = new FakeElement("input", "", document)
    control.setAttribute("id", id)
    control.setAttribute("type", "checkbox")
    control.checked = optionValues[name] ?? false
    box.append(control)
    controls.set(name, control)
  }

  let category: FakeElement | null = null
  if (!omitted.has("rev-category")) {
    category = new FakeElement("select", "", document)
    category.setAttribute("id", "rev-category")
    category.value = config.categoryValue ?? "42"
    box.append(category)
  }

  let perpage: FakeElement | null = null
  if (!omitted.has("rev-perpage")) {
    perpage = new FakeElement("select", "", document)
    perpage.setAttribute("id", "rev-perpage")
    perpage.value = config.perpageValue ?? "20"
    box.append(perpage)
  }

  let list: FakeElement | null = null
  if (!omitted.has("site-changes-list")) {
    list = new FakeElement("div", "changes-list", document)
    list.setAttribute("id", "site-changes-list")
    list.innerHTML = "<div>old</div>"
    box.append(list)
  }

  let button: FakeElement | null = null
  if (!omitted.has("button")) {
    button = new FakeElement("input", "", document)
    button.setAttribute("type", "button")
    button.setAttribute("value", "Update list")
    const onclick =
      config.buttonOnclick === undefined
        ? "WIKIDOT.modules.SiteChangesModule.listeners.updateList(null)"
        : config.buttonOnclick
    if (onclick !== null) button.setAttribute("onclick", onclick)
    box.append(button)
  }

  root.append(box)
  const controller = wikidotSiteChanges(root as unknown as HTMLElement, {
    pageId: config.pageId ?? 123
  })

  return { root, box, controls, category, perpage, list, button, controller, calls }
}

const buildToc = (config: { includeList?: boolean; controls?: number } = {}) => {
  const node = new FakeElement("main")
  const toc = new FakeElement("div")
  toc.id = "toc"
  const bar = new FakeElement("div")
  bar.id = "toc-action-bar"

  const fold = new FakeElement("a")
  fold.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
  const unfold = new FakeElement("a")
  unfold.setAttribute("onclick", "WIKIDOT.page.listeners.unfoldToc(event)")
  bar.append(fold, unfold)

  const controlCount = config.controls ?? 2
  while (bar.children.length < controlCount) {
    const extra = new FakeElement("a")
    bar.append(extra)
  }
  if (controlCount === 1) {
    bar.removeChild(unfold)
  }

  toc.append(bar)
  let list: FakeElement | null = null
  if (config.includeList !== false) {
    list = new FakeElement("div")
    list.id = "toc-list"
    toc.append(list)
  }
  node.append(toc)
  return { node, toc, bar, fold, unfold, list }
}

describe("wikidot site changes behavior", () => {
  let restoreElement: () => void = () => {}

  beforeEach(() => {
    restoreElement = installGlobal("Element", FakeElement)
  })

  afterEach(() => {
    restoreElement()
  })

  test("maps observed revision filter selections to options payloads", async () => {
    const cases: {
      label: string
      options: Partial<Record<OptionName, boolean>>
      expected: string | null
    }[] = [
      { label: "all", options: { all: true }, expected: '{"all":true}' },
      { label: "source", options: { source: true }, expected: '{"source":true}' },
      { label: "files", options: { files: true }, expected: '{"files":true}' },
      { label: "none", options: {}, expected: null },
      {
        label: "all and source",
        options: { all: true, source: true },
        expected: null
      },
      { label: "all and files", options: { all: true, files: true }, expected: null },
      { label: "all and other", options: { all: true, new: true }, expected: null },
      {
        label: "source and files",
        options: { source: true, files: true },
        expected: null
      },
      {
        label: "source and other",
        options: { source: true, tags: true },
        expected: null
      },
      {
        label: "files and other",
        options: { files: true, meta: true },
        expected: null
      },
      { label: "only other", options: { move: true }, expected: null }
    ]

    for (const entry of cases) {
      const { root, button, calls } = buildSiteChanges({ options: entry.options })
      assert.ok(button)
      root.click(button)
      if (entry.expected === null) {
        assert.equal(calls.length, 0, entry.label)
        continue
      }
      assert.equal(calls.length, 1, entry.label)
      const body = new URLSearchParams(String(calls[0].init?.body))
      assert.equal(body.get("options"), entry.expected, entry.label)
      await flushAsync()
    }
  })

  test("posts update requests and applies successful string responses", async () => {
    const { root, button, list, calls } = buildSiteChanges({
      pageId: 321,
      categoryValue: "100000011",
      perpageValue: "50",
      buttonOnclick: "WIKIDOT.modules.SiteChangesModule.listeners.updateList(null)",
      fetchImplementation: async () =>
        jsonResponse({ status: "ok", body: "<div>replacement</div>" })
    })
    assert.ok(button)
    assert.ok(list)

    const event = root.click(button)
    assert.equal(event.defaultPrevented, true)
    assert.equal(event.propagationStopped, true)
    assert.equal(event.immediatePropagationStopped, true)
    assert.equal(calls.length, 1)
    assert.equal(calls[0].input, "/ajax-module-connector.php")
    assert.equal(calls[0].init?.method, "POST")
    assert.equal(calls[0].init?.credentials, "same-origin")
    assert.deepEqual(calls[0].init?.headers, {
      "content-type": "application/x-www-form-urlencoded"
    })
    const body = new URLSearchParams(String(calls[0].init?.body))
    assert.equal(body.get("moduleName"), "changes/SiteChangesListModule")
    assert.equal(body.get("page"), "1")
    assert.equal(body.get("perpage"), "50")
    assert.equal(body.get("pageId"), "321")
    assert.equal(body.get("categoryId"), "100000011")
    assert.equal(body.get("options"), '{"all":true}')

    await flushAsync()
    assert.equal(list.innerHTML, "<div>replacement</div>")

    const withoutImmediate = root.click(button, false)
    assert.equal(withoutImmediate.defaultPrevented, true)
    assert.equal(withoutImmediate.immediatePropagationStopped, false)
    assert.equal(calls.length, 2)
    await flushAsync()
  })

  test("ignores unsuccessful, malformed, and rejected update responses", async () => {
    let jsonCalls = 0
    const scenarios: { label: string; fetchImplementation: FetchImplementation }[] = [
      {
        label: "non-ok response",
        fetchImplementation: async () => ({
          ok: false,
          json: async () => {
            jsonCalls += 1
            return { status: "ok", body: "<div>ignored</div>" }
          }
        })
      },
      {
        label: "non-ok payload status",
        fetchImplementation: async () =>
          jsonResponse({ status: "error", body: "<div>ignored</div>" })
      },
      {
        label: "non-string payload body",
        fetchImplementation: async () => jsonResponse({ status: "ok", body: 42 })
      },
      {
        label: "null payload",
        fetchImplementation: async () => jsonResponse(null)
      },
      {
        label: "rejected fetch",
        fetchImplementation: async () => {
          throw new Error("network failure")
        }
      },
      {
        label: "rejected json",
        fetchImplementation: async () => ({
          ok: true,
          json: async () => {
            throw new Error("invalid json")
          }
        })
      }
    ]

    for (const scenario of scenarios) {
      const { root, button, list, calls } = buildSiteChanges({
        fetchImplementation: scenario.fetchImplementation
      })
      assert.ok(button)
      assert.ok(list)
      const event = root.click(button)
      assert.equal(event.defaultPrevented, true, scenario.label)
      assert.equal(calls.length, 1, scenario.label)
      await flushAsync()
      assert.equal(list.innerHTML, "<div>old</div>", scenario.label)
    }
    assert.equal(jsonCalls, 0)
  })

  test("validates numeric page identifiers and updates the page id", async () => {
    for (const pageId of [0, "0", "", "-1", "1.5", "01", "abc", " 12"]) {
      const { root, button, calls } = buildSiteChanges({ pageId })
      assert.ok(button)
      root.click(button)
      assert.equal(calls.length, 0, String(pageId))
    }

    const unsafe = buildSiteChanges({ pageId: "9007199254740992" })
    assert.ok(unsafe.button)
    unsafe.root.click(unsafe.button)
    assert.equal(unsafe.calls.length, 0)

    const { root, button, controller, calls } = buildSiteChanges({
      pageId: 123,
      fetchImplementation: async () =>
        jsonResponse({ status: "ok", body: "<div>updated</div>" })
    })
    assert.ok(button)
    controller.update({ pageId: "456" })
    root.click(button)
    assert.equal(calls.length, 1)
    const body = new URLSearchParams(String(calls[0].init?.body))
    assert.equal(body.get("pageId"), "456")
    await flushAsync()

    controller.update({ pageId: 0 })
    root.click(button)
    assert.equal(calls.length, 1)
  })

  test("ignores clicks without a contained legacy update control", () => {
    const textClick = buildSiteChanges()
    const textEvent = textClick.root.click(new FakeText("not an element"))
    assert.equal(textEvent.defaultPrevented, false)
    assert.equal(textClick.calls.length, 0)

    const unrelated = buildSiteChanges()
    assert.ok(unrelated.list)
    const unrelatedEvent = unrelated.root.click(unrelated.list)
    assert.equal(unrelatedEvent.defaultPrevented, false)
    assert.equal(unrelated.calls.length, 0)

    const external = buildSiteChanges()
    assert.ok(external.button)
    const contained = buildSiteChanges()
    const externalEvent = contained.root.click(external.button)
    assert.equal(externalEvent.defaultPrevented, false)
    assert.equal(contained.calls.length, 0)

    const wrongHandler = buildSiteChanges({ buttonOnclick: "other()" })
    assert.ok(wrongHandler.button)
    const wrongHandlerEvent = wrongHandler.root.click(wrongHandler.button)
    assert.equal(wrongHandlerEvent.defaultPrevented, false)
    assert.equal(wrongHandler.calls.length, 0)

    const missingHandler = buildSiteChanges({ buttonOnclick: null })
    assert.ok(missingHandler.button)
    const missingHandlerEvent = missingHandler.root.click(missingHandler.button)
    assert.equal(missingHandlerEvent.defaultPrevented, false)
    assert.equal(missingHandler.calls.length, 0)
  })

  test("requires every revision control and box element before acting", () => {
    const omittedIds = [
      ...optionNames.map((name) => `rev-type-${name}`),
      "rev-category",
      "rev-perpage",
      "site-changes-list"
    ]
    for (const omitted of omittedIds) {
      const { root, button, calls } = buildSiteChanges({ omit: [omitted] })
      assert.ok(button)
      const event = root.click(button)
      assert.equal(event.defaultPrevented, true, omitted)
      assert.equal(calls.length, 0, omitted)
    }

    const missingButton = buildSiteChanges({ omit: ["button"] })
    assert.equal(missingButton.button, null)
    const missingButtonEvent = missingButton.root.click(missingButton.list)
    assert.equal(missingButtonEvent.defaultPrevented, false)
    assert.equal(missingButton.calls.length, 0)
  })

  test("stops after preventing navigation when no default view exists", () => {
    const { root, button, calls } = buildSiteChanges({ noWindow: true })
    assert.ok(button)
    const event = root.click(button)
    assert.equal(event.defaultPrevented, true)
    assert.equal(event.propagationStopped, true)
    assert.equal(event.immediatePropagationStopped, true)
    assert.equal(calls.length, 0)
  })

  test("destroy removes the document click listener", async () => {
    const { root, button, controller, calls } = buildSiteChanges({
      fetchImplementation: async () =>
        jsonResponse({ status: "ok", body: "<div>updated</div>" })
    })
    assert.ok(button)
    root.click(button)
    assert.equal(calls.length, 1)
    await flushAsync()

    controller.destroy()
    const event = root.click(button)
    assert.equal(event.defaultPrevented, false)
    assert.equal(calls.length, 1)
  })
})

describe("wikidot table of contents behavior", () => {
  let restoreElement: () => void = () => {}
  let restoreMutationObserver: () => void = () => {}

  beforeEach(() => {
    FakeMutationObserver.instances = []
    restoreElement = installGlobal("Element", FakeElement)
    restoreMutationObserver = installGlobal("MutationObserver", FakeMutationObserver)
  })

  afterEach(() => {
    FakeMutationObserver.instances = []
    restoreElement()
    restoreMutationObserver()
  })

  test("initializes legacy controls and scans only added subtrees", () => {
    const { node, bar, fold, unfold } = buildToc()
    const unrelated = new FakeElement("a")
    unrelated.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    node.append(unrelated)

    const action = wikidotToc(node as unknown as HTMLElement)
    assert.equal(fold.getAttribute("onclick"), null)
    assert.equal(unfold.getAttribute("onclick"), null)
    assert.equal(
      unrelated.getAttribute("onclick"),
      "WIKIDOT.page.listeners.foldToc(event)"
    )

    const observer = FakeMutationObserver.instances[0]
    assert.ok(observer)
    assert.equal(observer.target, node)
    assert.deepEqual(observer.options, { childList: true, subtree: true })

    const direct = new FakeElement("a")
    direct.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    bar.append(direct)
    observer.callback([mutationRecord(bar, [direct])])
    assert.equal(direct.getAttribute("onclick"), null)

    const empty = new FakeElement("span")
    empty.setAttribute("onclick", "foldToc")
    const text = new FakeText("noise")
    node.append(empty)
    observer.callback([mutationRecord(node, [text, empty])])
    assert.equal(empty.getAttribute("onclick"), "foldToc")

    const wrapper = new FakeElement("div")
    const nestedBar = new FakeElement("div")
    nestedBar.id = "toc-action-bar"
    const nestedLink = new FakeElement("a")
    nestedLink.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    nestedBar.append(nestedLink)
    wrapper.append(nestedBar)
    node.append(wrapper)
    observer.callback([mutationRecord(node, [wrapper]), mutationRecord(node, [])])
    assert.equal(nestedLink.getAttribute("onclick"), null)

    const linkWithChild = new FakeElement("a")
    linkWithChild.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    linkWithChild.append(new FakeElement("span"))
    bar.append(linkWithChild)
    observer.callback([mutationRecord(bar, [linkWithChild])])
    assert.equal(linkWithChild.getAttribute("onclick"), null)

    action.destroy()
    assert.equal(observer.disconnected, true)
  })

  test("folds and unfolds the list from click controls", () => {
    const { node, fold, unfold, list } = buildToc()
    assert.ok(list)
    const action = wikidotToc(node as unknown as HTMLElement)

    const foldEvent = node.click(fold)
    assert.equal(foldEvent.defaultPrevented, true)
    assert.equal(list.style.display, "none")
    assert.equal(fold.style.display, "none")
    assert.equal(unfold.style.display, "")

    const child = new FakeElement("span")
    unfold.append(child)
    const unfoldEvent = node.click(child)
    assert.equal(unfoldEvent.defaultPrevented, true)
    assert.equal(list.style.display, "block")
    assert.equal(fold.style.display, "")
    assert.equal(unfold.style.display, "none")

    const secondFold = node.click(fold)
    assert.equal(secondFold.defaultPrevented, true)
    assert.equal(list.style.display, "none")

    action.destroy()
  })

  test("ignores clicks that do not resolve to exactly two valid controls", () => {
    const basic = buildToc()
    assert.ok(basic.list)
    const basicAction = wikidotToc(basic.node as unknown as HTMLElement)

    const nonElementEvent = basic.node.click(new FakeText("text"))
    assert.equal(nonElementEvent.defaultPrevented, false)
    assert.equal(basic.list.style.display, "")

    const unrelatedEvent = basic.node.click(basic.node)
    assert.equal(unrelatedEvent.defaultPrevented, false)

    const external = buildToc()
    const externalEvent = basic.node.click(external.fold)
    assert.equal(externalEvent.defaultPrevented, false)

    const noTocBar = new FakeElement("div")
    noTocBar.id = "toc-action-bar"
    const noTocLink = new FakeElement("a")
    noTocBar.append(noTocLink)
    basic.node.append(noTocBar)
    const noTocEvent = basic.node.click(noTocLink)
    assert.equal(noTocEvent.defaultPrevented, false)

    const third = new FakeElement("a")
    basic.bar.append(third)
    const thirdEvent = basic.node.click(third)
    assert.equal(thirdEvent.defaultPrevented, false)
    basicAction.destroy()

    const single = buildToc({ controls: 1 })
    assert.ok(single.list)
    const singleAction = wikidotToc(single.node as unknown as HTMLElement)
    const singleEvent = single.node.click(single.fold)
    assert.equal(singleEvent.defaultPrevented, false)
    assert.equal(single.list.style.display, "")
    singleAction.destroy()

    const noList = buildToc({ includeList: false })
    const noListAction = wikidotToc(noList.node as unknown as HTMLElement)
    const noListEvent = noList.node.click(noList.fold)
    assert.equal(noListEvent.defaultPrevented, false)
    noListAction.destroy()

    const three = buildToc({ controls: 3 })
    const threeAction = wikidotToc(three.node as unknown as HTMLElement)
    const threeEvent = three.node.click(three.bar.children[2])
    assert.equal(threeEvent.defaultPrevented, false)
    threeAction.destroy()
  })

  test("destroy aborts click handling and disconnects the observer", () => {
    const { node, fold, list } = buildToc()
    assert.ok(list)
    const action = wikidotToc(node as unknown as HTMLElement)
    const observer = FakeMutationObserver.instances[0]
    assert.ok(observer)

    action.destroy()
    assert.equal(observer.disconnected, true)
    const event = node.click(fold)
    assert.equal(event.defaultPrevented, false)
    assert.equal(list.style.display, "")
    assert.equal(fold.style.display, "")
  })
})
