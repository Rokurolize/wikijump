import assert from "node:assert/strict"
import test from "node:test"

import { wikidotMenu } from "../src/lib/wikidot/wikidot-menus.ts"
import { wikidotTabviews } from "../src/lib/wikidot/wikidot-tabviews.ts"

type FakeListener = (event: Event) => void

class FakeNode {
  parentElement: FakeElement | null = null
  nodeType: number

  constructor(nodeType: number) {
    this.nodeType = nodeType
  }

  dispatchEvent(event: Event) {
    if (!event.target) Object.defineProperty(event, "target", { value: this })
    let current: FakeElement | null =
      this instanceof FakeElement ? this : this.parentElement
    while (current) {
      for (const listener of [...(current.listeners.get(event.type) ?? [])]) {
        listener(event)
      }
      current = current.parentElement
    }
    return !event.defaultPrevented
  }
}

class FakeText extends FakeNode {
  data: string

  constructor(data: string) {
    super(3)
    this.data = data
  }
}
Object.assign(FakeNode, { ELEMENT_NODE: 1, TEXT_NODE: 3 })

class FakeElement extends FakeNode {
  tagName: string
  childNodes: FakeNode[] = []
  listeners = new Map<string, FakeListener[]>()
  classes = new Set<string>()
  attributes = new Map<string, string>()
  style: Record<string, string> = {}
  href = ""

  constructor(tagName: string, className = "") {
    super(1)
    this.tagName = tagName.toUpperCase()
    this.className = className
  }

  get className() {
    return [...this.classes].join(" ")
  }

  set className(value: string) {
    this.classes = new Set(value.split(/\s+/u).filter(Boolean))
  }

  get classList() {
    return {
      add: (...names: string[]) => {
        for (const name of names) this.classes.add(name)
      },
      remove: (...names: string[]) => {
        for (const name of names) this.classes.delete(name)
      },
      contains: (name: string) => this.classes.has(name),
      toggle: (name: string, force?: boolean) => {
        const enabled = force ?? !this.classes.has(name)
        if (enabled) this.classes.add(name)
        else this.classes.delete(name)
        return enabled
      }
    }
  }

  get firstChild() {
    return this.childNodes[0] ?? null
  }

  get children() {
    return this.childNodes.filter(
      (node): node is FakeElement => node instanceof FakeElement
    )
  }

  get textContent(): string {
    return this.childNodes
      .map((node) =>
        node instanceof FakeText ? node.data : (node as FakeElement).textContent
      )
      .join("")
  }

  set textContent(value: string) {
    this.childNodes = []
    if (value) this.append(new FakeText(value))
  }

  append(...nodes: FakeNode[]) {
    for (const node of nodes) {
      node.parentElement?.removeChild(node)
      node.parentElement = this
      this.childNodes.push(node)
    }
  }

  appendChild(node: FakeNode) {
    this.append(node)
    return node
  }

  insertBefore(node: FakeNode, reference: FakeNode | null) {
    node.parentElement?.removeChild(node)
    node.parentElement = this
    const index = reference ? this.childNodes.indexOf(reference) : -1
    if (index === -1) this.childNodes.push(node)
    else this.childNodes.splice(index, 0, node)
    return node
  }

  removeChild(node: FakeNode) {
    const index = this.childNodes.indexOf(node)
    if (index !== -1) this.childNodes.splice(index, 1)
    if (node.parentElement === this) node.parentElement = null
    return node
  }

  remove() {
    this.parentElement?.removeChild(this)
  }

  contains(node: FakeNode | null) {
    for (let current: FakeNode | null = node; current; current = current.parentElement) {
      if (current === this) return true
    }
    return false
  }

  descendants(): FakeElement[] {
    return this.children.flatMap((child) => [child, ...child.descendants()])
  }

  getElementsByTagName(tagName: string) {
    const expected = tagName.toUpperCase()
    return this.descendants().filter((element) => element.tagName === expected)
  }

  private matchesSimple(selector: string) {
    if (selector === "li") return this.tagName === "LI"
    if (selector.startsWith(".")) return this.classes.has(selector.slice(1))
    return false
  }

  private matchesTabLink() {
    const item = this.parentElement
    const list = item?.parentElement
    const tabView = list?.parentElement
    return (
      this.tagName === "A" &&
      item?.tagName === "LI" &&
      list?.tagName === "UL" &&
      list.classes.has("yui-nav") === true &&
      tabView?.classes.has("yui-navset") === true
    )
  }

