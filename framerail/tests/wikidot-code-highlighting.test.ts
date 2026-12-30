import assert from "node:assert/strict"
import { after, test } from "node:test"

import {
  highlightWikidotCodeSource,
  replaceWikidotCodeHtml
} from "../src/lib/wikidot/wikidot-code-highlighting.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
after(() => hooks.deregister())

test("highlights CSS using the existing Wikijump token class contract", async () => {
  const highlighted = await highlightWikidotCodeSource(
    "#header h2 span { color: red; }",
    "css"
  )

  assert.equal(highlighted?.language, "css")
  assert.match(highlighted?.html ?? "", /wj-code-token/)
  assert.match(highlighted?.html ?? "", /wj-code-selector/)
  assert.match(highlighted?.html ?? "", /wj-code-property/)
})

test("loads optional grammars and normalizes common aliases", async () => {
  const highlighted = await highlightWikidotCodeSource(
    "def greet():\n    return True",
    "py"
  )

  assert.equal(highlighted?.language, "python")
  assert.match(highlighted?.html ?? "", /wj-code-keyword/)
  assert.match(highlighted?.html ?? "", /wj-code-boolean/)
})

test("highlights wikitext constructs and resolves all wikitext aliases", async () => {
  const source = [
    '[[div class="panel"]]',
    "+ Heading **bold** //italic//",
    "%%page_name%% {$sidebar} [[[scp-001|link]]]",
    "[!-- hidden --]",
    "[[/div]]"
  ].join("\n")

  for (const requestedLanguage of ["wikitext", "wikidot", "wikijump"]) {
    const highlighted = await highlightWikidotCodeSource(source, requestedLanguage)
    assert.equal(highlighted?.language, "wikitext")
    const html = highlighted?.html ?? ""
    assert.match(html, /wj-code-block-name/)
    assert.match(html, /wj-code-attr-name/)
    assert.match(html, /wj-code-heading/)
    assert.match(html, /wj-code-formatting/)
    assert.match(html, /wj-code-variable/)
    assert.match(html, /wj-code-link-triple/)
    assert.match(html, /wj-code-comment/)
  }
})

test("escapes source markup before inserting highlighted HTML", async () => {
  const highlighted = await highlightWikidotCodeSource(
    "<script>alert(1)</script>",
    "html"
  )

  assert.doesNotMatch(highlighted?.html ?? "", /<\/?script/i)
  assert.match(highlighted?.html ?? "", /&lt;/)
})

test("replaces highlighted markup through an inert parsed document", () => {
  const firstNode = { name: "first" }
  const secondNode = { name: "second" }
  const parserCalls: [string, DOMParserSupportedType][] = []
  const replacementCalls: unknown[][] = []
  const originalDescriptor = Object.getOwnPropertyDescriptor(globalThis, "DOMParser")

  class FakeDOMParser {
    parseFromString(html: string, type: DOMParserSupportedType): Document {
      parserCalls.push([html, type])
      return {
        body: { childNodes: [firstNode, secondNode] }
      } as unknown as Document
    }
  }

  Object.defineProperty(globalThis, "DOMParser", {
    configurable: true,
    value: FakeDOMParser
  })

  try {
    const code = {
      replaceChildren(...nodes: unknown[]) {
        replacementCalls.push(nodes)
      }
    } as unknown as HTMLElement

    replaceWikidotCodeHtml(code, '<span class="wj-code-token">safe</span>')

    assert.deepEqual(parserCalls, [
      ['<span class="wj-code-token">safe</span>', "text/html"]
    ])
    assert.deepEqual(replacementCalls, [[firstNode, secondNode]])
  } finally {
    if (originalDescriptor) {
      Object.defineProperty(globalThis, "DOMParser", originalDescriptor)
    } else {
      Reflect.deleteProperty(globalThis, "DOMParser")
    }
  }
})

