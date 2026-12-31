import assert from "node:assert/strict"
import { afterEach, describe, test } from "node:test"

import {
  buildUserTooltipLinks,
  extractUserSlugFromHref,
  extractUserWidgetTarget,
  installUserInfoTooltips,
  positionFloatingCard
} from "../src/lib/user-info-tooltip.ts"

type Listener = (event: FakeEvent) => void

type AttributeMap = Map<string, string>

class FakeNode {
  parentNode: FakeNode | null = null
  childNodes: FakeNode[] = []
  readonly ownerDocument: FakeDocument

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
    let current = this.parentNode
    while (current?.parentNode) current = current.parentNode
    return current instanceof FakeDocument
  }

  contains(node: FakeNode | null): boolean {
    if (!node) return false
    if (node === this) return true
    let current = node.parentNode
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

class FakeEvent {
  type = ""
  target: FakeNode | null = null
  relatedTarget: FakeNode | null = null
  pointerType = ""
  key = ""
}

class FakeElement extends FakeNode {
  readonly tagName: string
  readonly attributes: AttributeMap = new Map()
  readonly classList = new FakeClassList(this)
  readonly style: Record<string, string> = {}
  readonly listeners = new Map<string, Listener[]>()
  hidden = false
  textContent = ""
  alt = ""
  width = 0
  height = 0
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

  get src(): string {
    return this.attributes.get("src") ?? ""
  }

  set src(value: string) {
    this.attributes.set("src", value)
  }

  get href(): string {
    return this.attributes.get("href") ?? ""
  }

  set href(value: string) {
    this.attributes.set("href", value)
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value)
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null
  }

  addEventListener(type: string, listener: Listener): void {
    const listeners = this.listeners.get(type) ?? []
    listeners.push(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, event: Partial<FakeEvent> = {}): void {
    const dispatched = Object.assign(new FakeEvent(), event, { type })
    if (!dispatched.target) dispatched.target = this
    for (const listener of this.listeners.get(type) ?? []) listener(dispatched)
  }

  getBoundingClientRect(): typeof this.rect {
    return this.rect
  }

  matches(selector: string): boolean {
    const classMatch = /^\.([\w-]+)$/u.exec(selector)
    if (classMatch) return this.classList.contains(classMatch[1])
    const attrMatch = /^(\w+)\[([^\]]+)\]$/u.exec(selector)
    if (attrMatch) {
      return (
        this.tagName.toLowerCase() === attrMatch[1].toLowerCase() &&
        this.attributes.has(attrMatch[2])
      )
    }
    return this.tagName.toLowerCase() === selector.toLowerCase()
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    let current = this.parentNode
    while (current) {
      if (current instanceof FakeElement && current.matches(selector)) return current
      current = current.parentNode
    }
    return null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const result: T[] = []
    const visit = (node: FakeNode) => {
      for (const child of node.childNodes) {
        if (child instanceof FakeElement && child.matches(selector)) {
          result.push(child as T)
        }
        visit(child)
      }
    }
    visit(this)
    return result
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
  }
}

class FakeWindow {
  innerWidth = 800
  innerHeight = 600
  scrollX = 0
  scrollY = 0
  readonly location = { href: "https://example.test/" }
}

class FakeDocument extends FakeNode {
  readonly defaultView: FakeWindow | null
  readonly body: FakeElement | null
  readonly listeners = new Map<string, Listener[]>()

  constructor(withDom = true) {
    super(undefined as unknown as FakeDocument)
    this.defaultView = withDom ? new FakeWindow() : null
    this.body = withDom ? new FakeElement(this, "body") : null
    if (this.body) this.appendChild(this.body)
  }

  createElement(tagName: string): FakeElement {
    return new FakeElement(this, tagName)
  }

  addEventListener(type: string, listener: Listener): void {
    const listeners = this.listeners.get(type) ?? []
    listeners.push(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, event: Partial<FakeEvent> = {}): void {
    const dispatched = Object.assign(new FakeEvent(), event, { type })
    for (const listener of this.listeners.get(type) ?? []) listener(dispatched)
  }
}

const globalDescriptors = new Map<string, PropertyDescriptor | undefined>()

const installDomGlobals = (): void => {
  for (const [name, value] of Object.entries({
    Document: FakeDocument,
    Element: FakeElement,
    Node: FakeNode
  })) {
    if (!globalDescriptors.has(name)) {
      globalDescriptors.set(name, Object.getOwnPropertyDescriptor(globalThis, name))
    }
    Object.defineProperty(globalThis, name, { configurable: true, value })
  }
}

const restoreDomGlobals = (): void => {
  for (const [name, descriptor] of globalDescriptors) {
    if (descriptor) Object.defineProperty(globalThis, name, descriptor)
    else Reflect.deleteProperty(globalThis, name)
  }
  globalDescriptors.clear()
}

const wait = (milliseconds: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, milliseconds))

