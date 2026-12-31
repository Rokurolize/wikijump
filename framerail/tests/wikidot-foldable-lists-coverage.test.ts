import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, test } from "node:test"

import { wikidotFoldableLists } from "../src/lib/wikidot/wikidot-foldable-lists.ts"

type Listener = (event: Event) => void
type FakeEvent = {
  target: FakeNode | null
  key?: string
  shiftKey: boolean
  defaultPrevented: boolean
  preventDefault: () => void
}

class FakeNode {
  parentElement: FakeElement | null = null
  nodeType: number

  constructor(nodeType: number) {
    this.nodeType = nodeType
  }
}

class FakeText extends FakeNode {
  data: string

  constructor(data: string) {
    super(3)
    this.data = data
  }
}

class FakeElement extends FakeNode {
  readonly childNodes: FakeNode[] = []
  readonly listeners = new Map<string, Set<Listener>>()
  readonly classes = new Set<string>()
  readonly attributes = new Map<string, string>()
  readonly style: Record<string, string> = {}
  tagName: string
  href = ""
  id = ""
  visibility = "visible"
  rects = 1

  constructor(tagName: string, className = "") {
    super(1)
    this.tagName = tagName.toUpperCase()
    this.className = className
  }

  get className() {
    return [...this.classes].join(" ")
  }

  set className(value: string) {
    this.classes.clear()
    for (const name of value.split(/\s+/u).filter(Boolean)) this.classes.add(name)
  }

  get classList() {
    return {
      add: (...names: string[]) => names.forEach((name) => this.classes.add(name)),
      contains: (name: string) => this.classes.has(name),
      replace: (oldName: string, newName: string) => {
        if (!this.classes.has(oldName)) return false
        this.classes.delete(oldName)
        this.classes.add(newName)
        return true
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

  append(...nodes: FakeNode[]) {
    for (const node of nodes) {
      node.parentElement?.removeChild(node)
      node.parentElement = this
      this.childNodes.push(node)
    }
  }

  insertBefore(node: FakeNode, reference: FakeNode | null) {
    node.parentElement?.removeChild(node)
    node.parentElement = this
    const index = reference ? this.childNodes.indexOf(reference) : -1
    if (index < 0) this.childNodes.push(node)
    else this.childNodes.splice(index, 0, node)
  }

  removeChild(node: FakeNode) {
    const index = this.childNodes.indexOf(node)
    if (index >= 0) this.childNodes.splice(index, 1)
    if (node.parentElement === this) node.parentElement = null
  }

  remove() {
    this.parentElement?.removeChild(this)
  }

  contains(node: FakeNode | null) {
    for (let current = node; current; current = current.parentElement) {
      if (current === this) return true
    }
    return false
  }

  private matchesSimple(selector: string) {
    for (const negative of selector.matchAll(/:not\(\[([^\]=]+)(?:="([^"]*)")?\]\)/gu)) {
      const value = this.attributes.get(negative[1])
      if (value !== undefined && (negative[2] === undefined || value === negative[2])) {
        return false
      }
    }
    const baseSelector = selector.replace(/:not\(\[[^\]]+\]\)/gu, "")
    const attribute = /\[([^\]=]+)(?:="([^"]*)")?\]/u.exec(baseSelector)
    if (attribute) {
      const value =
        attribute[1] === "href"
          ? this.href || undefined
          : this.attributes.get(attribute[1])
      if (value === undefined || (attribute[2] !== undefined && value !== attribute[2])) {
        return false
      }
    }
    const idMatch = /#([\w-]+)/u.exec(selector)
    if (idMatch && this.id !== idMatch[1]) return false
    const classes = [...selector.matchAll(/\.([\w-]+)/gu)].map((match) => match[1])
    if (classes.some((name) => !this.classes.has(name))) return false
    const tag = /^[a-z]*/iu.exec(selector)?.[0] ?? ""
    return !tag || this.tagName === tag.toUpperCase()
  }

  matches(selector: string) {
    return selector.split(",").some((part) => this.matchesSimple(part.trim()))
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    return this.parentElement?.closest(selector) ?? null
  }

  descendants(): FakeElement[] {
    return this.children.flatMap((child) => [child, ...child.descendants()])
  }

  querySelectorAll(selector: string) {
    return this.descendants().filter((element) => element.matches(selector))
  }

  querySelector(selector: string) {
    return this.querySelectorAll(selector)[0] ?? null
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, String(value))
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
  }

  addEventListener(type: string, listener: Listener, options?: AddEventListenerOptions) {
    const listeners = this.listeners.get(type) ?? new Set<Listener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
    options?.signal?.addEventListener(
      "abort",
      () => this.removeEventListener(type, listener),
      {
        once: true
      }
    )
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener)
  }

