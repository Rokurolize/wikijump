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
  style = { display: "" }
  listeners = new Map<string, Listener>()
  tagName: string

  constructor(tagName: string) {
    this.tagName = tagName
  }

  addEventListener(type: string, listener: Listener) {
    this.listeners.set(type, listener)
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
  const window: { MathJax?: unknown } = {}
  const document = {
    defaultView: window,
    documentElement: {},
    head: { append: (script: FakeElement) => scripts.push(script) },
    createElement: (tagName: string) => new FakeElement(tagName),
    querySelectorAll: () => math
  } as unknown as Document
  const hub = {
    Queue(
      [method, , element]: [string, unknown, FakeElement],
      [after, target]: [(element: FakeElement) => void, FakeElement]
    ) {
      assert.equal(method, "Typeset")
      typeset.push(element)
      after(target)
    }
  }
  const settle = () => new Promise((resolve) => setImmediate(resolve))
  const finish = async (type: "load" | "error") => {
    if (type === "load") window.MathJax = { Hub: hub }
    scripts.at(-1)?.listeners.get(type)?.()
    await settle()
  }
  return { document, finish, math, scripts, settle, typeset, window }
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
