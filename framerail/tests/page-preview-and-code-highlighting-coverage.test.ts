import assert from "node:assert/strict"
import { after, before, describe, test } from "node:test"

import Prism from "prismjs"

import {
  copyWikijumpCodeBlock,
  highlightWikidotCodeBlock,
  highlightWikidotCodeBlocks,
  highlightWikidotCodeSource,
  observeWikidotCodeBlocks,
  prepareWikijumpCodeCopies,
  replaceWikidotCodeHtml
} from "../src/lib/wikidot/wikidot-code-highlighting.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
let preview!: typeof import("../src/lib/page-preview.ts")

type Listener = (event: Event) => void

class FakeClassList {
  private readonly values = new Set<string>()

  constructor(value = "") {
    this.add(...value.split(/\s+/u).filter(Boolean))
  }

  add(...values: string[]) {
    values.forEach((value) => this.values.add(value))
  }

  remove(...values: string[]) {
    values.forEach((value) => this.values.delete(value))
  }

  contains(value: string) {
    return this.values.has(value)
  }

  [Symbol.iterator]() {
    return this.values[Symbol.iterator]()
  }

  toString() {
    return [...this.values].join(" ")
  }
}

class FakeElement extends EventTarget {
  readonly children: FakeElement[] = []
  readonly childNodes: unknown[] = []
  readonly classList: FakeClassList
  readonly dataset: Record<string, string> = {}
  readonly ownerDocument: FakeDocument
  readonly style: Record<string, string> = {}
  parentElement: FakeElement | null = null
  innerHTML = ""
  private text = ""
  private readonly attributes = new Map<string, string>()
  tagName: string

  constructor(ownerDocument: FakeDocument, tagName = "div", className = "", text = "") {
    super()
    this.ownerDocument = ownerDocument
    this.tagName = tagName.toLowerCase()
    this.classList = new FakeClassList(className)
    this.text = text
  }

  get textContent() {
    return this.text
  }

  set textContent(value: string | null) {
    this.text = value ?? ""
  }

  append(...nodes: FakeElement[]) {
    nodes.forEach((node) => {
      node.parentElement = this
      this.children.push(node)
    })
  }

  replaceChildren(...nodes: unknown[]) {
    this.children.length = 0
    this.childNodes.splice(0, this.childNodes.length, ...nodes)
    this.innerHTML = nodes
      .map((node) => (node as { textContent?: string }).textContent ?? "")
      .join("")
  }

  remove() {
    const index = this.parentElement?.children.indexOf(this) ?? -1
    if (index >= 0) this.parentElement?.children.splice(index, 1)
    this.parentElement = null
  }

  select() {
    return undefined
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, value)
    if (name === "class") {
      this.classList.add(...value.split(/\s+/u).filter(Boolean))
    }
    if (name.startsWith("data-")) {
      const key = name
        .slice(5)
        .replace(/-([a-z])/g, (_match, letter: string) => letter.toUpperCase())
      this.dataset[key] = value
    }
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  hasAttribute(name: string) {
    return this.attributes.has(name)
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
    if (name.startsWith("data-")) {
      const key = name
        .slice(5)
        .replace(/-([a-z])/g, (_match, letter: string) => letter.toUpperCase())
      delete this.dataset[key]
    }
  }

  matches(selector: string) {
    return selector.split(",").some((part) => this.matchesOne(part.trim()))
  }

  private matchesOne(selector: string) {
    if (selector === "wj-code-copy") return this.tagName === "wj-code-copy"
    if (selector === "wj-code.wj-code") {
      return this.tagName === "wj-code" && this.classList.contains("wj-code")
    }
    if (selector === ".code[data-wj-language]") {
      return this.classList.contains("code") && this.hasAttribute("data-wj-language")
    }
    if (selector === "wj-code-copy") return this.tagName === "wj-code-copy"
    if (selector.startsWith(".")) return this.classList.contains(selector.slice(1))
    return this.tagName === selector.toLowerCase()
  }

  closest(selector: string): FakeElement | null {
    if (this.matches(selector)) return this
    let current = this.parentElement
    while (current) {
      if (current.matches(selector)) return current
      current = current.parentElement
    }
    return null
  }

  querySelector<T extends FakeElement = FakeElement>(selector: string): T | null {
    return this.querySelectorAll<T>(selector)[0] ?? null
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const descendants: FakeElement[] = []
    const visit = (node: FakeElement) => {
      node.children.forEach((child) => {
        descendants.push(child)
        visit(child)
      })
    }
    visit(this)
    if (selector === "pre > code") {
      return descendants.filter(
        (node) => node.tagName === "code" && node.parentElement?.tagName === "pre"
      ) as T[]
    }
    return descendants.filter((node) => node.matches(selector)) as T[]
  }
}

