import assert from "node:assert/strict"
import test from "node:test"
import type { TestContext } from "node:test"

import { installWikidotEquationPreviews } from "../src/lib/wikidot/wikidot-equation-references.ts"

class FakeElement {
  isConnected = true
  removed = false
  id = ""
  className = ""
  textContent = ""
  offsetWidth = 200
  offsetHeight = 40
  style: Record<string, string> = {}
  childNodes: unknown[] = []
  displays: FakeElement[] = []
  listeners = new Map<string, (event: unknown) => void>()
  ownerDocument: unknown
  tagName: string

  constructor(tagName: string, ownerDocument: unknown) {
    this.tagName = tagName
    this.ownerDocument = ownerDocument
  }

  append(...nodes: unknown[]) {
    this.childNodes.push(...nodes)
  }

  appendChild(node: unknown) {
    this.childNodes.push(node)
  }

  addEventListener(type: string, listener: (event: unknown) => void) {
    this.listeners.set(type, listener)
  }

  removeEventListener(type: string) {
    this.listeners.delete(type)
  }

  closest(selector: string) {
    return selector === `a.${this.className}` ? this : null
  }

  querySelectorAll() {
    return this.displays
  }

  getBoundingClientRect() {
    return { left: 0, top: 0 }
  }

  remove() {
    this.removed = true
  }
}

const createPage = (t: TestContext) => {
  const { MutationObserver } = globalThis
  t.after(() => Object.assign(globalThis, { MutationObserver }))
  const page = { disconnected: false, mutate: () => {} }
  Object.assign(globalThis, {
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

  const elements = new Map<string, FakeElement>()
  const listeners = new Map<string, (event: unknown) => void>()
  const document = {
    body: { appendChild: (node: FakeElement) => elements.set(node.id, node) },
    defaultView: { scrollX: 0, scrollY: 0 },
    documentElement: { clientWidth: 1000, clientHeight: 700 },
    addEventListener: (type: string, listener: (event: unknown) => void) =>
      listeners.set(type, listener),
    removeEventListener: (type: string) => listeners.delete(type),
    createElement: (tagName: string) => new FakeElement(tagName, document),
    getElementById: (id: string) => elements.get(id) ?? null
  }
  const uninstall = installWikidotEquationPreviews(document as unknown as Document)

  const createReference = (textContent: string) =>
    Object.assign(new FakeElement("A", document), { className: "eref", textContent })
  const typeset = (id: string, ...contents: string[]) => {
    const equation = new FakeElement("DIV", document)
    equation.displays = contents.map((content) =>
      Object.assign(new FakeElement("DIV", document), {
        childNodes: [{ cloneNode: () => `copy of ${content}` }]
      })
    )
    elements.set(id, equation)
  }
  const hover = (target: FakeElement) => {
    const event = { target, pageX: 400, pageY: 300, clientX: 400, clientY: 300 }
    const own = target.listeners.get("mouseover")
    own?.(event)
    listeners.get("mouseover")?.(event)
  }
  const tips = () =>
    (elements.get("odialog-hovertips")?.childNodes ?? []) as FakeElement[]
  return Object.assign(page, {
    createReference,
    hover,
    listeners,
    tips,
    typeset,
    uninstall
  })
}

test("a reference previews its equation once the equation is typeset", (t) => {
  const page = createPage(t)
  const reference = page.createReference("1")
  page.hover(reference)
  assert.deepEqual(page.tips(), [])

  page.typeset("equation-1", "x")
  page.hover(reference)
  const [tip] = page.tips()
  assert.deepEqual((tip.childNodes[0] as FakeElement).childNodes, ["copy of x"])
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
  page.hover(reference)
  assert.equal(tip.style.display, "block")
  assert.equal(page.tips().length, 1)
})

test("only a reference to exactly one typeset equation has a preview", (t) => {
  const page = createPage(t)
  page.typeset("equation-1", "x", "y")
  page.hover(page.createReference("1"))
  page.hover(page.createReference(""))
  page.hover(new FakeElement("P", {}))
  assert.deepEqual(page.tips(), [])
})

test("a preview goes away with its reference or on uninstall", (t) => {
  const page = createPage(t)
  page.typeset("equation-1", "x")
  const replaced = page.createReference("1")
  page.hover(replaced)
  page.hover(page.createReference("1"))
  replaced.isConnected = false
  page.mutate()
  assert.deepEqual(
    page.tips().map((tip) => tip.removed),
    [true, false]
  )

  page.uninstall()
  assert.equal(page.tips()[1].removed, true)
  assert.equal(page.disconnected, true)
  assert.equal(page.listeners.size, 0)
})
