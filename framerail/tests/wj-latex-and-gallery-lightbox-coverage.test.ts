import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, test } from "node:test"

import {
  galleryViewerEnabled,
  wikidotGalleryLightbox
} from "../src/lib/wikidot/wikidot-gallery-lightbox.ts"

type EventListener = (event: FakeEvent) => void

class FakeEvent {
  type = ""
  target: FakeNode | null = null
  key = ""
  defaultPrevented = false
  propagationStopped = false

  preventDefault() {
    this.defaultPrevented = true
  }

  stopPropagation() {
    this.propagationStopped = true
  }
}

class FakeNode {
  parentNode: FakeNode | null = null
  readonly childNodes: FakeNode[] = []
  ownerDocument: FakeDocument | undefined

  constructor(ownerDocument?: FakeDocument) {
    this.ownerDocument = ownerDocument
  }

  append(...nodes: FakeNode[]) {
    for (const node of nodes) {
      node.parentNode?.removeChild(node)
      node.parentNode = this
      node.ownerDocument = this.ownerDocument
      this.childNodes.push(node)
    }
  }

  appendChild<T extends FakeNode>(node: T): T {
    this.append(node)
    return node
  }

  replaceChildren(...nodes: FakeNode[]) {
    for (const child of this.childNodes) child.parentNode = null
    this.childNodes.length = 0
    this.append(...nodes)
  }

  removeChild<T extends FakeNode>(node: T): T {
    const index = this.childNodes.indexOf(node)
    if (index >= 0) this.childNodes.splice(index, 1)
    if (node.parentNode === this) node.parentNode = null
    return node
  }

  remove() {
    this.parentNode?.removeChild(this)
  }

  contains(node: FakeNode | null): boolean {
    if (!node) return false
    if (node === this) return true
    return node.parentNode ? this.contains(node.parentNode) : false
  }

  get isConnected(): boolean {
    let current = this.parentNode
    while (current?.parentNode) current = current.parentNode
    return current instanceof FakeDocument
  }
}

class FakeElement extends FakeNode {
  readonly tagName: string
  readonly attributes = new Map<string, string>()
  readonly listeners = new Map<string, EventListener[]>()
  readonly style: Record<string, string> = {}
  hidden = false
  textContent: string | null = ""
  width = 0
  height = 0
  naturalWidth = 0
  naturalHeight = 0
  alt = ""
  title = ""

  constructor(ownerDocument?: FakeDocument, tagName = "div") {
    super(ownerDocument)
    this.tagName = tagName.toUpperCase()
  }

  get id() {
    return this.attributes.get("id") ?? ""
  }

  set id(value: string) {
    this.attributes.set("id", value)
  }

  get className() {
    return this.attributes.get("class") ?? ""
  }

  set className(value: string) {
    this.attributes.set("class", value)
  }

  get classList() {
    return {
      add: (...names: string[]) => {
        const classes = new Set(this.className.split(/\s+/u).filter(Boolean))
        for (const name of names) classes.add(name)
        this.className = [...classes].join(" ")
      },
      toggle: (name: string, force?: boolean) => {
        const classes = new Set(this.className.split(/\s+/u).filter(Boolean))
        const enabled = force ?? !classes.has(name)
        if (enabled) classes.add(name)
        else classes.delete(name)
        this.className = [...classes].join(" ")
        return enabled
      },
      contains: (name: string) => this.className.split(/\s+/u).includes(name)
    }
  }

  get dataset(): Record<string, string | undefined> {
    const data: Record<string, string | undefined> = {}
    for (const [name, value] of this.attributes) {
      if (!name.startsWith("data-")) continue
      const key = name
        .slice(5)
        .split("-")
        .map((part, index) =>
          index === 0 ? part : part[0].toUpperCase() + part.slice(1)
        )
        .join("")
      data[key] = value
    }
    return data
  }

  get href() {
    return this.attributes.get("href") ?? ""
  }

  set href(value: string) {
    this.attributes.set("href", value)
  }

  get src() {
    return this.attributes.get("src") ?? ""
  }

  set src(value: string) {
    this.attributes.set("src", value)
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, String(value))
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  hasAttribute(name: string) {
    return this.attributes.has(name)
  }