class FakeDocument extends EventTarget {
  readonly body: FakeElement
  readonly documentElement: FakeElement
  readonly listeners = new Map<string, Set<Listener>>()
  readyState: DocumentReadyState = "complete"
  execCommandResult = true

  constructor() {
    super()
    this.body = new FakeElement(this, "body")
    this.documentElement = new FakeElement(this, "html")
    this.documentElement.append(this.body)
  }

  createElement(tagName: string) {
    return new FakeElement(this, tagName)
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string) {
    return this.documentElement.querySelectorAll<T>(selector)
  }

  addEventListener(
    type: string,
    listener: Listener,
    options?: AddEventListenerOptions | boolean
  ) {
    super.addEventListener(type, listener as EventListener, options)
    const listeners = this.listeners.get(type) ?? new Set<Listener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(
    type: string,
    listener: Listener,
    options?: EventListenerOptions | boolean
  ) {
    super.removeEventListener(type, listener as EventListener, options)
    this.listeners.get(type)?.delete(listener)
  }

  emit(type: string, event: Event) {
    this.listeners.get(type)?.forEach((listener) => listener(event))
  }

  execCommand(command: string) {
    assert.equal(command, "copy")
    return this.execCommandResult
  }
}

class FakeMutationObserver {
  static instances: FakeMutationObserver[] = []
  readonly callback: (records: MutationRecord[]) => void
  disconnected = false

  constructor(callback: (records: MutationRecord[]) => void) {
    this.callback = callback
    FakeMutationObserver.instances.push(this)
  }

  observe() {
    return undefined
  }

  disconnect() {
    this.disconnected = true
  }
}

const documentObject = new FakeDocument()
const timerCallbacks = new Map<number, () => void>()
let nextTimer = 1
const windowObject = {
  setTimeout(callback: () => void) {
    const id = nextTimer++
    timerCallbacks.set(id, callback)
    return id
  },
  clearTimeout(id: number) {
    timerCallbacks.delete(id)
  }
}

const makeCodeBlock = (
  language: string | null,
  source: string,
  className = "wj-code"
) => {
  const block = new FakeElement(documentObject, "wj-code", className)
  if (language !== null) block.dataset.wjLanguage = language
  const pre = new FakeElement(documentObject, "pre")
  const code = new FakeElement(documentObject, "code", "", source)
  pre.append(code)
  block.append(pre)
  return { block, code }
}

const installDom = () => {
  const originals = new Map<string, PropertyDescriptor | undefined>()
  for (const [name, value] of Object.entries({
    Element: FakeElement,
    HTMLElement: FakeElement,
    Document: FakeDocument,
    MutationObserver: FakeMutationObserver,
    document: documentObject,
    window: windowObject
  })) {
    originals.set(name, Object.getOwnPropertyDescriptor(globalThis, name))
    Object.defineProperty(globalThis, name, { configurable: true, value })
  }
  const navigatorDescriptor = Object.getOwnPropertyDescriptor(globalThis, "navigator")
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { clipboard: undefined }
  })
  const domParserDescriptor = Object.getOwnPropertyDescriptor(globalThis, "DOMParser")
  class TestDOMParser {
    parseFromString(html: string) {
      return { body: { childNodes: [{ textContent: html }] } } as unknown as Document
    }
  }
  Object.defineProperty(globalThis, "DOMParser", {
    configurable: true,
    value: TestDOMParser
  })
  return () => {
    for (const [name, descriptor] of originals) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor)
      else Reflect.deleteProperty(globalThis, name)
    }
    if (navigatorDescriptor) {
      Object.defineProperty(globalThis, "navigator", navigatorDescriptor)
    } else {
      Reflect.deleteProperty(globalThis, "navigator")
    }
    if (domParserDescriptor) {
      Object.defineProperty(globalThis, "DOMParser", domParserDescriptor)
    } else {
      Reflect.deleteProperty(globalThis, "DOMParser")
    }
  }
}

