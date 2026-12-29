import assert from "node:assert/strict"
import test from "node:test"

import {
  galleryViewerEnabled,
  wikidotGalleryLightbox
} from "../src/lib/wikidot/wikidot-gallery-lightbox.ts"

type FakeListener = (event: FakeEvent) => void

type FakeEvent = {
  target: unknown
  key?: string
  defaultPrevented: boolean
  propagationStopped: boolean
  preventDefault: () => void
  stopPropagation: () => void
}

class FakeImage {
  src = ""
  addEventListener() {}
}

class FakeElement {
  tagName: string
  id = ""
  href = ""
  title = ""
  textContent = ""
  style: Record<string, string> = {}
  parentElement: FakeElement | null = null
  children: FakeElement[] = []
  attributes = new Map<string, string>()
  classes = new Set<string>()
  listeners = new Map<string, FakeListener>()
  scrollHeight = 0
  offsetHeight = 0
  ownerDocument: FakeDocument | null = null

  constructor(tagName: string) {
    this.tagName = tagName.toUpperCase()
  }

  get dataset(): Record<string, string | undefined> {
    const data: Record<string, string | undefined> = {}
    for (const [name, value] of this.attributes) {
      if (!name.startsWith("data-")) continue
      const key = name
        .slice("data-".length)
        .replace(/-([a-z])/gu, (_, letter: string) => letter.toUpperCase())
      data[key] = value
    }
    return data
  }

  append(...children: FakeElement[]) {
    for (const child of children) {
      child.parentElement = this
      this.children.push(child)
    }
  }

  remove() {
    if (this.parentElement) {
      this.parentElement.children = this.parentElement.children.filter(
        (child) => child !== this
      )
      this.parentElement = null
    }
  }

  addEventListener(type: string, listener: FakeListener) {
    this.listeners.set(type, listener)
  }

  removeEventListener(type: string, listener: FakeListener) {
    if (this.listeners.get(type) === listener) this.listeners.delete(type)
  }

  contains(element: FakeElement): boolean {
    for (let item: FakeElement | null = element; item; item = item.parentElement) {
      if (item === this) return true
    }
    return false
  }

  closest(selector: string): FakeElement | null {
    if (matchesFakeSelector(this, selector)) return this
    return this.parentElement?.closest(selector) ?? null
  }

  descendants(): FakeElement[] {
    return this.children.flatMap((child) => [child, ...child.descendants()])
  }

  querySelector(): FakeElement | null {
    return null
  }

  querySelectorAll(selector: string): FakeElement[] {
    if (selector !== "a.with-lb") return []
    return this.descendants().filter(
      (element) => element.tagName === "A" && element.classes.has("with-lb")
    )
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, String(value))
  }
}

const matchesFakeSelector = (element: FakeElement, selector: string): boolean => {
  if (selector === "a.with-lb") {
    return element.tagName === "A" && element.classes.has("with-lb")
  }
  if (selector === ".gallery-box") return element.classes.has("gallery-box")
  return false
}

class FakeAnchorElement extends FakeElement {
  constructor() {
    super("a")
  }
}

class FakeDocument {
  body = new FakeElement("body")
  documentElement = new FakeElement("html")
  defaultView: { Image: typeof FakeImage; scrollY: number } | null = {
    Image: FakeImage,
    scrollY: 0
  }
  listeners = new Map<string, FakeListener>()

  createElement(tag: string): FakeElement {
    return tag === "a" ? new FakeAnchorElement() : new FakeElement(tag)
  }

  addEventListener(type: string, listener: FakeListener) {
    this.listeners.set(type, listener)
  }

  removeEventListener(type: string, listener: FakeListener) {
    if (this.listeners.get(type) === listener) this.listeners.delete(type)
  }
}

const installFakeDom = () => {
  const globals = globalThis as Record<string, unknown>
  const keys = ["Element", "HTMLElement", "HTMLAnchorElement"]
  const previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
  Object.assign(globals, {
    Element: FakeElement,
    HTMLElement: FakeElement,
    HTMLAnchorElement: FakeAnchorElement
  })
  return () => Object.assign(globals, previous)
}

const setup = (viewer: string | null) => {
  const document = new FakeDocument()
  const root = new FakeElement("div")
  root.ownerDocument = document
  const gallery = new FakeElement("div")
  gallery.classes.add("gallery-box")
  if (viewer !== null) gallery.setAttribute("data-gallery-viewer", viewer)
  const anchor = new FakeAnchorElement()
  anchor.classes.add("with-lb")
  anchor.href = "https://example.test/gallery-image-one.webp"
  gallery.append(anchor)
  root.append(gallery)

  const action = wikidotGalleryLightbox(root as unknown as HTMLElement)
  const click = (target: FakeElement): FakeEvent => {
    const event: FakeEvent = {
      target,
      defaultPrevented: false,
      propagationStopped: false,
      preventDefault: () => {
        event.defaultPrevented = true
      },
      stopPropagation: () => {
        event.propagationStopped = true
      }
    }
    root.listeners.get("click")?.(event)
    return event
  }
  const overlayCount = () =>
    document.body.children.filter((child) => child.id === "jquery-overlay").length
  return { document, root, anchor, action, click, overlayCount }
}

test("only the stated false setting disables the gallery viewer", () => {
  assert.equal(galleryViewerEnabled("false"), false)
  assert.equal(galleryViewerEnabled("true"), true)
  assert.equal(galleryViewerEnabled(undefined), true)
  assert.equal(galleryViewerEnabled("yes"), true)
})

test("a gallery stated as viewer-disabled leaves its links alone", () => {
  const restore = installFakeDom()
  try {
    const { anchor, action, click, overlayCount } = setup("false")
    const event = click(anchor)
    assert.equal(event.defaultPrevented, false)
    assert.equal(overlayCount(), 0)
    action.destroy?.()
  } finally {
    restore()
  }
})

test("a gallery stated as viewer-enabled opens the lightbox", () => {
  const restore = installFakeDom()
  try {
    const { anchor, action, click, overlayCount } = setup("true")
    const event = click(anchor)
    assert.equal(event.defaultPrevented, true)
    assert.equal(overlayCount(), 1)
    action.destroy?.()
    assert.equal(overlayCount(), 0)
  } finally {
    restore()
  }
})

test("a gallery with no stated setting keeps the default viewer", () => {
  const restore = installFakeDom()
  try {
    const { anchor, action, click, overlayCount } = setup(null)
    const event = click(anchor)
    assert.equal(event.defaultPrevented, true)
    assert.equal(overlayCount(), 1)
    action.destroy?.()
  } finally {
    restore()
  }
})