  closest(selector: string): FakeElement | null {
    const matched =
      selector === ".yui-navset > .yui-nav > li > a"
        ? this.matchesTabLink()
        : this.matchesSimple(selector)
    if (matched) return this
    return this.parentElement?.closest(selector) ?? null
  }

  querySelectorAll(selector: string): FakeElement[] {
    if (selector === ".yui-navset") {
      return this.descendants().filter((element) => element.classes.has("yui-navset"))
    }
    if (selector === "li") return this.getElementsByTagName("li")
    return []
  }

  querySelector(selector: string): FakeElement | null {
    if (selector === ":scope > .yui-nav > li.selected") {
      for (const child of this.children) {
        if (!child.classes.has("yui-nav")) continue
        for (const item of child.children) {
          if (item.tagName === "LI" && item.classes.has("selected")) return item
        }
      }
      return null
    }
    return this.querySelectorAll(selector)[0] ?? null
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, String(value))
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
  }

  addEventListener(
    type: string,
    listener: FakeListener,
    options?: AddEventListenerOptions
  ) {
    const listeners = this.listeners.get(type) ?? []
    listeners.push(listener)
    this.listeners.set(type, listeners)
    const signal = options?.signal
    if (signal) {
      if (signal.aborted) {
        this.removeEventListener(type, listener)
      } else {
        signal.addEventListener("abort", () => this.removeEventListener(type, listener), {
          once: true
        })
      }
    }
  }

  removeEventListener(type: string, listener: FakeListener) {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }
}

class FakeMutationObserver {
  static instances: FakeMutationObserver[] = []
  disconnected = false

  callback: (records: MutationRecord[]) => void

  constructor(callback: (records: MutationRecord[]) => void) {
    this.callback = callback
    FakeMutationObserver.instances.push(this)
  }

  observe() {
    return undefined
  }

  disconnect() {
    this.disconnected = true
  }
}

const makeEvent = (target: unknown, type = "mouseover") => {
  const event = {
    type,
    target,
    defaultPrevented: false,
    preventDefault() {
      event.defaultPrevented = true
    }
  }
  return event as Event
}

const installFakeBrowser = () => {
  const globals = globalThis as Record<string, unknown>
  const keys = [
    "Element",
    "HTMLElement",
    "Node",
    "MutationObserver",
    "document",
    "window"
  ]
  const previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
  FakeMutationObserver.instances = []
  const body = new FakeElement("body")
  const identified = new Map<string, FakeElement>()
  let nextTimeout = 1
  const timeouts = new Map<number, () => void>()
  const documentFake = {
    readyState: "complete",
    body,
    createElement: (tagName: string) => new FakeElement(tagName),
    createTextNode: (value: string) => new FakeText(value),
    getElementById: (id: string) => identified.get(id) ?? null
  }
  const windowFake = {
    setTimeout: (callback: () => void) => {
      const id = nextTimeout++
      timeouts.set(id, callback)
      return id
    },
    clearTimeout: (id: number) => {
      timeouts.delete(id)
    }
  }
  Object.assign(globals, {
    Element: FakeElement,
    HTMLElement: FakeElement,
    Node: FakeNode,
    MutationObserver: FakeMutationObserver,
    document: documentFake,
    window: windowFake
  })
  return {
    body,
    documentFake,
    identified,
    timeouts,
    windowFake,
    restore: () => Object.assign(globals, previous)
  }
}

const mutationRecord = (
  target: unknown,
  addedNodes: unknown[] = [],
  removedNodes: unknown[] = []
) =>
  ({
    target,
    addedNodes,
    removedNodes
  }) as unknown as MutationRecord