  addEventListener(type: string, listener: EventListener) {
    const listeners = this.listeners.get(type) ?? []
    listeners.push(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: EventListener) {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, init: Partial<FakeEvent> = {}) {
    const event = Object.assign(new FakeEvent(), init, { type })
    if (!event.target) event.target = this
    for (const listener of [...(this.listeners.get(type) ?? [])]) listener(event)
    return event
  }

  matches(selector: string): boolean {
    const tag = /^(?:([\w-]+))?/u.exec(selector)?.[1]
    if (tag && this.tagName.toLowerCase() !== tag.toLowerCase()) return false
    const id = /#([\w-]+)/u.exec(selector)?.[1]
    if (id && this.id !== id) return false
    const classes = [...selector.matchAll(/\.([\w-]+)/gu)].map((match) => match[1])
    const ownClasses = new Set(this.className.split(/\s+/u).filter(Boolean))
    return classes.every((name) => ownClasses.has(name))
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    return this.parentNode instanceof FakeElement
      ? this.parentNode.closest(selector)
      : null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const found: T[] = []
    const visit = (node: FakeNode) => {
      for (const child of node.childNodes) {
        if (child instanceof FakeElement && child.matches(selector)) {
          found.push(child as T)
        }
        visit(child)
      }
    }
    visit(this)
    return found
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
  }
}

class FakeAnchorElement extends FakeElement {
  constructor(ownerDocument?: FakeDocument) {
    super(ownerDocument, "a")
  }
}

class FakeImageElement extends FakeElement {
  constructor(ownerDocument?: FakeDocument) {
    super(ownerDocument, "img")
  }
}

class FakeDocument extends FakeNode {
  readonly listeners = new Map<string, EventListener[]>()
  readonly body: FakeElement
  readonly documentElement: FakeElement
  readonly defaultView: FakeWindow | null

  constructor(withWindow = true) {
    super()
    this.ownerDocument = this
    this.defaultView = withWindow ? new FakeWindow() : null
    this.body = new FakeElement(this, "body")
    this.documentElement = new FakeElement(this, "html")
    this.documentElement.appendChild(this.body)
    this.appendChild(this.documentElement)
  }

  createElement(tagName: string): FakeElement {
    const normalized = tagName.toLowerCase()
    if (normalized === "a") return new FakeAnchorElement(this)
    if (normalized === "img") return new FakeImageElement(this)
    return new FakeElement(this, normalized)
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    return this.documentElement.querySelectorAll<T>(selector)
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
  }

  addEventListener(type: string, listener: EventListener) {
    const listeners = this.listeners.get(type) ?? []
    listeners.push(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: EventListener) {
    this.listeners.set(
      type,
      (this.listeners.get(type) ?? []).filter((candidate) => candidate !== listener)
    )
  }

  dispatch(type: string, init: Partial<FakeEvent> = {}) {
    const event = Object.assign(new FakeEvent(), init, { type })
    for (const listener of [...(this.listeners.get(type) ?? [])]) listener(event)
    return event
  }
}

class FakeImage extends FakeImageElement {
  static instances: FakeImage[] = []

  constructor(document: FakeDocument) {
    super(document)
    FakeImage.instances.push(this)
  }

  emitLoad() {
    this.dispatch("load")
  }
}

class FakeWindow {
  scrollY = 15
  Image = FakeImage
}

class FakeCustomElements {
  readonly definitions = new Map<string, CustomElementConstructor>()

  get(name: string) {
    return this.definitions.get(name)
  }

  define(name: string, constructor: CustomElementConstructor) {
    this.definitions.set(name, constructor)
  }

