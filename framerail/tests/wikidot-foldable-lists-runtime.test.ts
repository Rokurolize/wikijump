import assert from "node:assert/strict"
import test from "node:test"

import { wikidotFoldableLists } from "../src/lib/wikidot/wikidot-foldable-lists.ts"

type FakeListener = (event: Event) => void

class FakeNode {
  parentElement: FakeElement | null = null
  nodeType: number

  constructor(nodeType: number) {
    this.nodeType = nodeType
  }
}
Object.assign(FakeNode, { ELEMENT_NODE: 1, TEXT_NODE: 3 })

class FakeText extends FakeNode {
  data: string

  constructor(data: string) {
    super(3)
    this.data = data
  }
}

class FakeElement extends FakeNode {
  tagName: string
  childNodes: FakeNode[] = []
  listeners = new Map<string, FakeListener[]>()
  classes = new Set<string>()
  attributes = new Map<string, string>()
  style: Record<string, string> = {}
  href = ""
  id = ""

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
      contains: (name: string) => this.classes.has(name),
      remove: (...names: string[]) => {
        for (const name of names) this.classes.delete(name)
      },
      replace: (oldName: string, newName: string) => {
        if (!this.classes.has(oldName)) return false
        this.classes.delete(oldName)
        this.classes.add(newName)
        return true
      },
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

