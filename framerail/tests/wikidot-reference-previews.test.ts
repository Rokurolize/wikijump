import assert from "node:assert/strict"
import test from "node:test"
import type { TestContext } from "node:test"

import { installWikidotReferencePreviews } from "../src/lib/wikidot/wikidot-reference-previews.ts"

const FOOTNOTE_RETURN_LINK = '<a href="javascript:;">1</a>. '
const POINTER = { pageX: 400, pageY: 300, clientX: 400, clientY: 300 }

class FakeElement {
  isConnected = true
  isInTip = false
  removed = false
  className = ""
  textContent = ""
  innerHTML = ""
  offsetWidth = 200
  offsetHeight = 40
  style: Record<string, string> = {}
  children: FakeElement[] = []
  parentElement: FakeElement | null = null
  listeners = new Map<string, (event: unknown) => void>()
  tagName: string
  id: string
  ownerDocument: unknown

  constructor(ownerDocument: unknown, tagName: string, id = "") {
    this.ownerDocument = ownerDocument
    this.tagName = tagName
    this.id = id
  }

  append(...children: FakeElement[]) {
    for (const child of children) child.parentElement = this
    this.children.push(...children)
  }

  appendChild(child: FakeElement) {
    this.append(child)
  }

  descendants(): FakeElement[] {
    return this.children.flatMap((child) => [child, ...child.descendants()])
  }

  querySelector(selector: string) {
    return this.descendants().find((element) => `#${element.id}` === selector) ?? null
  }

  closest() {
    return this.isInTip ? this : null
  }

  addEventListener(type: string, listener: (event: unknown) => void) {
    this.listeners.set(type, listener)
  }

  removeEventListener(type: string) {
    this.listeners.delete(type)
  }

  getBoundingClientRect() {
    return { left: 0, top: 0 }
  }

  remove() {
    this.removed = true
  }
}

const createPage = (t: TestContext) => {
  const { CSS, MutationObserver } = globalThis
  t.after(() => Object.assign(globalThis, { CSS, MutationObserver }))
  const page = { disconnected: false, mutate: () => {} }
  Object.assign(globalThis, {
    CSS: { escape: (value: string) => value },
    MutationObserver: class {
      constructor(callback: () => void) {
        page.mutate = callback
      }
      observe() {}
      disconnect() {
        page.disconnected = true
      }
    }
  })

  const document = {
    defaultView: { scrollX: 0, scrollY: 0 },
    documentElement: { clientWidth: 1000, clientHeight: 700 },
    createElement: (tagName: string) => new FakeElement(document, tagName),
    getElementById: () => container,
    querySelectorAll: (selector: string) =>
      body
        .descendants()
        .filter((element) => `a.${element.className}` === selector && element.isConnected)
  }
  const body = new FakeElement(document, "BODY")
  const container = new FakeElement(document, "DIV", "odialog-hovertips")

  const add = (
    parent: FakeElement,
    tagName: string,
    id: string,
    properties: Partial<FakeElement> = {}
  ) => {
    const element = Object.assign(new FakeElement(document, tagName, id), properties)
    parent.append(element)
    return element
  }
  return Object.assign(page, {
    add,
    body,
    addFootnoteReference: (parent: FakeElement, number: number | string) =>
      add(parent, "A", `footnoteref-${number}`, { className: "footnoteref" }),
    addCitation: (parent: FakeElement, id: string) =>
      add(parent, "A", id, { className: "bibcite" }),
    tips: () => container.children,
    install: () => installWikidotReferencePreviews(document as unknown as Document)
  })
}

const describeTip = (tip: FakeElement) => {
  const [preview] = tip.children[0].children
  const [heading, content, footer] = preview.children
  return {
    classes: [preview, heading, content, footer].map((element) => element.className),
    heading: heading.textContent,
    content: content.innerHTML,
    footer: footer.textContent
  }
}

const tipContents = (tips: FakeElement[]) => tips.map((tip) => describeTip(tip).content)