test("keeps every pre-existing optional language loadable", async () => {
  const languages = [
    "bash",
    "c",
    "cpp",
    "csharp",
    "diff",
    "docker",
    "go",
    "ini",
    "java",
    "json",
    "jsx",
    "latex",
    "less",
    "lua",
    "markdown",
    "php",
    "powershell",
    "python",
    "ruby",
    "rust",
    "scss",
    "sql",
    "toml",
    "tsx",
    "typescript",
    "yaml"
  ]

  for (const language of languages) {
    const highlighted = await highlightWikidotCodeSource("x", language)
    assert.equal(highlighted?.language, language)
  }
})

test("leaves unknown and oversized source as DOM text", async () => {
  assert.equal(
    await highlightWikidotCodeSource("<script>alert(1)</script>", "unknown"),
    null
  )
  assert.equal(await highlightWikidotCodeSource("x".repeat(100_001), "css"), null)
})

test("observes an element root with one initial highlight scan", async () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const originals = {
    Element: globals.Element,
    Document: globals.Document,
    HTMLElement: globals.HTMLElement,
    MutationObserver: globals.MutationObserver
  }
  let observerCallback: ((records: unknown[]) => void) | undefined
  class FakeElement {
    ownerDocument = documentObject
    querySelectorAll() {
      return []
    }
    matches() {
      return false
    }
    closest() {
      return null
    }
  }
  const documentObject = {
    readyState: "complete",
    addEventListener() {
      return undefined
    }
  }
  class FakeDocument {}
  class FakeMutationObserver {
    constructor(callback: (records: unknown[]) => void) {
      observerCallback = callback
    }
    observe() {
      return undefined
    }
    disconnect() {
      return undefined
    }
  }
  Object.assign(globals, {
    Element: FakeElement,
    Document: FakeDocument,
    HTMLElement: FakeElement,
    MutationObserver: FakeMutationObserver
  })
  try {
    const { observeWikidotCodeBlocks } =
      await import("../src/lib/wikidot/wikidot-code-highlighting.ts")
    const root = new FakeElement()
    const stop = observeWikidotCodeBlocks(root as unknown as HTMLElement)
    assert.equal(typeof observerCallback, "function")
    observerCallback?.([{ target: root, addedNodes: [new FakeElement()] }])
    stop()
  } finally {
    Object.assign(globals, originals)
  }
})

test("defers the initial document scan until DOMContentLoaded", async () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const originals = {
    Element: globals.Element,
    Document: globals.Document,
    MutationObserver: globals.MutationObserver
  }
  let readyListener: (() => void) | undefined
  class FakeElement {
    ownerDocument!: FakeDocument
    querySelectorAll() {
      return []
    }
    matches() {
      return false
    }
    closest() {
      return null
    }
  }
  class FakeDocument {
    documentElement = new FakeElement()
    readyState = "loading"
    querySelectorAll() {
      return []
    }
    addEventListener(_type: string, listener: () => void) {
      readyListener = listener
    }
  }
  class FakeMutationObserver {
    observe() {}
    disconnect() {}
  }
  const documentObject = new FakeDocument()
  documentObject.documentElement.ownerDocument = documentObject
  Object.assign(globals, {
    Element: FakeElement,
    Document: FakeDocument,
    HTMLElement: FakeElement,
    MutationObserver: FakeMutationObserver
  })
  try {
    const { observeWikidotCodeBlocks } =
      await import("../src/lib/wikidot/wikidot-code-highlighting.ts")
    const stop = observeWikidotCodeBlocks(documentObject as unknown as Document)
    assert.equal(typeof readyListener, "function")
    readyListener?.()
    stop()
  } finally {
    Object.assign(globals, originals)
  }
})