  get childElementCount() {
    return this.children.length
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

  private matchesSimple(selector: string) {
    if (selector.startsWith("#")) return this.id === selector.slice(1)
    const [tag = "", className = ""] = selector.split(".", 2)
    if (className && !this.classes.has(className)) return false
    if (!tag) return className ? this.classes.has(className) : false
    return this.tagName === tag.toUpperCase()
  }

  matches(selector: string) {
    return selector.split(",").some((part) => this.matchesSimple(part.trim()))
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    return this.parentElement?.closest(selector) ?? null
  }

  querySelectorAll(selector: string): FakeElement[] {
    return this.descendants().filter((element) => element.matches(selector))
  }

  querySelector(selector: string): FakeElement | null {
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

  addEventListener(type: string, listener: FakeListener) {
    const listeners = this.listeners.get(type) ?? []
    listeners.push(listener)
    this.listeners.set(type, listeners)
  }
}

class FakeAnchorElement extends FakeElement {}
class FakeUListElement extends FakeElement {}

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

const makeElement = (tagName: string, className = "") => {
  if (tagName.toLowerCase() === "a") return new FakeAnchorElement(tagName, className)
  if (tagName.toLowerCase() === "ul") return new FakeUListElement(tagName, className)
  return new FakeElement(tagName, className)
}

const installFakeBrowser = () => {
  const globals = globalThis as Record<string, unknown>
  const keys = [
    "Element",
    "HTMLAnchorElement",
    "HTMLElement",
    "HTMLUListElement",
    "MutationObserver",
    "document",
    "window"
  ]
  const previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
  FakeMutationObserver.instances = []
  Object.assign(globals, {
    Element: FakeElement,
    HTMLAnchorElement: FakeAnchorElement,
    HTMLElement: FakeElement,
    HTMLUListElement: FakeUListElement,
    MutationObserver: FakeMutationObserver,
    document: {
      createElement: makeElement,
      createTextNode: (value: string) => new FakeText(value)
    },
    window: { location: { pathname: "/current" } }
  })
  return {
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

const notify = (records: MutationRecord[]) => {
  const observer = FakeMutationObserver.instances[0]
  assert.ok(observer)
  observer.callback(records)
}

test("initializes added foldable content and replacement containers without a root sweep", () => {
  const browser = installFakeBrowser()
  try {
    const root = makeElement("main")
    const container = makeElement("div", "foldable-list-container")
    const topList = makeElement("ul")
    const host = makeElement("div")
    container.append(topList)
    root.append(container, host)
    const action = wikidotFoldableLists(root as unknown as HTMLElement)
    assert.equal(FakeMutationObserver.instances.length, 1)
    assert.equal(container.listeners.get("click")?.length, 1)

    const item = makeElement("li")
    const nested = makeElement("ul")
    const child = makeElement("li")
    const link = makeElement("a")
    link.href = "https://example.test/other"
    const control = makeElement("span", "creditButton")
    child.append(link)
    nested.append(child)
    item.append(new FakeText("Added"), nested, control)
    topList.append(item)
    notify([mutationRecord(topList, [item])])

    assert.equal(item.classList.contains("folded"), true)
    assert.equal(nested.style.display, "none")
    assert.equal(item.firstChild instanceof FakeAnchorElement, true)
    assert.equal(control.getAttribute("role"), "button")
    assert.equal(control.getAttribute("aria-label"), "Info")
    assert.equal(control.getAttribute("aria-expanded"), null)

    const replacement = makeElement("div", "foldable-list-container")
    const replacementList = makeElement("ul")
    const replacementItem = makeElement("li")
    const replacementNested = makeElement("ul")
    replacementItem.append(new FakeText("Replacement"), replacementNested)
    replacementList.append(replacementItem)
    replacement.append(replacementList)
    host.append(replacement)
    notify([mutationRecord(host, [replacement])])

    assert.equal(replacement.listeners.get("click")?.length, 1)
    assert.equal(replacementItem.classList.contains("folded"), true)
    assert.equal(replacementNested.style.display, "none")
    assert.equal(replacementItem.firstChild instanceof FakeAnchorElement, true)
    action.destroy()
    assert.equal(FakeMutationObserver.instances[0].disconnected, true)
  } finally {
    browser.restore()
  }
})

test("initializes credit dialogs and owner content that is added outside the control", () => {
  const browser = installFakeBrowser()
  try {
    const root = makeElement("main")
    const rateList = makeElement("ul", "creditRate")
    const owner = makeElement("li", "rateBox")
    const ownedList = makeElement("ul")
    const panelItem = makeElement("li")
    const panel = makeElement("div")
    panel.id = "credit-view"
    const modal = makeElement("div", "modalcontainer")
    const close = makeElement("div", "close-credits foldable-list-container")
    const opener = makeElement("div", "creditButton foldable-list-container")
    modal.append(close)
    panel.append(modal)
    panelItem.append(panel)
    ownedList.append(panelItem)
    owner.append(ownedList, opener)
    rateList.append(owner)
    root.append(rateList)

    wikidotFoldableLists(root as unknown as HTMLElement)
    assert.equal(owner.classList.contains("folded"), true)
    assert.equal(ownedList.style.display, "none")
    assert.equal(owner.firstChild instanceof FakeAnchorElement, true)
    assert.equal(panel.getAttribute("role"), "dialog")
    assert.equal(panel.getAttribute("aria-modal"), "true")
    assert.equal(panel.getAttribute("aria-hidden"), "true")
    assert.equal(opener.getAttribute("role"), "button")
    assert.equal(opener.getAttribute("aria-label"), "Info")
    assert.equal(opener.getAttribute("aria-expanded"), "false")
    assert.equal(close.getAttribute("aria-label"), "Close Info")

    const lateOwner = makeElement("li", "rateBox")
    const lateOpener = makeElement("div", "creditButton foldable-list-container")
    lateOwner.append(lateOpener)
    rateList.append(lateOwner)
    notify([mutationRecord(rateList, [lateOwner])])
    assert.equal(lateOwner.classList.contains("folded"), false)

    const lateList = makeElement("ul")
    const latePanelItem = makeElement("li")
    const latePanel = makeElement("div", "modalcontainer")
    latePanelItem.append(latePanel)
    lateList.append(latePanelItem)
    lateOwner.insertBefore(lateList, lateOpener)
    notify([mutationRecord(lateOwner, [lateList])])

    assert.equal(lateOwner.classList.contains("folded"), true)
    assert.equal(lateList.style.display, "none")
    assert.equal(latePanel.getAttribute("role"), "dialog")
    assert.equal(latePanel.getAttribute("aria-hidden"), "true")
    assert.equal(lateOpener.getAttribute("aria-expanded"), "false")
  } finally {
    browser.restore()
  }
})

test("incremental links unfold their initialized ancestors and incremental dialogs are configured", () => {
  const browser = installFakeBrowser()
  try {
    const root = makeElement("main")
    const owner = makeElement("li")
    const container = makeElement("div", "foldable-list-container")
    const topList = makeElement("ul")
    container.append(topList)
    owner.append(container)
    root.append(owner)
    wikidotFoldableLists(root as unknown as HTMLElement)

    const item = makeElement("li")
    const nested = makeElement("ul")
    const inner = makeElement("li")
    const link = makeElement("a")
    link.href = "https://example.test/current"
    inner.append(link)
    nested.append(inner)
    item.append(new FakeText("Current parent"), nested)
    topList.append(item)
    notify([mutationRecord(topList, [item])])

    assert.equal(item.classList.contains("unfolded"), true)
    assert.equal(item.classList.contains("folded"), false)
    assert.equal(nested.style.display, "")

    const holder = makeElement("div")
    const dialog = makeElement("div", "modalcontainer")
    const credit = makeElement("span", "creditButton")
    holder.append(dialog, credit)
    container.append(holder)
    notify([mutationRecord(container, [holder])])

    assert.equal(dialog.getAttribute("role"), "dialog")
    assert.equal(dialog.getAttribute("aria-hidden"), "true")
    assert.equal(credit.getAttribute("role"), "button")
    assert.equal(credit.getAttribute("aria-expanded"), "false")
  } finally {
    browser.restore()
  }
})

test("unrelated, text, detached, and removal mutations take only scoped reconcile paths", () => {
  const browser = installFakeBrowser()
  try {
    const root = makeElement("main")
    const container = makeElement("div", "foldable-list-container")
    const list = makeElement("ul")
    const item = makeElement("li")
    const nested = makeElement("ul")
    item.append(new FakeText("Item"), nested)
    list.append(item)
    container.append(list)
    root.append(container)
    wikidotFoldableLists(root as unknown as HTMLElement)
    const beforeListeners = container.listeners.get("click")?.length

    const unrelated = makeElement("div")
    root.append(unrelated)
    notify([mutationRecord(root, [unrelated])])
    assert.equal(container.listeners.get("click")?.length, beforeListeners)

    const targetless = makeElement("div")
    root.append(targetless)
    notify([mutationRecord({}, [targetless])])

    const text = new FakeText("late")
    item.append(text)
    notify([mutationRecord(item, [text])])

    const detached = makeElement("div", "foldable-list-container")
    notify([mutationRecord(root, [detached])])
    assert.equal(detached.listeners.get("click")?.length ?? 0, 0)

    item.remove()
    notify([mutationRecord(list, [], [item])])
    assert.equal(container.listeners.get("click")?.length, beforeListeners)

    const textTarget = new FakeText("target")
    container.append(textTarget)
    notify([mutationRecord(textTarget, [makeElement("span")])])
  } finally {
    browser.restore()
  }
})