test("wikidotMenu delegates hover state and incrementally wraps added list text", () => {
  const browser = installFakeBrowser()
  try {
    const root = new FakeElement("div")
    const list = new FakeElement("ul")
    const outer = new FakeElement("li")
    const outerText = new FakeText("Outer")
    const nested = new FakeElement("ul")
    const inner = new FakeElement("li")
    const innerText = new FakeText("Inner")
    const emphasis = new FakeElement("em")
    const emptyItem = new FakeElement("li")
    root.append(list)
    list.append(outer, emptyItem)
    outer.append(outerText, nested)
    nested.append(inner)
    inner.append(innerText, emphasis)

    const action = wikidotMenu(root as unknown as Element, { list: true })
    assert.equal(FakeMutationObserver.instances.length, 1)
    assert.equal(outer.firstChild instanceof FakeElement, true)
    assert.equal((outer.firstChild as FakeElement).tagName, "A")
    // eslint-disable-next-line no-script-url -- Assert fixMenuList's exact inert href.
    assert.equal((outer.firstChild as FakeElement).href, "javascript:;")
    assert.equal((inner.firstChild as FakeElement).tagName, "A")

    emphasis.dispatchEvent(makeEvent(emphasis))
    assert.equal(outer.classes.has("sfhover"), true)
    assert.equal(inner.classes.has("sfhover"), true)
    emphasis.dispatchEvent(makeEvent(emphasis, "mouseout"))
    assert.equal(outer.classes.has("sfhover"), false)
    assert.equal(inner.classes.has("sfhover"), false)

    innerText.dispatchEvent(makeEvent(innerText))
    assert.equal(inner.classes.has("sfhover"), true)
    innerText.dispatchEvent(makeEvent(innerText, "mouseout"))

    const mouseover = root.listeners.get("mouseover")?.[0]
    assert.ok(mouseover)
    assert.doesNotThrow(() => mouseover(makeEvent({})))

    const addedContainer = new FakeElement("div")
    const addedItem = new FakeElement("li")
    addedItem.append(new FakeText("Added"))
    addedContainer.append(addedItem)
    const directItem = new FakeElement("li")
    directItem.append(new FakeText("Direct"))
    list.append(addedContainer, directItem)
    FakeMutationObserver.instances[0].callback([
      mutationRecord(list, [addedContainer, directItem, new FakeNode(8)])
    ])
    assert.equal((addedItem.firstChild as FakeElement).tagName, "A")
    assert.equal((directItem.firstChild as FakeElement).tagName, "A")

    const lateItem = new FakeElement("li")
    list.append(lateItem)
    const lateText = new FakeText("Late")
    lateItem.append(lateText)
    FakeMutationObserver.instances[0].callback([mutationRecord(lateItem, [lateText])])
    assert.equal((lateItem.firstChild as FakeElement).tagName, "A")

    const outsideItem = new FakeElement("li")
    const outsideText = new FakeText("Outside")
    outsideItem.append(outsideText)
    FakeMutationObserver.instances[0].callback([
      mutationRecord(outsideItem, [outsideText])
    ])
    assert.equal(outsideItem.firstChild, outsideText)

    if (!action?.destroy) throw new Error("menu action did not return destroy")
    action.destroy()
    assert.equal(FakeMutationObserver.instances[0].disconnected, true)
    emphasis.dispatchEvent(makeEvent(emphasis))
    assert.equal(inner.classes.has("sfhover"), false)
  } finally {
    browser.restore()
  }
})

test("wikidotMenu without list mode keeps text unchanged and installs no observer", () => {
  const browser = installFakeBrowser()
  try {
    const root = new FakeElement("div")
    const item = new FakeElement("li")
    item.append(new FakeText("Plain"))
    root.append(item)
    const action = wikidotMenu(root as unknown as Element, undefined)
    assert.equal(FakeMutationObserver.instances.length, 0)
    assert.equal(item.firstChild instanceof FakeText, true)
    item.dispatchEvent(makeEvent(item))
    assert.equal(item.classes.has("sfhover"), true)
    if (!action?.destroy) throw new Error("menu action did not return destroy")
    action.destroy()
  } finally {
    browser.restore()
  }
})

const buildTabView = () => {
  const tabView = new FakeElement("div", "yui-navset")
  const nav = new FakeElement("ul", "yui-nav")
  const firstItem = new FakeElement("li", "selected")
  const secondItem = new FakeElement("li")
  const firstLink = new FakeElement("a")
  const secondLink = new FakeElement("a")
  const content = new FakeElement("div", "yui-content")
  const firstPanel = new FakeElement("div")
  const secondPanel = new FakeElement("div")
  firstPanel.style.display = "block"
  secondPanel.style.display = "none"
  tabView.append(nav, content)
  nav.append(firstItem, secondItem)
  firstItem.append(firstLink)
  secondItem.append(secondLink)
  content.append(firstPanel, secondPanel)
  return {
    tabView,
    nav,
    firstItem,
    secondItem,
    firstLink,
    secondLink,
    content,
    firstPanel,
    secondPanel
  }
}

