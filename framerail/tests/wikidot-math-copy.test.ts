import assert from "node:assert/strict"
import test from "node:test"
import type { TestContext } from "node:test"

import { installWikidotMathCopy } from "../src/lib/wikidot/wikidot-math-copy.ts"

class FakeNode {
  static ELEMENT_NODE = 1
  nodeType = 3
  parentElement: FakeElement | null = null
  childNodes: FakeNode[] = []
}

class FakeElement extends FakeNode {
  override nodeType = 1
  sources: string[] | null

  constructor(sources: string[] | null, children: FakeNode[] = []) {
    super()
    this.sources = sources
    this.childNodes = children
    for (const child of children) child.parentElement = this
  }

  closest(selector: string): FakeElement | null {
    assert.match(selector, /\.wj-math, \.math-equation, \.math-inline/u)
    return this.sources ? this : (this.parentElement?.closest(selector) ?? null)
  }

  querySelectorAll() {
    return (this.sources ?? []).map((textContent) => ({ textContent }))
  }
}

// The unit runner shares one process between files, so stubs last one test.
const stubDom = (t: TestContext) => {
  const { Node, Element } = globalThis
  Object.assign(globalThis, { Node: FakeNode, Element: FakeElement })
  t.after(() => Object.assign(globalThis, { Node, Element }))
}

const copy = (
  start: FakeNode,
  end: FakeNode = start,
  { collapsed = false, rangeCount = 1 } = {}
): string | null => {
  let handler: ((event: unknown) => void) | undefined
  const document = {
    addEventListener: (_type: string, listener: (event: unknown) => void) => {
      handler = listener
    },
    removeEventListener: () => {
      handler = undefined
    },
    getSelection: () => ({
      rangeCount,
      getRangeAt: () => ({
        collapsed,
        startContainer: start,
        startOffset: 0,
        endContainer: end,
        endOffset: end.childNodes.length
      })
    })
  } as unknown as Document
  let copied: string | null = null
  let prevented = false
  const uninstall = installWikidotMathCopy(document)
  handler?.({
    clipboardData: { setData: (_type: string, text: string) => (copied = text) },
    preventDefault: () => (prevented = true)
  })
  uninstall()
  assert.equal(handler, undefined)
  assert.equal(prevented, copied !== null)
  return copied
}

test("a selection inside one formula copies its TeX source", (t) => {
  stubDom(t)
  const glyphs = new FakeNode()
  const math = new FakeElement(["x^2"], [glyphs])
  const paragraph = new FakeElement(null, [math])
  assert.equal(copy(glyphs), "x^2")
  assert.equal(copy(math), "x^2")
  assert.equal(copy(paragraph), "x^2")
  assert.equal(copy(new FakeElement(["a", "b"])), "a b")
})

test("other selections keep the browser's own copy", (t) => {
  stubDom(t)
  const prose = new FakeNode()
  const first = new FakeElement(["x"], [new FakeNode()])
  const second = new FakeElement(["y"], [new FakeNode()])
  new FakeElement(null, [prose, first, second])
  assert.equal(copy(prose), null)
  assert.equal(copy(first, prose), null)
  assert.equal(copy(first, second), null)
  assert.equal(copy(new FakeElement([])), null)
  assert.equal(copy(first, first, { collapsed: true }), null)
  assert.equal(copy(first, first, { rangeCount: 0 }), null)
})