describe("page preview extraction", () => {
  before(async () => {
    preview = await import("../src/lib/page-preview.ts")
  })

  test("extracts text, entities, truncation, and safe thumbnails", () => {
    assert.equal(preview.extractPlainTextExcerpt(""), "")
    assert.equal(
      preview.extractPlainTextExcerpt(
        "<style>hide</style><!-- comment --><script>x()</script><noscript>n</noscript><svg>v</svg><p>A &amp; B &#65; &#31; &#x41;</p>"
      ),
      "A & B A &#x41;"
    )
    assert.equal(preview.extractPlainTextExcerpt("one two three four", 9), "one two…")
    assert.equal(preview.extractPlainTextExcerpt("abcdefghijk", 5), "abcde…")
    assert.equal(preview.extractPlainTextExcerpt("abcdef", 0), "…")

    assert.equal(preview.extractThumbnailFromHtml(""), null)
    assert.deepEqual(
      preview.extractThumbnailFromHtml(
        '<img><img alt="missing source"><img src="javascript:bad" /><img src="//cdn.example/x" /><img src="/local.png" alt="Local &amp; art" />'
      ),
      { src: "/local.png", alt: "Local & art" }
    )
    assert.deepEqual(
      preview.extractThumbnailFromHtml(
        "<img src='https://cdn.example/x.png' alt='quoted'>"
      ),
      { src: "https://cdn.example/x.png", alt: "quoted" }
    )
    assert.deepEqual(
      preview.extractThumbnailFromHtml(
        "<img src=http://cdn.example/x.png><img src=ftp://bad>"
      ),
      { src: "http://cdn.example/x.png", alt: "" }
    )
    assert.equal(preview.extractThumbnailFromHtml('<img src="ftp://bad">'), null)

    assert.deepEqual(
      preview.extractPagePreviewSummary({
        slug: "///article",
        title: "  ",
        compiledBodyHtml: "<p>body</p>"
      }),
      {
        slug: "article",
        title: "article",
        url: "/article",
        excerpt: "body",
        thumbnail: null
      }
    )
  })

  test("normalizes slug parameters and extracts eligible hrefs", () => {
    assert.equal(preview.normalizePreviewSlugParam(null), null)
    assert.equal(preview.normalizePreviewSlugParam(undefined), null)
    assert.equal(preview.normalizePreviewSlugParam("  ///scp-173  "), "scp-173")
    assert.equal(preview.normalizePreviewSlugParam(""), null)
    assert.equal(preview.normalizePreviewSlugParam(".".repeat(257)), null)
    for (const invalid of ["a..b", "a b", "a?b", "a#b", "a\\b", "a\u0000b", "a\u007fb"]) {
      assert.equal(preview.normalizePreviewSlugParam(invalid), null)
    }
    assert.equal(preview.extractPreviewSlugFromHref(null, "https://wiki.test"), null)
    assert.equal(
      preview.extractPreviewSlugFromHref(" /one//two/ ", "https://wiki.test"),
      "one"
    )
    assert.equal(
      preview.extractPreviewSlugFromHref("/scp%2D173/details", "https://wiki.test"),
      "scp-173"
    )
    assert.equal(preview.extractPreviewSlugFromHref("/", "https://wiki.test"), null)
    assert.equal(
      preview.extractPreviewSlugFromHref("/%E0%A4%A", "https://wiki.test"),
      null
    )
    assert.equal(
      preview.extractPreviewSlugFromHref("/-/login", "https://wiki.test"),
      null
    )
  })

  test("gates link previews on anchor context and article eligibility", () => {
    const anchor = new FakeElement(documentObject, "a")
    anchor.setAttribute("href", "/article")
    anchor.dataset.href = "/article"
    Object.defineProperty(anchor, "href", {
      configurable: true,
      value: "https://wiki.test/article"
    })
    const content = new FakeElement(documentObject, "div", "page-content-container")
    content.append(anchor)
    assert.equal(
      preview.isLinkPreviewEligible(
        anchor as unknown as HTMLAnchorElement,
        "https://wiki.test"
      ),
      true
    )
    anchor.setAttribute("data-no-preview", "")
    assert.equal(
      preview.isLinkPreviewEligible(
        anchor as unknown as HTMLAnchorElement,
        "https://wiki.test"
      ),
      false
    )
    anchor.removeAttribute("data-no-preview")
    const printUser = new FakeElement(documentObject, "span", "printuser")
    printUser.append(anchor)
    assert.equal(
      preview.isLinkPreviewEligible(
        anchor as unknown as HTMLAnchorElement,
        "https://wiki.test"
      ),
      false
    )
    const outside = new FakeElement(documentObject, "a")
    Object.defineProperty(outside, "href", {
      configurable: true,
      value: "https://wiki.test/article"
    })
    assert.equal(
      preview.isLinkPreviewEligible(
        outside as unknown as HTMLAnchorElement,
        "https://wiki.test"
      ),
      false
    )
  })
})