test("a footnote number previews its footnote as Wikidot does", (t) => {
  const page = createPage(t)
  const reference = page.addFootnoteReference(page.body, 1)
  page.add(page.body, "DIV", "footnote-1", {
    innerHTML: `${FOOTNOTE_RETURN_LINK}See <a href="/x">x</a>. <strong>End</strong>`
  })
  page.install()

  const [tip] = page.tips()
  assert.deepEqual(describeTip(tip), {
    classes: ["footnote", "f-heading", "f-content", "f-footer"],
    heading: "Footnote 1.",
    content: 'See <a href="/x">x</a>. <strong>End</strong>',
    footer: "(click to scroll to footnotes)"
  })
  assert.equal(tip.className, "hovertip ")
  assert.equal(tip.style.display, "none")

  reference.listeners.get("mouseover")?.(POINTER)
  assert.deepEqual(tip.style, {
    width: "auto",
    backgroundColor: "white",
    position: "absolute",
    display: "block",
    border: "1px solid black",
    left: "300px",
    top: "320px"
  })
  reference.listeners.get("mouseout")?.({})
  assert.equal(tip.style.display, "none")
})

test("citation numbers preview their entry after all footnotes", (t) => {
  const page = createPage(t)
  page.addCitation(page.body, "bibcite-2-48213a")
  page.addCitation(page.body, "bibcite-876121-1-7319a")
  page.addFootnoteReference(page.body, 1)
  page.add(page.body, "DIV", "footnote-1", {
    innerHTML: `${FOOTNOTE_RETURN_LINK}Note`
  })
  page.add(page.body, "DIV", "bibitem-2", { innerHTML: "2. 3. <em>Second</em>" })
  page.add(page.body, "DIV", "bibitem-876121-1", { innerHTML: "1. Previewed" })
  page.install()

  assert.deepEqual(page.tips().map(describeTip).slice(1), [
    {
      classes: ["reference", "r-heading", "r-content", "r-footer"],
      heading: "Reference 2.",
      content: "3. <em>Second</em>",
      footer: "(click to scroll to bibliography)"
    },
    {
      classes: ["reference", "r-heading", "r-content", "r-footer"],
      heading: "Reference 1.",
      content: "Previewed",
      footer: "(click to scroll to bibliography)"
    }
  ])
  assert.equal(describeTip(page.tips()[0]).heading, "Footnote 1.")
})

test("a preview is at most 70% of the viewport wide", (t) => {
  const page = createPage(t)
  const reference = page.addFootnoteReference(page.body, 1)
  page.add(page.body, "DIV", "footnote-1")
  page.install()
  const [tip] = page.tips()

  tip.offsetWidth = 700
  reference.listeners.get("mouseover")?.(POINTER)
  assert.equal(tip.style.width, "auto")

  tip.offsetWidth = 900
  reference.listeners.get("mousemove")?.(POINTER)
  assert.equal(tip.style.width, "700px")
  assert.equal(tip.style.left, "20px")
})

test("repeated ids resolve to the definition nearest to the reference", (t) => {
  const page = createPage(t)
  for (const content of ["first post", "second post"]) {
    const post = page.add(page.body, "DIV", "")
    page.addFootnoteReference(page.add(post, "P", ""), 1)
    page.add(post, "DIV", "footnote-1", { innerHTML: content })
  }
  page.install()
  assert.deepEqual(tipContents(page.tips()), ["first post", "second post"])
})

test("a reference without a definition ends the previews, as on Wikidot", (t) => {
  const page = createPage(t)
  for (const number of [1, 2, 3]) page.addFootnoteReference(page.body, number)
  page.addCitation(page.body, "bibcite-1-48213a")
  page.add(page.body, "DIV", "footnote-1", { innerHTML: "one" })
  page.add(page.body, "DIV", "footnote-3", { innerHTML: "three" })
  page.add(page.body, "DIV", "bibitem-1", { innerHTML: "1. entry" })
  page.install()
  assert.deepEqual(tipContents(page.tips()), ["one"])
})

test("previews follow the references in the document", (t) => {
  const page = createPage(t)
  const replaced = page.addFootnoteReference(page.body, 1)
  page.add(page.body, "DIV", "footnote-1", { innerHTML: "one" })
  page.add(page.body, "DIV", "footnote-2", { innerHTML: "two" })
  const uninstall = page.install()

  page.addFootnoteReference(page.body, 2).isInTip = true
  page.mutate()
  assert.deepEqual(tipContents(page.tips()), ["one"])

  replaced.isConnected = false
  const added = page.addFootnoteReference(page.body, 2)
  page.mutate()
  assert.deepEqual(tipContents(page.tips()), ["one", "two"])
  assert.deepEqual(
    page.tips().map((tip) => tip.removed),
    [true, false]
  )
  assert.equal(replaced.listeners.size, 0)

  uninstall()
  assert.equal(page.tips()[1].removed, true)
  assert.equal(added.listeners.size, 0)
  assert.equal(page.disconnected, true)
})