test("shares copy listeners, tears them down after the last observer, and clears timers", async () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const originals = {
    Element: globals.Element,
    Document: globals.Document,
    HTMLElement: globals.HTMLElement,
    MutationObserver: globals.MutationObserver,
    window: globals.window,
    document: globals.document
  }
  const listeners = new Map<string, Set<(event: Event) => void>>()
  let clearTimeoutCalls = 0
  let mutationCallback: ((records: unknown[]) => void) | undefined
  let disconnectCalls = 0
  class FakeElement {
    ownerDocument!: FakeDocument
    children: FakeElement[] = []
    classList = {
      add() {},
      remove() {}
    }
    dataset: Record<string, string> = {}
    textContent = "copied text"
    copyStatus = { textContent: "" }
    querySelector<T>() {
      return this.copyStatus as T
    }
    querySelectorAll<T>(selector?: string) {
      return (selector === "wj-code-copy" ? this.children : []) as T[]
    }
    matches(selector: string) {
      return selector === "wj-code-copy"
    }
    closest(selector: string) {
      if (selector === "wj-code-copy") return this
      if (selector === "wj-code") {
        return { querySelector: () => ({ textContent: "copied text" }) }
      }
      return null
    }
    hasAttribute() {
      return true
    }
    append() {}
    setAttribute() {}
    removeAttribute() {}
  }
  class FakeDocument {
    documentElement = new FakeElement()
    readyState = "complete"
    constructor() {
      this.documentElement.ownerDocument = this
    }
    addEventListener(type: string, listener: (event: Event) => void) {
      const entries = listeners.get(type) ?? new Set()
      entries.add(listener)
      listeners.set(type, entries)
    }
    removeEventListener(type: string, listener: (event: Event) => void) {
      listeners.get(type)?.delete(listener)
    }
    querySelectorAll<T>() {
      return [] as T[]
    }
    createElement() {
      return new FakeElement()
    }
  }
  class FakeMutationObserver {
    constructor(callback: (records: unknown[]) => void) {
      mutationCallback = callback
    }
    observe() {}
    disconnect() {
      disconnectCalls += 1
    }
  }
  const documentObject = new FakeDocument()
  const button = new FakeElement()
  const timerApi = {
    setTimeout: () => 17,
    clearTimeout: () => {
      clearTimeoutCalls += 1
    }
  }
  Object.assign(globals, {
    Element: FakeElement,
    Document: FakeDocument,
    HTMLElement: FakeElement,
    MutationObserver: FakeMutationObserver,
    window: timerApi
  })
  globals.document = documentObject
  const navigatorDescriptor = Object.getOwnPropertyDescriptor(globalThis, "navigator")
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { clipboard: { writeText: async () => {} } }
  })
  try {
    const { observeWikidotCodeBlocks } =
      await import("../src/lib/wikidot/wikidot-code-highlighting.ts")
    const root = new FakeElement()
    root.ownerDocument = documentObject
    root.children.push(button)
    const first = observeWikidotCodeBlocks(root as unknown as HTMLElement)
    const second = observeWikidotCodeBlocks(root as unknown as HTMLElement)
    assert.equal(listeners.get("click")?.size, 1)
    let prevented = 0
    listeners.get("click")?.forEach((listener) =>
      listener({
        target: button,
        preventDefault: () => (prevented += 1)
      } as unknown as Event)
    )
    assert.equal(prevented, 1)
    listeners.get("keydown")?.forEach((listener) =>
      listener({
        key: "Enter",
        target: button,
        preventDefault: () => (prevented += 1)
      } as unknown as Event)
    )
    assert.equal(prevented, 2)
    await new Promise((resolve) => setImmediate(resolve))
    first()
    first()
    assert.equal(disconnectCalls, 1)
    assert.equal(listeners.get("click")?.size, 1)
    second()
    assert.equal(disconnectCalls, 2)
    assert.equal(listeners.get("click")?.size, 0)
    assert.equal(clearTimeoutCalls, 2)
    mutationCallback?.([])
  } finally {
    Object.assign(globals, originals)
    if (navigatorDescriptor) {
      Object.defineProperty(globalThis, "navigator", navigatorDescriptor)
    } else {
      Reflect.deleteProperty(globalThis, "navigator")
    }
  }
})

