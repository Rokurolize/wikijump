import assert from "node:assert/strict"
import test from "node:test"
import type { TestContext } from "node:test"

import { MATHJAX_SCRIPT_PATH } from "../src/lib/wikidot/mathjax-assets.ts"
import {
  WIKIDOT_MATHJAX_CONFIG,
  installWikidotMath
} from "../src/lib/wikidot/wikidot-math.ts"

type Listener = () => void

class FakeElement {
  isConnected = true
  removed = false
  src = ""
  href = ""
  target = ""
  className = ""
  textContent = ""
  style = { display: "" }
  children: FakeElement[] = []
  siblings: FakeElement[] = []
  output: Record<string, number> = {}
  listeners = new Map<string, Listener>()
  ownerDocument?: Document
  tagName: string

  constructor(tagName: string) {
    this.tagName = tagName
  }

  get classList() {
    return { contains: (name: string) => this.className.split(" ").includes(name) }
  }

  append(...nodes: FakeElement[]) {
    this.children.push(...nodes)
  }

  appendChild(node: FakeElement) {
    this.children.push(node)
  }

  after(node: FakeElement) {
    this.siblings.push(node)
  }

  querySelector() {
    return this
  }

  querySelectorAll(selector: string) {
    return { length: this.output[selector] ?? 0 }
  }

  addEventListener(type: string, listener: Listener) {
    this.listeners.set(type, listener)
  }

  removeEventListener(type: string) {
    this.listeners.delete(type)
  }

  remove() {
    this.removed = true
  }
}

let mutate: () => void
let disconnected: boolean
let hidden: boolean

// The unit runner shares one process between files, so stubs last one test.
const stubDom = (t: TestContext) => {
  const { MutationObserver, getComputedStyle } = globalThis
  t.after(() => Object.assign(globalThis, { MutationObserver, getComputedStyle }))
  disconnected = false
  hidden = false
  Object.assign(globalThis, {
    MutationObserver: class {
      constructor(callback: () => void) {
        mutate = callback
      }
      observe() {}
      disconnect() {
        disconnected = true
      }
    },
    getComputedStyle: () => ({ display: hidden ? "none" : "block" })
  })
}

const createPage = (t: TestContext) => {
  stubDom(t)
  const math: FakeElement[] = []
  const scripts: FakeElement[] = []
  const typeset: FakeElement[] = []
  const onTypeset: (() => void)[] = []
  const window: { MathJax?: unknown } = {}
  const hovertips = new FakeElement("DIV")
  const createElement = (tagName: string) =>
    Object.assign(new FakeElement(tagName), { ownerDocument: document })
  const document = {
    defaultView: window,
    documentElement: {},
    head: { append: (script: FakeElement) => scripts.push(script) },
    getElementById: () => hovertips,
    createElement: (tagName: string) => createElement(tagName),
    querySelectorAll: () => math
  } as unknown as Document
  const hub = {
    Queue(
      [method, , element]: [string, unknown, FakeElement],
      ...callbacks: [(element: FakeElement) => void, FakeElement][]
    ) {
      assert.equal(method, "Typeset")
      typeset.push(element)
      onTypeset.shift()?.()
      for (const [callback, target] of callbacks) callback(target)
    }
  }
  const settle = () => new Promise((resolve) => setImmediate(resolve))
  const finish = async (type: "load" | "error") => {
    if (type === "load") window.MathJax = { Hub: hub }
    scripts.at(-1)?.listeners.get(type)?.()
    await settle()
  }
  const createMath = (className: string, output: Record<string, number> = {}) =>
    Object.assign(createElement(className === "math-inline" ? "SPAN" : "DIV"), {
      className,
      output
    })
  return {
    createMath,
    document,
    finish,
    hovertips,
    math,
    onTypeset,
    scripts,
    settle,
    typeset,
    window
  }
}

test("a page without math never requests MathJax", (t) => {
  const page = createPage(t)
  const uninstall = installWikidotMath(page.document)
  mutate()
  assert.equal(page.scripts.length, 0)
  uninstall()
  assert.equal(disconnected, true)
})

