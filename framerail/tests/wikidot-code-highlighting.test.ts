import assert from "node:assert/strict"
import test from "node:test"

import {
  highlightWikidotCodeSource,
  replaceWikidotCodeHtml
} from "../src/lib/wikidot/wikidot-code-highlighting.ts"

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
