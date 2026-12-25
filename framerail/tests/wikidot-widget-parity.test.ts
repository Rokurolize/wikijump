import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

import { wikidotCollapsibles } from "../src/lib/wikidot/wikidot-collapsibles.ts"
import { wikidotFootnotes } from "../src/lib/wikidot/wikidot-footnotes.ts"

type FakeEvent = {
  target: FakeElement
  key?: string
  defaultPrevented: boolean
  preventDefault: () => void
}

class FakeElement {
  id = ""
  parentElement: FakeElement | null = null
  children: FakeElement[] = []
  attributes = new Map<string, string>()
  listeners = new Map<string, (event: FakeEvent) => void>()
  classes = new Set<string>()
  scrolled = false
  classList = {
    contains: (name: string) => this.classes.has(name),
    toggle: (name: string, force?: boolean) => {
      const enabled = force ?? !this.classes.has(name)
      if (enabled) this.classes.add(name)
      else this.classes.delete(name)
      return enabled
    }
  }
  tagName: string
  constructor(tagName: string, classes: string[] = []) {
    this.tagName = tagName.toUpperCase()
    for (const name of classes) this.classes.add(name)
  }
  append(child: FakeElement) {
    child.parentElement = this
    this.children.push(child)
    return child
  }
  addEventListener(type: string, listener: (event: FakeEvent) => void) {
    this.listeners.set(type, listener)
  }
  contains(element: FakeElement) {
    for (let item: FakeElement | null = element; item; item = item.parentElement) {
      if (item === this) return true
    }
    return false
  }
  closest(selector: string): FakeElement | null {
    const isLink = this.tagName === "A"
    const matched =
      (selector === "a" && isLink) ||
      (selector === ".post" && this.classes.has("post")) ||
      (selector.includes("accordion-toggle") &&
        isLink &&
        this.classes.has("accordion-toggle") &&
        this.getAttribute("data-toggle") === "collapse")
    return matched ? this : (this.parentElement?.closest(selector) ?? null)
  }
  descendants(): FakeElement[] {
    return this.children.flatMap((child) => [child, ...child.descendants()])
  }
  querySelector(selector: string) {
    return this.descendants().find((element) => element.id === selector.slice(1)) ?? null
  }
  querySelectorAll(selector: string) {
    return this.descendants().filter((e) =>
      selector === "[id]" ? e.id !== "" : e.tagName === "A" && e.attributes.has("onclick")
    )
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
  getClientRects() {
    return [{}]
  }
  scrollIntoView() {
    this.scrolled = true
  }
}

const fakeEvent = (target: FakeElement, key?: string): FakeEvent => {
  const event: FakeEvent = {
    target,
    key,
    defaultPrevented: false,
    preventDefault: () => {
      event.defaultPrevented = true
    }
  }
  return event
}

const installFakeDom = () => {
  const globals = globalThis as Record<string, unknown>
  const keys = ["Element", "HTMLElement", "MutationObserver", "window"]
  const previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
  Object.assign(globals, {
    Element: FakeElement,
    HTMLElement: FakeElement,
    MutationObserver: class {
      observe() {}
      disconnect() {}
    },
    window: { matchMedia: () => ({ matches: true }) }
  })
  return () => Object.assign(globals, previous)
}

const readSource = async (relativePath: string) =>
  readFile(new URL(relativePath, import.meta.url), "utf8")

test("#4542: #side-bar mounts wikidotFoldableLists without nesting under #page-content", async () => {
  const source = await readSource("../src/lib/sigma-esque/wikidot.svelte")
  assert.match(source, /import \{ wikidotFoldableLists \}/u)
  assert.match(
    /<div\s+id="side-bar"(?:=>|[^>])*>/u.exec(source)?.[0] ?? "",
    /\{@attach\s+fromAction\(wikidotFoldableLists\)\}/u
  )
  assert.doesNotMatch(
    /<div\s+id="skrollr-body"(?:=>|[^>])*>/u.exec(source)?.[0] ?? "",
    /\{@attach\s+fromAction\(wikidotFoldableLists\)\}/u
  )
})

test("#4541: ForumModuleBody mounts footnotes, ToC, foldable-list and tabview actions", async () => {
  const source = await readSource("../src/lib/ForumModuleBody.svelte")
  const actions =
    "wikidotFootnotes wikidotToc wikidotFoldableLists wikidotTabviews".split(" ")
  for (const action of actions) {
    assert.match(source, new RegExp(`import \\{ ${action} \\}`, "u"), action)
  }
  const tags = source.match(/<div\s+id="page-content"(?:=>|[^>])*>/gu) ?? []
  assert.equal(tags.length, 2)
  for (const tag of tags) {
    for (const action of actions) {
      assert.match(tag, new RegExp(`\\{@attach\\s+fromAction\\(${action}\\)\\}`, "u"))
    }
  }
})

test("#4540: nested wikidotCollapsibles roots toggle a Bootstrap accordion exactly once", () => {
  const restore = installFakeDom()
  try {
    const outerRoot = new FakeElement("div")
    const innerRoot = outerRoot.append(new FakeElement("div"))
    const link = innerRoot.append(new FakeElement("a", ["accordion-toggle"]))
    link.setAttribute("data-toggle", "collapse")
    link.setAttribute("href", "#collapseOne")
    link.setAttribute("aria-expanded", "false")
    const panel = innerRoot.append(new FakeElement("div", ["collapse"]))
    panel.id = "collapseOne"
    const outer = wikidotCollapsibles(outerRoot as unknown as HTMLElement)
    const inner = wikidotCollapsibles(innerRoot as unknown as HTMLElement)
    const dispatch = (event: FakeEvent) => {
      innerRoot.listeners.get(event.key ? "keydown" : "click")!(event)
      outerRoot.listeners.get(event.key ? "keydown" : "click")!(event)
    }
    dispatch(fakeEvent(link))
    assert.equal(panel.classList.contains("in"), true)
    assert.equal(link.getAttribute("aria-expanded"), "true")
    dispatch(fakeEvent(link, "Enter"))
    assert.equal(panel.classList.contains("in"), false)
    assert.equal(link.getAttribute("aria-expanded"), "false")
    inner.destroy()
    outer.destroy()
  } finally {
    restore()
  }
})

test("#4541: footnote resolution stays within the enclosing forum post", () => {
  const restore = installFakeDom()
  try {
    const node = new FakeElement("div")
    const makePost = () => {
      const post = node.append(new FakeElement("div", ["post"]))
      const link = post.append(new FakeElement("a"))
      link.setAttribute("onclick", "WIKIDOT.page.utils.scrollToReference('footnote-1')")
      const target = post.append(new FakeElement("div"))
      target.id = "footnote-1"
      return { link, target }
    }
    const first = makePost()
    const second = makePost()
    const behavior = wikidotFootnotes(node as unknown as HTMLElement)
    assert.equal(second.link.getAttribute("onclick"), null)
    node.listeners.get("click")!(fakeEvent(second.link))
    assert.equal(second.target.scrolled, true)
    assert.equal(first.target.scrolled, false)
    behavior.destroy()
  } finally {
    restore()
  }
})
