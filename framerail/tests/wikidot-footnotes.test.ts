import assert from "node:assert/strict"
import test from "node:test"

import {
  isFootnoteDefinitionId,
  legacyReferenceTargetId,
  PersistentFootnoteState,
  wikidotFootnotes
} from "../src/lib/wikidot/wikidot-footnotes.ts"

test("accepts footnote and footnoteref scroll targets", () => {
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('footnote-1')"),
    "footnote-1"
  )
  assert.equal(
    legacyReferenceTargetId('WIKIDOT.page.utils.scrollToReference("footnoteref-2")'),
    "footnoteref-2"
  )
})

test("accepts bibliography scroll targets from bibcite markers", () => {
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('bibitem-1')"),
    "bibitem-1"
  )
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('bibitem-12');"),
    "bibitem-12"
  )
})

test("accepts equation scroll targets from eref markers", () => {
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('equation-1')"),
    "equation-1"
  )
  assert.equal(
    legacyReferenceTargetId(" WIKIDOT.page.utils.scrollToReference( 'equation-23' ) "),
    "equation-23"
  )
})

test("rejects handlers and targets outside the reference families", () => {
  assert.equal(legacyReferenceTargetId(null), null)
  assert.equal(legacyReferenceTargetId(""), null)
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('toc-1')"),
    null
  )
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('bibitem')"),
    null
  )
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('equation-')"),
    null
  )
  assert.equal(legacyReferenceTargetId("alert('footnote-1')"), null)
  assert.equal(
    legacyReferenceTargetId(
      "WIKIDOT.page.utils.scrollToReference('footnote-1'); other()"
    ),
    null
  )
})

test("PersistentFootnoteState toggles, opens, and closes pinned footnotes", () => {
  const state = new PersistentFootnoteState()
  assert.equal(isFootnoteDefinitionId("footnote-1"), true)
  assert.equal(isFootnoteDefinitionId("footnoteref-1"), false)

  assert.equal(state.toggle("footnote-1"), true)
  assert.equal(state.isOpen("footnote-1"), true)
  assert.deepEqual(state.openIds(), ["footnote-1"])

  state.open("footnote-2")
  assert.deepEqual(state.openIds(), ["footnote-1", "footnote-2"])

  assert.equal(state.toggle("footnote-1"), false)
  assert.equal(state.isOpen("footnote-1"), false)
  assert.deepEqual(state.openIds(), ["footnote-2"])

  state.closeAll()
  assert.deepEqual(state.openIds(), [])
})

test("every way of closing a footnote popover resets aria-expanded", () => {
  class FakeElement {
    id = ""
    innerHTML = ""
    style = {}
    attributes = new Map<string, string>()
    children: FakeElement[] = []
    listeners = new Map<string, (event: unknown) => void>()
    removed = false
    inserted: FakeElement | undefined

    append(...children: FakeElement[]) {
      this.children.push(...children)
    }

    addEventListener(type: string, listener: (event: unknown) => void) {
      this.listeners.set(type, listener)
    }

    getAttribute(name: string) {
      return this.attributes.get(name) ?? null
    }

    setAttribute(name: string, value: string) {
      this.attributes.set(name, value)
    }

    removeAttribute(name: string) {
      this.attributes.delete(name)
    }

    cloneNode() {
      return new FakeElement()
    }

    querySelector() {
      return null
    }

    closest(selector: string) {
      return selector === "a" ? this : null
    }

    insertAdjacentElement(_position: string, element: FakeElement) {
      this.inserted = element
    }

    remove() {
      this.removed = true
    }
  }

  const link = new FakeElement()
  link.setAttribute("onclick", "WIKIDOT.page.utils.scrollToReference('footnote-1')")
  const target = new FakeElement()
  target.id = "footnote-1"
  const ownerDocument = Object.assign(new FakeElement(), {
    getElementById: (id: string) => (id === target.id ? target : null)
  })
  const root = Object.assign(new FakeElement(), {
    ownerDocument,
    contains: () => true,
    querySelectorAll: (selector: string) => (selector === "[id]" ? [target] : [link])
  })
  const event = (fields: object) => ({
    preventDefault: () => undefined,
    stopPropagation: () => undefined,
    ...fields
  })
  const globals = globalThis as unknown as Record<string, unknown>
  const { document, Element, MutationObserver } = globals
  Object.assign(globals, {
    document: { createElement: () => new FakeElement() },
    Element: FakeElement,
    MutationObserver: class {
      observe() {
        return undefined
      }

      disconnect() {
        return undefined
      }
    }
  })
  try {
    const behavior = wikidotFootnotes(root as unknown as HTMLElement, {
      persistentPopover: true
    })
    const click = () => root.listeners.get("click")?.(event({ target: link }))
    const closers = [
      () => ownerDocument.listeners.get("keydown")?.(event({ key: "Escape" })),
      click,
      () => link.inserted?.children[1].children[1].listeners.get("click")?.(event({}))
    ]
    for (const close of closers) {
      click()
      assert.equal(link.getAttribute("aria-expanded"), "true")
      const popover = link.inserted
      close()
      assert.equal(link.getAttribute("aria-expanded"), "false")
      assert.equal(popover?.removed, true)
    }
    click()
    behavior.destroy()
    assert.equal(link.inserted?.removed, true)
  } finally {
    Object.assign(globals, { document, Element, MutationObserver })
  }
})