  upgrade() {}
}

const originalGlobals = new Map<string, PropertyDescriptor | undefined>()

const installGlobals = () => {
  const values: Record<string, unknown> = {
    Element: FakeElement,
    HTMLElement: FakeElement,
    HTMLAnchorElement: FakeAnchorElement,
    customElements: new FakeCustomElements(),
    document: new FakeDocument()
  }
  for (const [name, value] of Object.entries(values)) {
    if (!originalGlobals.has(name)) {
      originalGlobals.set(name, Object.getOwnPropertyDescriptor(globalThis, name))
    }
    Object.defineProperty(globalThis, name, { configurable: true, value })
  }
  FakeImage.instances = []
}

const restoreGlobals = () => {
  for (const [name, descriptor] of originalGlobals) {
    if (descriptor) Object.defineProperty(globalThis, name, descriptor)
    else Reflect.deleteProperty(globalThis, name)
  }
  originalGlobals.clear()
}

const asHTMLElement = (element: FakeElement) => element as unknown as HTMLElement

describe("wj latex and gallery lightbox coverage", () => {
  beforeEach(() => installGlobals())
  afterEach(() => restoreGlobals())

  test("normalizes display values and resolves configured or global renderers", async () => {
    const latex = await import("../src/lib/dom/wj-latex.ts")
    assert.equal(latex.normalizeLatexDisplay(null), "inline")
    assert.equal(latex.normalizeLatexDisplay(""), "block")
    assert.equal(latex.normalizeLatexDisplay(" TRUE "), "block")
    assert.equal(latex.normalizeLatexDisplay("BLOCK"), "block")
    assert.equal(latex.normalizeLatexDisplay("inline"), "inline")

    latex.setLatexRenderer(null)
    assert.equal(latex.resolveLatexRenderer(), null)
    const globalRenderer = { render() {} }
    Object.defineProperty(globalThis, "katex", {
      configurable: true,
      value: globalRenderer
    })
    assert.equal(latex.resolveLatexRenderer(), globalRenderer)
    Object.defineProperty(globalThis, "katex", {
      configurable: true,
      value: { render: "not a function" }
    })
    assert.equal(latex.resolveLatexRenderer(), null)
    const configured = { render() {} }
    latex.setLatexRenderer(configured)
    assert.equal(latex.resolveLatexRenderer(), configured)
    latex.setLatexRenderer(null)
  })

  test("renders latex through the element lifecycle, including fallback and server MathML", async () => {
    const latex = await import("../src/lib/dom/wj-latex.ts")
    const makeLatexElement = () => {
      if (!(latex.WjLatexElement.prototype instanceof FakeElement)) {
        Object.setPrototypeOf(latex.WjLatexElement.prototype, FakeElement.prototype)
      }
      const value = new FakeElement()
      Object.setPrototypeOf(value, latex.WjLatexElement.prototype)
      return value
    }
    const element = makeLatexElement() as FakeElement & {
      connectedCallback: () => void
      attributeChangedCallback: () => void
      renderMath: () => void
    }
    element.ownerDocument = new FakeDocument()
    Object.defineProperty(globalThis, "document", {
      configurable: true,
      value: element.ownerDocument
    })
    element.setAttribute("latex", "  x^2  ")
    element.setAttribute("display", " BLOCK ")
    element.setAttribute("equation-id", " eq-7 ")
    const rendered: { source: string; target: FakeElement; displayMode: boolean }[] = []
    latex.setLatexRenderer({
      render(source, target, options) {
        rendered.push({
          source,
          target: target as unknown as FakeElement,
          displayMode: options.displayMode
        })
      }
    })
    element.connectedCallback()
    assert.equal(element.classList.contains("wj-math-block"), true)
    assert.equal(element.classList.contains("wj-math-inline"), false)
    assert.equal(element.getAttribute("aria-label"), "x^2")
    assert.equal(element.getAttribute("data-equation-id"), "eq-7")
    assert.deepEqual(rendered, [
      {
        source: "x^2",
        target: element.querySelector(".wj-latex-rendered") as FakeElement,
        displayMode: true
      }
    ])
    assert.equal(element.getAttribute("data-wj-math-engine"), "katex")

    const sourceNode = new FakeElement(element.ownerDocument, "span")
    sourceNode.className = "wj-math-source"
    sourceNode.textContent = " y "
    const sourceElement = makeLatexElement() as FakeElement & {
      isConnected: boolean
      attributeChangedCallback: () => void
      renderMath: () => void
    }
    sourceElement.ownerDocument = element.ownerDocument
    sourceElement.append(sourceNode)
    sourceElement.setAttribute("display", "inline")
    Object.defineProperty(sourceElement, "isConnected", {
      configurable: true,
      value: false
    })
    sourceElement.attributeChangedCallback()
    assert.equal(sourceElement.querySelector(".wj-latex-rendered"), null)
    Object.defineProperty(sourceElement, "isConnected", {
      configurable: true,
      value: true
    })
    latex.setLatexRenderer({
      render() {
        throw new Error("renderer failed")
      }
    })
    sourceElement.attributeChangedCallback()
    assert.equal(sourceElement.getAttribute("data-wj-math-engine"), "fallback")
    assert.equal(sourceElement.querySelector(".wj-latex-rendered")?.textContent, "y")

    const emptySource = makeLatexElement() as FakeElement & {
      latexSource: string
    }
    const emptySourceNode = new FakeElement(element.ownerDocument, "span")
    emptySourceNode.className = "wj-math-source"
    emptySourceNode.textContent = null
    emptySource.append(emptySourceNode)
    assert.equal(emptySource.latexSource, "")

    const server = makeLatexElement() as FakeElement & { renderMath: () => void }
    server.ownerDocument = element.ownerDocument
    server.textContent = "z"
    server.append(new FakeElement(server.ownerDocument, "math"))
    latex.setLatexRenderer(null)
    server.renderMath()
    assert.equal(server.querySelector("math") !== null, true)

    const noSource = makeLatexElement() as FakeElement & {
      latexSource: string
      renderMath: () => void
    }
    noSource.ownerDocument = element.ownerDocument
    noSource.setAttribute("aria-label", "existing")
    latex.setLatexRenderer({
      render() {
        throw new Error("unused")
      }
    })
    noSource.renderMath()
    assert.equal(noSource.getAttribute("aria-label"), "existing")

    const fallbackText = makeLatexElement() as FakeElement & { latexSource: string }
    fallbackText.textContent = " text source "
    assert.equal(fallbackText.latexSource, "text source")
    fallbackText.setAttribute("latex", " explicit ")
    assert.equal(fallbackText.latexSource, "explicit")
    noSource.textContent = null
    assert.equal(noSource.latexSource, "")
    assert.equal(latex.installWjLatex(), undefined)
    assert.equal(latex.installWjLatex(), undefined)
  })

  test("exercises gallery guards, image loading, navigation, keyboard controls, and cleanup", () => {
    assert.equal(galleryViewerEnabled(undefined), true)
    assert.equal(galleryViewerEnabled("true"), true)
    assert.equal(galleryViewerEnabled("false"), false)

    const noWindow = new FakeDocument(false)
    assert.deepEqual(wikidotGalleryLightbox(asHTMLElement(noWindow.body)), {})

    const document = new FakeDocument()
    const root = document.body
    const gallery = document.createElement("div")
    gallery.className = "gallery-box"
    const first = document.createElement("a") as FakeAnchorElement
    first.className = "with-lb"
    first.href = "/one.png"
    first.title = "One"
    const firstImage = document.createElement("img")
    firstImage.setAttribute("alt", "first alt")
    first.append(firstImage)
    const second = document.createElement("a") as FakeAnchorElement
    second.className = "with-lb"
    second.href = "/two.png"
    second.title = ""
    const secondImage = document.createElement("img")
    second.append(secondImage)
    const disabled = document.createElement("div")
    disabled.className = "gallery-box"
    disabled.setAttribute("data-gallery-viewer", "false")
    const disabledAnchor = document.createElement("a") as FakeAnchorElement
    disabledAnchor.className = "with-lb"
    disabledAnchor.href = "/disabled.png"
    disabled.append(disabledAnchor)
    gallery.append(first, second)
    root.append(gallery, disabled)

    const action = wikidotGalleryLightbox(asHTMLElement(root))
    root.dispatch("click", { target: {} as FakeNode })
    const ignored = root.dispatch("click", { target: document.createElement("span") })
    assert.equal(ignored.defaultPrevented, false)
    const disabledClick = root.dispatch("click", { target: disabledAnchor })
    assert.equal(disabledClick.defaultPrevented, false)
    const outside = document.createElement("a") as FakeAnchorElement
    outside.className = "with-lb"
    outside.href = "/outside.png"
    const outsideClick = root.dispatch("click", { target: outside })
    assert.equal(outsideClick.defaultPrevented, false)

    const strange = document.createElement("a") as FakeAnchorElement
    strange.className = "with-lb"
    strange.href = "/strange.png"
    let strangeGalleryCalls = 0
    strange.closest = (selector: string) => {
      if (selector === "a.with-lb") return strange
      strangeGalleryCalls += 1
      return strangeGalleryCalls === 1 ? gallery : null
    }
    root.append(strange)
    root.dispatch("click", { target: strange })
    strange.remove()

    const previousGlobalHTMLElement = globalThis.HTMLElement
    Object.defineProperty(globalThis, "HTMLElement", {
      configurable: true,
      value: class OtherHTMLElement {}
    })
    root.dispatch("click", { target: first })
    Object.defineProperty(globalThis, "HTMLElement", {
      configurable: true,
      value: previousGlobalHTMLElement
    })

    const openClick = root.dispatch("click", { target: first })
    assert.equal(openClick.defaultPrevented, true)
    assert.equal(openClick.propagationStopped, true)
    assert.equal(document.body.querySelector("#jquery-overlay")?.style.height, "0px")
    const initialLoader = FakeImage.instances[0]!
    assert.equal(initialLoader.src, "/one.png")

    const staleNavigation = document.querySelector(
      "#lightbox-nav-btnNext"
    ) as FakeAnchorElement
    staleNavigation.dispatch("click")
    assert.equal(FakeImage.instances[1]!.src, "/two.png")
    initialLoader.emitLoad()
    assert.equal(document.querySelector("#lightbox-image")?.style.display, "none")

    const secondLoader = FakeImage.instances[1]!
    secondLoader.width = 640
    secondLoader.height = 480
    secondLoader.emitLoad()
    const image = document.querySelector("#lightbox-image") as FakeImageElement
    assert.equal(image.src, "/two.png")
    assert.equal(image.alt, "")
    assert.equal(image.style.display, "block")
    assert.equal(
      document.querySelector("#lightbox-container-image-box")?.style.width,
      "660px"
    )
    assert.equal(
      document.querySelector("#lightbox-image-details-currentNumber")?.textContent,
      "image 2 of 2"
    )
    assert.equal(FakeImage.instances[2]!.src, "/one.png")

    const previous = document.querySelector("#lightbox-nav-btnPrev") as FakeAnchorElement
    previous.dispatch("click")
    const firstLoader = FakeImage.instances[3]!
    firstLoader.naturalWidth = 320
    firstLoader.naturalHeight = 240
    firstLoader.emitLoad()
    assert.equal(image.src, "/one.png")
    assert.equal(image.alt, "first alt")
    assert.equal(document.querySelector("#lightbox-nav-btnPrev")?.style.display, "none")
    assert.equal(document.querySelector("#lightbox-nav-btnNext")?.style.display, "block")
    assert.equal(
      document.querySelector("#lightbox-image-details-caption")?.textContent,
      "One"
    )

    previous.dispatch("click")
    document.dispatch("keydown", { key: "ARROWRIGHT" })
    const rightLoader = FakeImage.instances[4]!
    rightLoader.width = 10
    rightLoader.height = 20
    rightLoader.emitLoad()
    document.dispatch("keydown", { key: "P" })
    const pLoader = FakeImage.instances[5]!
    pLoader.width = 10
    pLoader.height = 20
    pLoader.emitLoad()
    document.dispatch("keydown", { key: "n" })
    const nLoader = FakeImage.instances[6]!
    nLoader.width = 10
    nLoader.height = 20
    nLoader.emitLoad()
    document.dispatch("keydown", { key: "ArrowLeft" })
    const leftLoader = FakeImage.instances[7]!
    leftLoader.width = 10
    leftLoader.height = 20
    leftLoader.emitLoad()
    document.dispatch("keydown", { key: "ArrowRight" })
    const boundaryLoader = FakeImage.instances[8]!
    boundaryLoader.width = 10
    boundaryLoader.height = 20
    boundaryLoader.emitLoad()
    document.dispatch("keydown", { key: "ArrowRight" })
    document.dispatch("keydown", { key: "unknown" })

    const closeButton = document.querySelector(
      "#lightbox-secNav-btnClose"
    ) as FakeAnchorElement
    const closeEvent = closeButton.dispatch("click")
    assert.equal(closeEvent.defaultPrevented, true)
    assert.equal(document.querySelector("#jquery-lightbox"), null)
    document.dispatch("keydown", { key: "Escape" })
    root.dispatch("click", { target: first })
    document.dispatch("keydown", { key: "c" })
    assert.equal(document.querySelector("#jquery-lightbox"), null)
    action.destroy?.()
    action.destroy?.()
  })

  test("closes through the loading link and overlay and handles single-image edge branches", () => {
    const document = new FakeDocument()
    const root = document.body
    const gallery = document.createElement("div")
    gallery.className = "gallery-box"
    const anchor = document.createElement("a") as FakeAnchorElement
    anchor.className = "with-lb"
    anchor.href = "/single.png"
    gallery.append(anchor)
    root.append(gallery)
    const action = wikidotGalleryLightbox(asHTMLElement(root))
    root.dispatch("click", { target: anchor })
    const loader = FakeImage.instances[0]!
    loader.width = 1
    loader.height = 2
    loader.emitLoad()
    assert.equal(
      document.querySelector("#lightbox-image-details-currentNumber")?.style.display,
      "none"
    )
    const loading = document.querySelector("#lightbox-loading-link") as FakeAnchorElement
    loading.dispatch("click")
    assert.equal(document.querySelector("#jquery-overlay"), null)

    root.dispatch("click", { target: anchor })
    const overlay = document.querySelector("#jquery-overlay") as FakeElement
    overlay.dispatch("click")
    assert.equal(document.querySelector("#jquery-lightbox"), null)
    action.destroy?.()
  })
})