test("existing and inserted math share one MathJax and are typeset once each", async (t) => {
  const page = createPage(t)
  const first = new FakeElement("DIV")
  page.math.push(first)
  installWikidotMath(page.document)
  assert.equal(page.scripts.length, 1)
  assert.equal(page.scripts[0].src, MATHJAX_SCRIPT_PATH)
  assert.equal(page.window.MathJax, WIKIDOT_MATHJAX_CONFIG)
  await page.finish("load")

  const second = new FakeElement("SPAN")
  page.math.push(second)
  mutate()
  mutate()
  await page.settle()
  assert.deepEqual(page.typeset, [first, second])
  assert.equal(page.scripts.length, 1)
  assert.equal(first.style.display, "")
})

test("math a stylesheet hides is revealed after typesetting", async (t) => {
  const page = createPage(t)
  hidden = true
  const block = new FakeElement("DIV")
  const inline = new FakeElement("SPAN")
  page.math.push(block, inline)
  installWikidotMath(page.document)
  await page.finish("load")
  assert.equal(block.style.display, "block")
  assert.equal(inline.style.display, "inline")
})

test("a failed load reveals the source and later math retries", async (t) => {
  const page = createPage(t)
  hidden = true
  const first = new FakeElement("SPAN")
  page.math.push(first)
  installWikidotMath(page.document)
  await page.finish("error")
  assert.equal(first.style.display, "inline")
  assert.equal(page.scripts[0].removed, true)

  const second = new FakeElement("SPAN")
  page.math.push(second)
  mutate()
  assert.equal(page.scripts.length, 2)
  await page.finish("load")
  assert.deepEqual(page.typeset, [second])
})

test("math removed before MathJax arrives, or after uninstall, is left alone", async (t) => {
  const page = createPage(t)
  const detached = new FakeElement("SPAN")
  page.math.push(detached)
  const uninstall = installWikidotMath(page.document)
  detached.isConnected = false
  await page.finish("load")

  page.math.push(new FakeElement("SPAN"))
  mutate()
  uninstall()
  await page.settle()
  assert.deepEqual(page.typeset, [])
})

test("math MathJax rejects links to Wikidot's help until it is removed", async (t) => {
  const page = createPage(t)
  const block = page.createMath("math-equation", { ".merror": 1 })
  const inline = page.createMath("math-inline", { ".merror": 1 })
  const failed = page.createMath("math-inline", { ".MathJax_Error": 1 })
  page.math.push(block, inline, failed)
  const uninstall = installWikidotMath(page.document)
  await page.finish("load")

  const [blockLink] = block.children
  const [inlineLink] = inline.siblings
  const [failedLink] = failed.siblings
  assert.deepEqual(
    [blockLink, inlineLink, failedLink].map((link) => [
      link.tagName,
      link.className,
      link.href,
      link.target,
      link.textContent
    ]),
    ["math-equation-error", "inline-math-error", "inline-math-error"].map((name) => [
      "a",
      name,
      "https://www.wikidot.com/doc:math",
      "_blank",
      "?"
    ])
  )
  assert.equal(page.hovertips.children.length, 3)
  assert.deepEqual(page.hovertips.children[0].children[0].children, [
    "The equation has not been processed correctly. Click to learn more."
  ])

  block.isConnected = false
  mutate()
  assert.deepEqual([blockLink.removed, inlineLink.removed], [true, false])
  uninstall()
  assert.equal(inlineLink.removed, true)
  assert.equal(
    page.hovertips.children.every((tip) => tip.removed),
    true
  )
})

test("valid math and undefined commands get no help link", async (t) => {
  const page = createPage(t)
  const valid = page.createMath("math-equation")
  const undefinedCommand = page.createMath("math-inline", { "span.mtext": 1 })
  page.math.push(valid, undefinedCommand)
  installWikidotMath(page.document)
  await page.finish("load")
  assert.deepEqual(page.typeset, [valid, undefinedCommand])
  assert.deepEqual([valid.children, undefinedCommand.siblings], [[], []])
  assert.equal(page.hovertips.children.length, 0)
})

test("rejected math that goes away while being typeset gets no help link", async (t) => {
  const page = createPage(t)
  const removed = page.createMath("math-inline", { ".merror": 1 })
  const uninstalled = page.createMath("math-inline", { ".merror": 1 })
  page.math.push(removed, uninstalled)
  const uninstall = installWikidotMath(page.document)
  page.onTypeset.push(() => (removed.isConnected = false), uninstall)
  await page.finish("load")
  assert.deepEqual(page.typeset, [removed, uninstalled])
  assert.deepEqual([removed.siblings, uninstalled.siblings], [[], []])
  assert.equal(page.hovertips.children.length, 0)
})