const asElement = (element: FakeElement): Element => element as unknown as Element
const asDocument = (document: FakeDocument): Document => document as unknown as Document
const asHTMLElement = (element: FakeElement): HTMLElement =>
  element as unknown as HTMLElement

const makeWidget = (
  document: FakeDocument,
  options: {
    slug?: string
    href?: string
    name?: string
    avatar?: string
    deleted?: boolean
    nested?: boolean
  } = {}
) => {
  const widget = document.createElement("span")
  widget.className = options.deleted ? "printuser deleted" : "printuser"
  if (options.slug !== undefined) widget.setAttribute("data-user-slug", options.slug)
  const link = document.createElement("a")
  if (options.href !== undefined || options.slug !== undefined) {
    link.setAttribute("href", options.href ?? `/user:info/${options.slug}`)
  }
  if (options.name !== undefined) link.textContent = options.name
  widget.appendChild(link)
  if (options.avatar !== undefined) {
    const image = document.createElement("img")
    image.setAttribute("src", options.avatar)
    widget.appendChild(image)
  }
  if (options.nested) {
    const child = document.createElement("span")
    child.textContent = "child"
    link.appendChild(child)
  }
  document.body?.appendChild(widget)
  return { widget, link }
}

describe("user-info-tooltip coverage", () => {
  afterEach(() => restoreDomGlobals())

  test("extracts user slugs from supported and malformed hrefs", () => {
    assert.equal(extractUserSlugFromHref(undefined), null)
    assert.equal(extractUserSlugFromHref(""), null)
    assert.equal(extractUserSlugFromHref("   "), null)
    assert.equal(extractUserSlugFromHref("jane-doe"), null)
    assert.equal(
      extractUserSlugFromHref("https://www.wikidot.com/user:info/dr-bright"),
      "dr-bright"
    )
    assert.equal(extractUserSlugFromHref("/-/user/jane%20doe?x=1#top"), "jane doe")
    assert.equal(extractUserSlugFromHref("/user:info/%20"), null)
    assert.equal(extractUserSlugFromHref("/user:info/%E0%A4%A"), "%E0%A4%A")
    assert.equal(extractUserSlugFromHref("/user:info/jane-doe/extra"), "jane-doe")
    assert.equal(extractUserSlugFromHref("/scp-173"), null)
    assert.equal(extractUserSlugFromHref("http://[invalid"), null)
  })

  test("extracts widget targets through data, links, text, and avatar branches", () => {
    installDomGlobals()
    const document = new FakeDocument()
    assert.equal(extractUserWidgetTarget(null), null)
    const outside = document.createElement("div")
    assert.equal(extractUserWidgetTarget(asElement(outside)), null)

    const deleted = makeWidget(document, { deleted: true, slug: "deleted" })
    assert.equal(extractUserWidgetTarget(asElement(deleted.link)), null)

    const dataWidget = makeWidget(document, {
      slug: " jane doe ",
      name: " Jane Doe ",
      avatar: " /avatar.png "
    })
    assert.deepEqual(extractUserWidgetTarget(asElement(dataWidget.link)), {
      slug: "jane doe",
      displayName: "Jane Doe",
      profileHref: "/-/user/jane%20doe",
      avatarSrc: "/avatar.png"
    })

    const hrefWidget = makeWidget(document, { href: "/user:info/bright", name: "Bright" })
    assert.equal(extractUserWidgetTarget(asElement(hrefWidget.link))?.slug, "bright")

    const blankWidget = makeWidget(document, { href: "/scp-173", name: "No slug" })
    assert.equal(extractUserWidgetTarget(asElement(blankWidget.link)), null)
  })

  test("uses fallback links and widget text when building a target", () => {
    installDomGlobals()
    const document = new FakeDocument()
    const widget = document.createElement("span")
    widget.className = "printuser"
    widget.setAttribute("data-user-slug", "fallback")
    const blankLink = document.createElement("a")
    blankLink.setAttribute("href", "/ignored")
    widget.appendChild(blankLink)
    widget.textContent = " Widget text "
    document.body?.appendChild(widget)
    assert.deepEqual(extractUserWidgetTarget(asElement(blankLink)), {
      slug: "fallback",
      displayName: "Widget text",
      profileHref: "/-/user/fallback",
      avatarSrc: null
    })

    const noText = document.createElement("span")
    noText.className = "printuser"
    noText.setAttribute("data-user-slug", "slug")
    const noTextLink = document.createElement("a")
    noTextLink.setAttribute("href", "/ignored")
    noText.appendChild(noTextLink)
    document.body?.appendChild(noText)
    assert.equal(extractUserWidgetTarget(asElement(noTextLink))?.displayName, "slug")

    const noLinks = document.createElement("span")
    noLinks.className = "printuser"
    noLinks.setAttribute("data-user-slug", "linkless")
    document.body?.appendChild(noLinks)
    assert.equal(extractUserWidgetTarget(asElement(noLinks))?.displayName, "linkless")
  })

  test("builds encoded quick links and positions cards in every direction", () => {
    assert.deepEqual(
      buildUserTooltipLinks({
        slug: "jane doe/ops",
        displayName: "Jane",
        profileHref: "/-/user/jane%20doe%2Fops",
        avatarSrc: null
      }).map((link) => [link.kind, link.label, link.href]),
      [
        ["profile", "Profile", "/-/user/jane%20doe%2Fops"],
        ["message", "Private message", "/-/messages/compose?to=jane%20doe%2Fops"],
        ["contacts", "Contacts", "/-/contacts"],
        ["block", "Block / manage", "/-/messages#site-blocks"]
      ]
    )

    assert.deepEqual(
      positionFloatingCard(
        { left: 300, top: 20, bottom: 50, width: 100 },
        { width: 100, height: 100 },
        { width: 800, height: 600, scrollX: 5, scrollY: 7 }
      ),
      { left: 305, top: 65 }
    )
    assert.deepEqual(
      positionFloatingCard(
        { left: 20, top: 500, bottom: 520, width: 80 },
        { width: 240, height: 120 },
        { width: 400, height: 600, scrollX: 0, scrollY: 0 }
      ),
      { left: 12, top: 372 }
    )
    assert.deepEqual(
      positionFloatingCard(
        { left: 390, top: 5, bottom: 15, width: 20 },
        { width: 100, height: 800 },
        { width: 400, height: 600, scrollX: 2, scrollY: 3 }
      ),
      { left: 290, top: 26 }
    )
    assert.deepEqual(
      positionFloatingCard(
        { left: -20, top: 100, bottom: 110, width: 20 },
        { width: 100, height: 100 },
        { width: 50, height: 600, scrollX: 0, scrollY: 0 }
      ),
      { left: 12, top: 118 }
    )
  })

  test("returns a no-op installer when document context is unavailable", () => {
    installDomGlobals()
    const noContext = installUserInfoTooltips({ ownerDocument: undefined } as never)
    assert.doesNotThrow(() => noContext())

    const noDom = new FakeDocument(false)
    const noDomInstaller = installUserInfoTooltips(asDocument(noDom))
    assert.doesNotThrow(() => noDomInstaller())

    const validDocument = new FakeDocument()
    const validInstaller = installUserInfoTooltips(
      asHTMLElement(validDocument.body as FakeElement)
    )
    validInstaller()
  })

  test("cancels pending show and hide timers from every hover guard", async () => {
    installDomGlobals()
    const document = new FakeDocument()
    const root = document.body as FakeElement
    const { widget, link } = makeWidget(document, { slug: "timers", name: "Timers" })
    const invalid = makeWidget(document, { href: "/scp-173", name: "Invalid" })
    const uninstall = installUserInfoTooltips(asHTMLElement(root), {
      showDelayMs: 20,
      hideDelayMs: 20
    })

    root.dispatch("focusout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    root.dispatch("focusin", { target: {} as FakeNode })
    root.dispatch("pointerover", { target: {} as FakeNode })
    root.dispatch("pointerover", { target: invalid.link })
    root.dispatch("pointerout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    root.dispatch("pointerover", { target: link })
    document.dispatch("keydown", { key: "Escape" })
    root.dispatch("pointerover", { target: link })
    root.dispatch("pointerout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    root.dispatch("pointerover", { target: link })
    root.dispatch("pointerover", { target: link })
    await wait(25)

    const card = document.body?.querySelector(".wj-user-tooltip") as FakeElement
    assert.equal(card.hidden, false)

    root.dispatch("pointerout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    root.dispatch("pointerout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    card.dispatch("pointerenter")
    root.dispatch("pointerout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    card.dispatch("focusin")
    root.dispatch("pointerout", {
      target: link,
      relatedTarget: document.createElement("div")
    })
    card.dispatch("focusout", { relatedTarget: document.createElement("div") })
    await wait(25)
    assert.equal(card.hidden, true)

    assert.equal(widget.isConnected, true)
    uninstall()
  })

  test("handles pointer, focus, keyboard, timers, rendering, and cleanup", async () => {
    installDomGlobals()
    const document = new FakeDocument()
    const window = document.defaultView as FakeWindow
    window.innerWidth = 500
    window.innerHeight = 400
    window.scrollX = 10
    window.scrollY = 20
    const root = document.body as FakeElement
    const first = makeWidget(document, {
      slug: "first",
      name: "First",
      avatar: "/first.png"
    })
    const second = makeWidget(document, { href: "/-/user/second", name: "Second" })
    first.widget.rect = { left: 40, top: 40, bottom: 80, width: 100, height: 40 }
    second.widget.rect = { left: 300, top: 350, bottom: 390, width: 100, height: 40 }

    const uninstall = installUserInfoTooltips(asHTMLElement(root), {
      showDelayMs: 0,
      hideDelayMs: 0
    })
    const noPointer = new FakeEvent()
    noPointer.target = first.link
    root.dispatch("pointerover", noPointer)
    await wait(1)
    const card = document.body?.querySelector(".wj-user-tooltip") as FakeElement
    assert.ok(card)
    assert.equal(card.hidden, false)
    assert.equal(card.getAttribute("role"), "tooltip")
    assert.equal(card.querySelector("img")?.getAttribute("src"), "/first.png")
    assert.equal(card.querySelector(".wj-user-tooltip-name")?.textContent, "First")
    assert.equal(card.querySelectorAll("a[href]").length, 4)
    assert.equal(card.style.left, "50px")
    assert.equal(card.style.top, "108px")

    root.dispatch("pointerover", { target: first.link, pointerType: "touch" })
    root.dispatch("pointerover", { target: document.createElement("div") })
    root.dispatch("pointerover", {
      target: document.createElement("div"),
      pointerType: "mouse"
    })
    root.dispatch("pointerout", { target: document.createElement("div") })
    root.dispatch("pointerout", { target: first.link, relatedTarget: first.widget })
    root.dispatch("pointerout", { target: first.link, relatedTarget: card })
    root.dispatch("pointerout", { target: second.link })

    card.dispatch("pointerenter")
    card.dispatch("focusin")
    card.dispatch("focusout", { relatedTarget: card })
    card.dispatch("focusout", { relatedTarget: first.widget })
    card.dispatch("focusout", { relatedTarget: second.widget })
    await wait(1)
    assert.equal(card.hidden, true)
    assert.equal(card.childNodes.length, 0)

    root.dispatch("focusin", { target: first.link })
    assert.equal(card.hidden, false)
    card.rect.width = 0
    card.rect.height = 0
    root.dispatch("focusin", { target: first.link })
    root.dispatch("focusin", { target: document.createElement("div") })
    root.dispatch("focusout", { target: first.link, relatedTarget: card })
    root.dispatch("focusout", { target: first.link, relatedTarget: first.widget })
    root.dispatch("focusout", { target: first.link, relatedTarget: second.widget })
    await wait(1)

    document.dispatch("keydown", { key: "Enter" })
    root.dispatch("focusin", { target: second.link })
    assert.equal(card.hidden, false)
    document.dispatch("keydown", { key: "Escape" })
    assert.equal(card.hidden, true)

    root.dispatch("pointerover", { target: second.link })
    const detached = second.widget
    detached.remove()
    await wait(1)
    assert.equal(card.hidden, true)

    root.dispatch("pointerover", { target: first.link })
    root.dispatch("pointerout", { target: first.link, relatedTarget: second.link })
    await wait(1)
    card.dispatch("pointerleave")
    await wait(1)
    uninstall()
    assert.equal(document.body?.querySelector(".wj-user-tooltip"), null)
    assert.doesNotThrow(() => uninstall())
  })
})