describe("Wikidot code highlighting", () => {
  let restore: (() => void) | undefined
  before(() => {
    restore = installDom()
    documentObject.body.children.length = 0
    FakeMutationObserver.instances.length = 0
  })
  after(() => restore?.())

  test("handles source limits, aliases, unsupported grammars, and failures", async () => {
    for (const language of ["", "none", "plain", "plaintext", "raw", "text", "txt"]) {
      assert.equal(await highlightWikidotCodeSource("x", language), null)
    }
    assert.equal(await highlightWikidotCodeSource("x", "unknown-language"), null)
    assert.equal(await highlightWikidotCodeSource("x".repeat(100_001), "css"), null)
    assert.equal(
      (await highlightWikidotCodeSource("const x = 1", " JS "))?.language,
      "javascript"
    )
    assert.equal(
      (await highlightWikidotCodeSource("let x: number = 1", "ts"))?.language,
      "typescript"
    )
    assert.equal((await highlightWikidotCodeSource("# hi", "md"))?.language, "markdown")
    assert.equal((await highlightWikidotCodeSource("x", "c++"))?.language, "cpp")
    assert.equal(
      (await highlightWikidotCodeSource("<?php echo 1;", "php"))?.language,
      "php"
    )
    assert.equal(
      (await highlightWikidotCodeSource("const Component = () => <div />", "tsx"))
        ?.language,
      "tsx"
    )
    assert.equal(
      (await highlightWikidotCodeSource("[[div]]text[[/div]]", "wikitext"))?.language,
      "wikitext"
    )
    assert.equal(
      (
        await Promise.all([
          highlightWikidotCodeSource("fn main() {}", "rust"),
          highlightWikidotCodeSource("fn main() {}", "rust")
        ])
      )[0]?.language,
      "rust"
    )

    const originalGrammar = Prism.languages.coveragefunction
    const originalHighlight = Prism.highlight
    Prism.languages.coveragefunction = (() => "") as unknown as Prism.Grammar
    assert.equal(await highlightWikidotCodeSource("x", "coveragefunction"), null)
    Prism.highlight = (() => {
      throw new Error("highlight failure")
    }) as typeof Prism.highlight
    assert.equal(await highlightWikidotCodeSource("x", "css"), null)
    Prism.highlight = originalHighlight
    if (originalGrammar) Prism.languages.coveragefunction = originalGrammar
    else delete Prism.languages.coveragefunction
  })

  test("highlights blocks, retries stale async work, and scans roots", async () => {
    const missing = makeCodeBlock(null, "x")
    await highlightWikidotCodeBlock(missing.block as unknown as HTMLElement)
    const unknown = makeCodeBlock("unknown-language", "x")
    const sameJob = highlightWikidotCodeBlock(unknown.block as unknown as HTMLElement)
    assert.strictEqual(
      highlightWikidotCodeBlock(unknown.block as unknown as HTMLElement),
      sameJob
    )
    await sameJob

    const block = makeCodeBlock("go", "const x = 1")
    const retry = highlightWikidotCodeBlock(block.block as unknown as HTMLElement)
    queueMicrotask(() => {
      block.block.dataset.wjLanguage = "javascript"
    })
    await retry
    assert.match(block.code.innerHTML, /wj-code-/u)

    const classLanguage = makeCodeBlock(null, "const y = 2", "wj-code wj-language-js")
    await highlightWikidotCodeBlock(classLanguage.block as unknown as HTMLElement)
    assert.match(classLanguage.code.innerHTML, /wj-code-/u)

    const unchanged = makeCodeBlock("javascript", "const z = 3")
    await highlightWikidotCodeBlock(unchanged.block as unknown as HTMLElement)
    unchanged.code.innerHTML = "tampered"
    await highlightWikidotCodeBlock(unchanged.block as unknown as HTMLElement)
    assert.notEqual(unchanged.code.innerHTML, "tampered")

    const root = new FakeElement(documentObject, "div")
    root.append(block.block, classLanguage.block)
    await highlightWikidotCodeBlocks(root as unknown as ParentNode)
    await highlightWikidotCodeBlocks(block.block as unknown as ParentNode)
  })

  test("prepares and copies code buttons through clipboard and fallback paths", async () => {
    const { block, code } = makeCodeBlock("javascript", "copy me")
    const button = new FakeElement(documentObject, "wj-code-copy")
    const status = new FakeElement(documentObject, "span", "wj-code-copy-status")
    button.append(status)
    block.append(button)
    const root = new FakeElement(documentObject, "div")
    root.append(block)
    prepareWikijumpCodeCopies(button as unknown as ParentNode)
    prepareWikijumpCodeCopies(root as unknown as ParentNode)
    assert.equal(button.getAttribute("role"), "button")
    assert.equal(button.getAttribute("tabindex"), "0")
    assert.equal(button.getAttribute("aria-label"), "Copy code")
    assert.equal(button.querySelectorAll(".wj-code-copy-status").length, 1)

    let copied = ""
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: { clipboard: { writeText: async (value: string) => (copied = value) } }
    })
    assert.equal(await copyWikijumpCodeBlock(button as unknown as HTMLElement), true)
    assert.equal(copied, code.textContent)
    assert.equal(button.dataset.copyState, "copied")
    const firstTimer = [...timerCallbacks.keys()].at(-1) as number
    timerCallbacks.get(firstTimer)?.()
    assert.equal(button.dataset.copyState, undefined)

    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: {
        clipboard: {
          writeText: async () => {
            throw new Error("clipboard")
          }
        }
      }
    })
    assert.equal(await copyWikijumpCodeBlock(button as unknown as HTMLElement), false)
    assert.equal(button.dataset.copyState, "failed")

    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: { clipboard: undefined }
    })
    assert.equal(await copyWikijumpCodeBlock(button as unknown as HTMLElement), true)
    documentObject.execCommandResult = false
    assert.equal(await copyWikijumpCodeBlock(button as unknown as HTMLElement), false)
    documentObject.execCommandResult = true
    const orphan = new FakeElement(documentObject, "wj-code-copy")
    assert.equal(await copyWikijumpCodeBlock(orphan as unknown as HTMLElement), false)
    assert.ok(timerCallbacks.size > 0)
  })

  test("observes DOM changes, keyboard activation, loading, and disposal", async () => {
    const doc = new FakeDocument()
    const initial = makeCodeBlock("javascript", "const initial = 1")
    doc.documentElement.append(initial.block)
    const button = new FakeElement(doc, "wj-code-copy", "", "")
    initial.block.append(button)
    const previousDocument = (globalThis as unknown as Record<string, unknown>).document
    Object.defineProperty(globalThis, "document", { configurable: true, value: doc })
    const cleanup = observeWikidotCodeBlocks(doc as unknown as Document)
    const secondCleanup = observeWikidotCodeBlocks(doc as unknown as Document)
    const observer = FakeMutationObserver.instances.at(-1)
    assert.ok(observer)
    let prevented = 0
    doc.emit("click", {
      target: button,
      preventDefault: () => (prevented += 1)
    } as unknown as Event)
    doc.emit("keydown", {
      key: "Enter",
      target: button,
      preventDefault: () => (prevented += 1)
    } as unknown as Event)
    doc.emit("keydown", {
      key: " ",
      target: button,
      preventDefault: () => (prevented += 1)
    } as unknown as Event)
    doc.emit("keydown", { key: "Escape", target: button } as unknown as Event)
    doc.emit("click", {
      target: null,
      preventDefault: () => (prevented += 1)
    } as unknown as Event)
    assert.equal(prevented, 3)
    const added = makeCodeBlock("javascript", "const added = 2")
    const wrapper = new FakeElement(doc, "div")
    wrapper.append(added.block)
    const addedButton = new FakeElement(doc, "wj-code-copy")
    const target = new FakeElement(doc, "span")
    const nonElement = { nodeType: 3 }
    observer?.callback([
      {
        target,
        addedNodes: [wrapper, addedButton, nonElement]
      } as unknown as MutationRecord,
      { target: added.code, addedNodes: [] } as unknown as MutationRecord
    ])
    await new Promise((resolve) => setImmediate(resolve))
    assert.ok(added.block)
    cleanup()
    secondCleanup()
    cleanup()
    observer?.callback([])

    doc.readyState = "loading"
    const loadingCleanup = observeWikidotCodeBlocks(doc as unknown as Document)
    doc.dispatchEvent(new Event("DOMContentLoaded"))
    loadingCleanup()
    Object.defineProperty(globalThis, "document", {
      configurable: true,
      value: previousDocument
    })
  })

  test("uses the inert parser replacement helper", () => {
    const code = new FakeElement(documentObject, "code")
    replaceWikidotCodeHtml(code as unknown as HTMLElement, "<span>safe</span>")
    assert.equal(code.childNodes.length, 1)
  })
})

after(() => hooks.deregister())