  dispatch(
    type: string,
    target: FakeNode | null = this,
    init: Partial<KeyboardEvent> = {}
  ) {
    const event = {
      ...init,
      target,
      key: init.key,
      shiftKey: init.shiftKey ?? false,
      defaultPrevented: false
    } as FakeEvent
    event.preventDefault = () => {
      event.defaultPrevented = true
    }
    for (const listener of [...(this.listeners.get(type) ?? [])]) {
      listener(event as unknown as Event)
    }
    return event
  }

  click() {
    this.dispatch("click")
  }

  focus() {
    fakeDocument.activeElement = this
  }

  getClientRects() {
    return this.rects > 0 ? [{}] : []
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

  observe() {}

  disconnect() {
    this.disconnected = true
  }
}

const makeElement = (tagName: string, className = "") => {
  if (tagName.toLowerCase() === "a") return new FakeAnchorElement(tagName, className)
  if (tagName.toLowerCase() === "ul") return new FakeUListElement(tagName, className)
  return new FakeElement(tagName, className)
}

const fakeDocument = {
  activeElement: null as FakeElement | null,
  createElement: makeElement,
  createTextNode: (value: string) => new FakeText(value)
}

const frames = new Map<number, FrameRequestCallback>()
let nextFrame = 1
const flushFrames = () => {
  for (const [id, callback] of [...frames]) {
    frames.delete(id)
    callback(id)
  }
}

const mutation = (
  target: unknown,
  addedNodes: unknown[] = [],
  removedNodes: unknown[] = []
) => ({ target, addedNodes, removedNodes }) as unknown as MutationRecord

const notify = (records: MutationRecord[]) => {
  const observer = FakeMutationObserver.instances[0]
  assert.ok(observer)
  observer.callback(records)
}

describe("wikidot foldable list uncovered behavior", () => {
  const globals = globalThis as Record<string, unknown>
  let previous: Record<string, unknown>

  beforeEach(() => {
    const keys = [
      "Element",
      "HTMLAnchorElement",
      "HTMLElement",
      "HTMLUListElement",
      "MutationObserver",
      "document",
      "window",
      "getComputedStyle",
      "requestAnimationFrame",
      "cancelAnimationFrame"
    ]
    previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
    FakeMutationObserver.instances = []
    fakeDocument.activeElement = null
    frames.clear()
    nextFrame = 1
    Object.assign(globals, {
      Element: FakeElement,
      HTMLAnchorElement: FakeAnchorElement,
      HTMLElement: FakeElement,
      HTMLUListElement: FakeUListElement,
      MutationObserver: FakeMutationObserver,
      document: fakeDocument,
      window: { location: { pathname: "/current" } },
      getComputedStyle: (element: FakeElement) => ({ visibility: element.visibility }),
      requestAnimationFrame: (callback: FrameRequestCallback) => {
        const id = nextFrame++
        frames.set(id, callback)
        return id
      },
      cancelAnimationFrame: (id: number) => frames.delete(id)
    })
  })

  afterEach(() => {
    Object.assign(globals, previous)
    frames.clear()
  })

  test("covers initialization, click transitions, focus scheduling, and keyboard traps", () => {
    const root = makeElement("main")
    const container = makeElement("div", "foldable-list-container")
    const list = makeElement("ul")
    const item = makeElement("li")
    const text = new FakeText("Item")
    const nested = makeElement("ul")
    const nestedItem = makeElement("li")
    const currentLink = makeElement("a")
    currentLink.href = "https://example.test/current"
    nestedItem.append(currentLink)
    nested.append(nestedItem)
    item.append(text, nested)
    list.append(item)
    container.append(list)
    root.append(container)

    const action = wikidotFoldableLists(root as unknown as HTMLElement)
    assert.equal(item.classList.contains("unfolded"), true)
    assert.equal(item.firstChild instanceof FakeAnchorElement, true)
    assert.equal(nested.style.display, "")

    const unrelated = makeElement("div")
    root.append(unrelated)
    const external = makeElement("a")
    external.href = "/elsewhere"
    item.append(external)
    const ignored = container.dispatch("click", external)
    assert.equal(ignored.defaultPrevented, false)
    container.dispatch("click", null)
    container.dispatch("click", makeElement("span"))
    const cancelProbe = makeElement("li")
    container.append(cancelProbe)
    container.dispatch("click", cancelProbe)

    const plain = makeElement("span")
    item.append(plain)
    container.dispatch("click", plain)
    assert.equal(item.classList.contains("folded"), true)
    assert.equal(nested.style.display, "none")
    const textTarget = new FakeText("text target")
    item.append(textTarget)
    container.dispatch("click", textTarget)
    assert.equal(item.classList.contains("unfolded"), true)

    const owner = makeElement("li", "folded")
    const ownerList = makeElement("ul")
    const panel = makeElement("div")
    panel.id = "credit-view"
    const modal = makeElement("div", "modalcontainer")
    const close = makeElement("button", "close-credits")
    const opener = makeElement("button", "creditButton")
    const hidden = makeElement("button", "close-credits")
    hidden.visibility = "hidden"
    modal.append(close)
    panel.append(modal)
    ownerList.append(panel)
    const ownerContainer = makeElement("div", "foldable-list-container")
    ownerContainer.append(opener)
    owner.append(ownerList, ownerContainer)
    container.append(owner)
    notify([mutation(container, [owner])])
    assert.equal(ownerList.style.display, "none")
    assert.equal(panel.getAttribute("aria-hidden"), "true")

    ownerContainer.dispatch("click", opener)
    assert.equal(owner.classList.contains("unfolded"), true)
    flushFrames()
    assert.equal(fakeDocument.activeElement, close)
    assert.equal(opener.getAttribute("aria-expanded"), "true")
    owner.dispatch("transitionend")

    owner.append(hidden)
    close.visibility = "hidden"
    owner.classList.replace("unfolded", "folded")
    ownerContainer.dispatch("click", opener)
    flushFrames()
    assert.equal(fakeDocument.activeElement, close)
    close.visibility = "visible"
    owner.dispatch("animationend")

    const modalFocus = makeElement("button")
    modal.append(modalFocus)
    modalFocus.focus()
    owner.classList.replace("unfolded", "folded")
    ownerContainer.dispatch("click", opener)
    flushFrames()
    assert.equal(fakeDocument.activeElement, modalFocus)

    const closeEvent = ownerContainer.dispatch("click", close)
    assert.equal(closeEvent.defaultPrevented, true)
    assert.equal(owner.classList.contains("folded"), true)
    assert.equal(fakeDocument.activeElement, opener)

    const noClose = makeElement("li", "folded")
    noClose.append(makeElement("ul"))
    ownerContainer.append(noClose)
    notify([mutation(ownerContainer, [noClose])])
    ownerContainer.dispatch("click", noClose)
    flushFrames()

    const keyControl = makeElement("div", "creditButton")
    owner.append(keyControl)
    const enter = root.dispatch("keydown", keyControl, { key: "Enter" })
    assert.equal(enter.defaultPrevented, true)
    const space = root.dispatch("keydown", keyControl, { key: " " })
    assert.equal(space.defaultPrevented, true)
    const otherKey = root.dispatch("keydown", keyControl, { key: "x" })
    assert.equal(otherKey.defaultPrevented, false)

    const noDialog = root.dispatch("keydown", makeElement("button"), { key: "Escape" })
    assert.equal(noDialog.defaultPrevented, false)
    const textKey = root.dispatch("keydown", new FakeText("key target"), {
      key: "Escape"
    })
    assert.equal(textKey.defaultPrevented, false)

    const dialog = makeElement("div", "modalcontainer")
    const dialogOwner = makeElement("li", "unfolded")
    const dialogList = makeElement("ul")
    const dialogClose = makeElement("button", "close-credits")
    const dialogTarget = makeElement("span")
    dialog.append(dialogClose)
    dialog.append(dialogTarget)
    dialogOwner.append(dialogList, dialog)
    root.append(dialogOwner)
    const escape = root.dispatch("keydown", dialogClose, { key: "Escape" })
    assert.equal(escape.defaultPrevented, true)
    assert.equal(dialogOwner.classList.contains("folded"), true)

    dialogOwner.classList.replace("folded", "unfolded")
    dialogClose.setAttribute("disabled", "")
    dialogClose.removeAttribute("tabindex")
    assert.equal(dialogClose.matches("button:not([disabled])"), false)
    assert.equal(
      dialog.querySelectorAll(
        'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
      ).length,
      0
    )
    assert.equal(dialogOwner.matches("li.folded, li.unfolded"), true)
    assert.equal(root.listeners.get("keydown")?.size, 1)
    const tabNoFocus = root.dispatch("keydown", dialogTarget, { key: "Tab" })
    assert.equal(tabNoFocus.defaultPrevented, true)
    dialogClose.removeAttribute("disabled")
    dialogClose.setAttribute("tabindex", "0")
    dialogClose.focus()
    const tabForward = root.dispatch("keydown", dialogClose, { key: "Tab" })
    assert.equal(tabForward.defaultPrevented, true)
    const tabBackward = root.dispatch("keydown", dialogClose, {
      key: "Tab",
      shiftKey: true
    })
    assert.equal(tabBackward.defaultPrevented, true)
    root.focus()
    const tabOutside = root.dispatch("keydown", dialogClose, {
      key: "Tab",
      shiftKey: true
    })
    assert.equal(tabOutside.defaultPrevented, true)

    const ownerOpener = makeElement("button", "creditButton")
    dialogOwner.append(ownerOpener)
    dialogOwner.classList.replace("unfolded", "folded")
    root.dispatch("keydown", dialogClose, { key: "Escape" })

    const bareModal = makeElement("div", "modalcontainer")
    const bareTarget = makeElement("span")
    bareModal.append(bareTarget)
    root.append(bareModal)
    const noOwner = root.dispatch("keydown", bareTarget, { key: "Escape" })
    assert.equal(noOwner.defaultPrevented, false)
    const nonTab = root.dispatch("keydown", dialogClose, { key: "x" })
    assert.equal(nonTab.defaultPrevented, false)

    ownerContainer.dispatch("click", opener)
    action.destroy()
    assert.equal(FakeMutationObserver.instances[0].disconnected, true)
  })

  test("covers incremental mutations, authored controls, and no-op branches", () => {
    const root = makeElement("main")
    const container = makeElement("div", "foldable-list-container")
    const list = makeElement("ul")
    const item = makeElement("li", "unfolded")
    const existingAnchor = makeElement("a")
    existingAnchor.href = "#"
    item.append(existingAnchor, makeElement("ul"))
    list.append(item)
    container.append(list)
    root.append(container)
    const action = wikidotFoldableLists(root as unknown as HTMLElement)

    notify([mutation(root, [new FakeText("added")])])
    notify([mutation({}, [new FakeText("targetless")])])
    notify([mutation(makeElement("div"), [makeElement("span")])])
    const orphanHost = makeElement("div")
    root.append(orphanHost)
    notify([mutation({}, [orphanHost])])

    const addedHost = makeElement("div")
    container.append(addedHost)
    const added = makeElement("div")
    const addedList = makeElement("ul")
    const addedItem = makeElement("li")
    addedItem.append(new FakeText("late"), makeElement("ul"))
    addedList.append(addedItem)
    const addedDialog = makeElement("div", "modalcontainer")
    const addedControl = makeElement("div", "fader")
    const addedCredit = makeElement("div", "creditButton")
    const addedLink = makeElement("a")
    addedLink.href = "https://example.test/current"
    added.append(addedList, addedDialog, addedControl, addedCredit, addedLink)
    addedHost.append(added)
    notify([mutation(addedHost, [added])])
    assert.equal(addedItem.classList.contains("folded"), true)
    assert.equal(addedControl.getAttribute("aria-label"), "Close Info")
    assert.equal(addedDialog.getAttribute("role"), null)

    const owner = makeElement("li", "folded")
    const ownerContainer = makeElement("div", "foldable-list-container")
    const ownerDialog = makeElement("div", "modalcontainer")
    const ownerClose = makeElement("div", "close-credits")
    ownerDialog.append(ownerClose)
    ownerContainer.append(ownerDialog)
    owner.append(ownerContainer)
    root.append(owner)
    const late = makeElement("div")
    const lateModal = makeElement("div", "modalcontainer")
    const lateButton = makeElement("div", "creditButton")
    const lateAnchor = makeElement("a")
    lateAnchor.href = "https://example.test/current"
    late.append(lateModal, lateButton, lateAnchor)
    ownerContainer.append(late)
    notify([mutation(ownerContainer, [late])])
    assert.equal(lateButton.getAttribute("aria-label"), "Info")
    assert.equal(ownerDialog.getAttribute("aria-hidden"), "true")
    notify([mutation(owner, [new FakeText("owner mutation")])])

    const rootContainer = makeElement("div", "foldable-list-container")
    const rootControl = makeElement("div", "creditButton foldable-list-container")
    root.append(rootContainer, rootControl)
    notify([mutation(root, [rootContainer, rootControl])])
    assert.equal(rootControl.getAttribute("role"), "button")

    const detachedContainer = makeElement("div", "foldable-list-container")
    notify([mutation(root, [detachedContainer])])
    assert.equal(detachedContainer.listeners.get("click")?.size ?? 0, 0)

    item.remove()
    notify([mutation(list, [], [item])])
    notify([mutation(root, [], [makeElement("span")])])
    action.destroy()
  })

  test("covers invalid foldable ancestors and empty dialog focus cleanup", () => {
    const root = makeElement("main")
    const outside = makeElement("ul")
    root.append(outside)
    const container = makeElement("div", "foldable-list-container")
    const invalidList = makeElement("ul")
    container.append(invalidList)
    root.append(container)
    const action = wikidotFoldableLists(root as unknown as HTMLElement)
    assert.equal(invalidList.style.display, undefined)

    const owner = makeElement("li", "folded")
    const ownerList = makeElement("ul")
    const modal = makeElement("div", "modalcontainer")
    const close = makeElement("button", "close-credits")
    modal.append(close)
    ownerList.append(modal)
    owner.append(ownerList)
    container.append(owner)
    notify([mutation(container, [owner])])
    container.dispatch("click", owner)
    owner.remove()
    flushFrames()
    owner.dispatch("transitionend")
    action.destroy()
  })
})