test("wikidotTabviews initializes once and reacts only to changed tabview subtrees", () => {
  const browser = installFakeBrowser()
  try {
    const dummy = new FakeElement("div")
    browser.identified.set("dummy-ondomready-block", dummy)
    const root = new FakeElement("main")
    const initial = buildTabView()
    root.append(initial.tabView)

    const action = wikidotTabviews(root as unknown as HTMLElement)
    assert.equal(initial.tabView.classes.has("yui-navset-top"), true)
    assert.equal(initial.firstItem.getAttribute("title"), "active")
    assert.equal(FakeMutationObserver.instances.length, 1)

    const replacement = buildTabView()
    const replacementHolder = new FakeElement("div")
    replacementHolder.append(replacement.tabView)
    root.append(replacementHolder)
    initial.firstItem.removeAttribute("title")
    FakeMutationObserver.instances[0].callback([
      mutationRecord(root, [replacementHolder, new FakeText("noise")])
    ])
    assert.equal(replacement.tabView.classes.has("yui-navset-top"), true)
    assert.equal(replacement.firstItem.getAttribute("title"), "active")
    assert.equal(initial.firstItem.getAttribute("title"), null)

    const addedItem = new FakeElement("li")
    const addedLink = new FakeElement("a")
    addedItem.append(addedLink)
    initial.nav.append(addedItem)
    initial.firstItem.removeAttribute("title")
    FakeMutationObserver.instances[0].callback([mutationRecord(initial.nav, [addedItem])])
    assert.equal(initial.firstItem.getAttribute("title"), "active")

    initial.firstItem.removeAttribute("title")
    FakeMutationObserver.instances[0].callback([
      mutationRecord(initial.nav, [], [addedItem]),
      mutationRecord({}, [], [addedItem])
    ])
    assert.equal(initial.firstItem.getAttribute("title"), "active")

    const outside = buildTabView()
    const outsideHolder = new FakeElement("div")
    outsideHolder.append(outside.tabView)
    FakeMutationObserver.instances[0].callback([mutationRecord(root, [outsideHolder])])
    assert.equal(outside.tabView.classes.has("yui-navset-top"), false)

    const click = makeEvent(initial.secondLink, "click")
    initial.secondLink.dispatchEvent(click)
    assert.equal(click.defaultPrevented, true)
    assert.equal(initial.secondItem.classes.has("selected"), true)
    assert.equal(initial.secondItem.getAttribute("title"), "active")
    assert.equal(initial.firstItem.classes.has("selected"), false)
    assert.equal(initial.firstPanel.style.display, "none")
    assert.equal(initial.secondPanel.style.display, "block")

    action.destroy()
    assert.equal(FakeMutationObserver.instances[0].disconnected, true)
  } finally {
    browser.restore()
  }
})

test("wikidotTabviews polling stops after parsing, starts once ready, and destroy clears it", () => {
  const browser = installFakeBrowser()
  try {
    browser.documentFake.readyState = "loading"
    const root = new FakeElement("main")
    const action = wikidotTabviews(root as unknown as HTMLElement)
    assert.equal(browser.timeouts.size, 1)
    const [timeoutId, readyCallback] = [...browser.timeouts.entries()][0]

    action.destroy()
    assert.equal(browser.timeouts.size, 0)
    browser.timeouts.delete(timeoutId)
    readyCallback()
    assert.equal(FakeMutationObserver.instances.length, 0)

    const second = wikidotTabviews(root as unknown as HTMLElement)
    assert.equal(browser.timeouts.size, 1)
    const [secondTimeoutId, secondCallback] = [...browser.timeouts.entries()][0]
    browser.documentFake.readyState = "complete"
    const dummy = new FakeElement("div")
    browser.identified.set("dummy-ondomready-block", dummy)
    browser.timeouts.delete(secondTimeoutId)
    secondCallback()
    assert.equal(FakeMutationObserver.instances.length, 1)
    secondCallback()
    assert.equal(FakeMutationObserver.instances.length, 1)
    second.destroy()
    assert.equal(timeoutId > 0, true)

    browser.identified.clear()
    const third = wikidotTabviews(root as unknown as HTMLElement)
    assert.equal(browser.timeouts.size, 0)
    assert.equal(FakeMutationObserver.instances.length, 1)
    third.destroy()

    browser.documentFake.body = null as unknown as FakeElement
    const fourth = wikidotTabviews(root as unknown as HTMLElement)
    assert.equal(browser.timeouts.size, 0)
    fourth.destroy()
  } finally {
    browser.restore()
  }
})