test("resolves footnote targets within posts before document duplicates", () => {
  type FakeFootnoteEvent = {
    target: FakeElement
    preventDefault: () => void
  }

  class FakeElement {
    id = ""
    innerHTML = ""
    parentElement: FakeElement | null = null
    children: FakeElement[] = []
    classList = { contains: () => false }
    visible = false
    attributes = new Map<string, string>()
    listeners = new Map<string, (event: FakeFootnoteEvent) => void>()
    closestElements = new Map<string, FakeElement | null>()

    addEventListener(type: string, listener: (event: FakeFootnoteEvent) => void) {
      this.listeners.set(type, listener)
    }
    getAttribute(name: string) {
      return this.attributes.get(name) ?? null
    }
    setAttribute(name: string, value: string) {
      this.attributes.set(name, value)
    }
    removeAttribute(name: string) {
      this.attributes.delete(name)
    }
    querySelector() {
      return null
    }
    querySelectorAll(selector: string) {
      if (selector === "a[onclick]") {
        return this.children.filter((child) => child.getAttribute("onclick"))
      }
      if (selector === "[id]") return this.children.filter((child) => child.id)
      return []
    }
    closest(selector: string) {
      return selector === "a" ? this : (this.closestElements.get(selector) ?? null)
    }
    contains(value: FakeElement) {
      return value === this || this.children.includes(value)
    }
    cloneNode() {
      return new FakeElement()
    }
    insertAdjacentElement() {}
    getClientRects() {
      return this.visible ? [{}] : []
    }
    scrollIntoView() {}
    animate() {}
    remove() {}
  }

  const globals = globalThis as unknown as Record<string, unknown>
  const originals = {
    document: globals.document,
    window: globals.window,
    Element: globals.Element,
    MutationObserver: globals.MutationObserver
  }
  Object.assign(globals, {
    document: { createElement: () => new FakeElement() },
    window: { matchMedia: () => ({ matches: true }) },
    Element: FakeElement,
    MutationObserver: class {
      observe() {}
      disconnect() {}
    }
  })
  try {
    const run = (ownerDocument: FakeElement, root: FakeElement, link: FakeElement) => {
      const behavior = wikidotFootnotes(root as unknown as HTMLElement)
      root.listeners.get("click")?.({ target: link, preventDefault() {} })
      behavior.destroy()
    }
    const link = new FakeElement()
    link.setAttribute("onclick", "WIKIDOT.page.utils.scrollToReference('footnote-1')")
    const postTarget = new FakeElement()
    postTarget.id = "footnote-1"
    const post = new FakeElement()
    post.children = [postTarget]
    postTarget.parentElement = post
    link.closestElements.set(".post", post)
    const outsideTarget = new FakeElement()
    outsideTarget.id = "footnote-1"
    const ownerDocument = Object.assign(new FakeElement(), {
      getElementById: () => outsideTarget
    })
    const root = new FakeElement()
    root.children = [link, post]
    post.parentElement = root
    Object.assign(root, { ownerDocument })
    run(ownerDocument, root, link)

    const insideOwner = Object.assign(new FakeElement(), {
      getElementById: () => postTarget
    })
    postTarget.visible = true
    const insideLink = new FakeElement()
    insideLink.setAttribute(
      "onclick",
      "WIKIDOT.page.utils.scrollToReference('footnote-1')"
    )
    insideLink.closestElements.set(".post", post)
    const insideRoot = new FakeElement()
    insideRoot.children = [insideLink, post]
    Object.assign(insideRoot, { ownerDocument: insideOwner })
    run(insideOwner, insideRoot, insideLink)

    const fallbackPostLink = new FakeElement()
    fallbackPostLink.setAttribute(
      "onclick",
      "WIKIDOT.page.utils.scrollToReference('footnote-1')"
    )
    const fallbackPost = new FakeElement()
    const fallbackPostRoot = new FakeElement()
    fallbackPostRoot.children = [fallbackPostLink, fallbackPost, outsideTarget]
    fallbackPost.parentElement = fallbackPostRoot
    fallbackPostLink.closestElements.set(".post", fallbackPost)
    Object.assign(fallbackPostRoot, { ownerDocument })
    run(ownerDocument, fallbackPostRoot, fallbackPostLink)

    const fallbackLink = new FakeElement()
    fallbackLink.setAttribute(
      "onclick",
      "WIKIDOT.page.utils.scrollToReference('footnote-2')"
    )
    const fallbackTarget = new FakeElement()
    fallbackTarget.id = "footnote-2"
    const fallbackRoot = new FakeElement()
    fallbackRoot.children = [fallbackLink, fallbackTarget]
    fallbackTarget.parentElement = fallbackRoot
    const fallbackOwner = new FakeElement()
    Object.assign(fallbackRoot, { ownerDocument: fallbackOwner })
    run(fallbackOwner, fallbackRoot, fallbackLink)

    const missingLink = new FakeElement()
    missingLink.setAttribute(
      "onclick",
      "WIKIDOT.page.utils.scrollToReference('footnote-3')"
    )
    const missingRoot = new FakeElement()
    missingRoot.children = [missingLink]
    Object.assign(missingRoot, { ownerDocument })
    run(ownerDocument, missingRoot, missingLink)
  } finally {
    Object.assign(globals, originals)
  }
})