test("removes a pending DOMContentLoaded listener before it can scan", async () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const originals = {
    Element: globals.Element,
    Document: globals.Document,
    HTMLElement: globals.HTMLElement,
    MutationObserver: globals.MutationObserver
  }
  const listeners = new Map<string, (event: Event) => void>()
  let disconnectCalls = 0
  class FakeElement {
    ownerDocument!: FakeDocument
    querySelectorAll() {
      return []
    }
    matches() {
      return false
    }
    closest() {
      return null
    }
  }
  class FakeDocument {
    documentElement = new FakeElement()
    readyState = "loading"
    constructor() {
      this.documentElement.ownerDocument = this
    }
    addEventListener(type: string, listener: (event: Event) => void) {
      listeners.set(type, listener)
    }
    removeEventListener(type: string, listener: (event: Event) => void) {
      if (listeners.get(type) === listener) listeners.delete(type)
    }
    querySelectorAll() {
      return []
    }
  }
  class FakeMutationObserver {
    observe() {}
    disconnect() {
      disconnectCalls += 1
    }
  }
  const documentObject = new FakeDocument()
  Object.assign(globals, {
    Element: FakeElement,
    Document: FakeDocument,
    HTMLElement: FakeElement,
    MutationObserver: FakeMutationObserver
  })
  try {
    const { observeWikidotCodeBlocks } =
      await import("../src/lib/wikidot/wikidot-code-highlighting.ts")
    const stop = observeWikidotCodeBlocks(documentObject as unknown as Document)
    assert.equal(typeof listeners.get("DOMContentLoaded"), "function")
    stop()
    assert.equal(listeners.has("DOMContentLoaded"), false)
    listeners.get("DOMContentLoaded")?.({} as Event)
    assert.equal(disconnectCalls, 1)
  } finally {
    Object.assign(globals, originals)
  }
})

test("ignores keydown activations that are not Enter or space on a copy button", async () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const originals = {
    Element: globals.Element,
    Document: globals.Document,
    HTMLElement: globals.HTMLElement,
    MutationObserver: globals.MutationObserver
  }
  const listeners = new Map<string, Set<(event: Event) => void>>()
  class FakeElement {
    ownerDocument!: FakeDocument
    querySelectorAll() {
      return []
    }
    matches() {
      return false
    }
    closest() {
      return null
    }
  }
  class FakeDocument {
    documentElement = new FakeElement()
    readyState = "complete"
    constructor() {
      this.documentElement.ownerDocument = this
    }
    addEventListener(type: string, listener: (event: Event) => void) {
      const entries = listeners.get(type) ?? new Set()
      entries.add(listener)
      listeners.set(type, entries)
    }
    removeEventListener(type: string, listener: (event: Event) => void) {
      listeners.get(type)?.delete(listener)
    }
    querySelectorAll() {
      return []
    }
  }
  class FakeMutationObserver {
    observe() {}
    disconnect() {}
  }
  const documentObject = new FakeDocument()
  Object.assign(globals, {
    Element: FakeElement,
    Document: FakeDocument,
    HTMLElement: FakeElement,
    MutationObserver: FakeMutationObserver
  })
  try {
    const { observeWikidotCodeBlocks } =
      await import("../src/lib/wikidot/wikidot-code-highlighting.ts")
    const root = new FakeElement()
    root.ownerDocument = documentObject
    const stop = observeWikidotCodeBlocks(root as unknown as HTMLElement)
    assert.equal(listeners.get("keydown")?.size, 1)
    let prevented = 0
    const target = new FakeElement()
    const dispatchKeydown = (key: string) =>
      listeners.get("keydown")?.forEach((listener) =>
        listener({
          key,
          target,
          preventDefault: () => (prevented += 1)
        } as unknown as Event)
      )
    dispatchKeydown("Escape")
    dispatchKeydown(" ")
    assert.equal(prevented, 0)
    stop()
    assert.equal(listeners.get("keydown")?.size, 0)
  } finally {
    Object.assign(globals, originals)
  }
})
