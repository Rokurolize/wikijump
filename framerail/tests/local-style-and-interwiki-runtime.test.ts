import { strict as assert } from "node:assert"
import { describe, it } from "node:test"

import {
  DEFAULT_LOCAL_STYLE_STATE,
  LOCAL_STYLE_ELEMENT_ID,
  LOCAL_STYLE_STORAGE_KEY,
  MAX_LOCAL_CUSTOM_CSS_BYTES,
  applyLocalStyleToDocument,
  loadLocalStyleState,
  normalizeLocalStyleState,
  resetLocalStyleState,
  resolveEffectiveLocalStyle,
  sanitizeLocalCss,
  saveLocalStyleState
} from "../src/lib/local-style-picker.ts"
import { installWikidotInterwikiStyleRuntime } from "../src/lib/wikidot/wikidot-interwiki-style-runtime.ts"

describe("local style picker", () => {
  it("sanitizes CSS, truncates oversized input, and normalizes invalid values", () => {
    assert.equal(sanitizeLocalCss("body { color: red }"), "body { color: red }")
    assert.equal(sanitizeLocalCss("a</STYLE><b></styleX>"), "a><b>X>")
    assert.equal(
      sanitizeLocalCss("x".repeat(MAX_LOCAL_CUSTOM_CSS_BYTES + 3)).length,
      MAX_LOCAL_CUSTOM_CSS_BYTES
    )
    assert.deepEqual(normalizeLocalStyleState(null), {
      preset: "default",
      customCss: "",
      siteOverrides: {}
    })
    assert.deepEqual(normalizeLocalStyleState(42), {
      preset: "default",
      customCss: "",
      siteOverrides: {}
    })
    assert.deepEqual(normalizeLocalStyleState({ preset: "dark-mode", customCss: 1 }), {
      preset: "dark-mode",
      customCss: "",
      siteOverrides: {}
    })
  })

  it("keeps only valid site override fields and ignores unsafe keys", () => {
    const input = JSON.parse(
      '{"siteOverrides":{"__proto__":{"preset":"dark-mode"},"constructor":{"preset":"high-contrast"},"prototype":null,"empty":{},"bad":null,"good":{"preset":"compact","customCss":"x</style>"},"cssOnly":{"customCss":" body {} "},"presetOnly":{"preset":"default"},"unknown":{"preset":"missing","customCss":3}}}'
    )
    const normalized = normalizeLocalStyleState(input)
    assert.deepEqual(normalized.siteOverrides, {
      good: { preset: "compact", customCss: "x>" },
      cssOnly: { customCss: " body {} " },
      presetOnly: { preset: "default" }
    })
    assert.equal(Object.getPrototypeOf(normalized.siteOverrides), Object.prototype)
  })

  it("loads, saves, and resets state through storage failure and success paths", () => {
    const values = new Map<string, string>()
    const storage = {
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => values.set(key, value),
      removeItem: (key: string) => values.delete(key)
    }
    assert.deepEqual(loadLocalStyleState(), DEFAULT_LOCAL_STYLE_STATE)
    assert.deepEqual(loadLocalStyleState(null), DEFAULT_LOCAL_STYLE_STATE)
    assert.deepEqual(loadLocalStyleState(storage), DEFAULT_LOCAL_STYLE_STATE)
    const saved = saveLocalStyleState(
      { preset: "high-contrast", customCss: "p{}", siteOverrides: {} },
      storage
    )
    assert.deepEqual(saved, {
      preset: "high-contrast",
      customCss: "p{}",
      siteOverrides: {}
    })
    assert.equal(values.has(LOCAL_STYLE_STORAGE_KEY), true)
    assert.deepEqual(loadLocalStyleState(storage), saved)
    values.set(LOCAL_STYLE_STORAGE_KEY, "not-json")
    assert.deepEqual(loadLocalStyleState(storage), DEFAULT_LOCAL_STYLE_STATE)
    const throwingStorage = {
      getItem: () => {
        throw new Error("read failure")
      },
      setItem: () => {
        throw new Error("write failure")
      },
      removeItem: () => {
        throw new Error("remove failure")
      }
    }
    assert.deepEqual(loadLocalStyleState(throwingStorage), DEFAULT_LOCAL_STYLE_STATE)
    assert.throws(() => saveLocalStyleState(DEFAULT_LOCAL_STYLE_STATE, throwingStorage))
    assert.throws(() => resetLocalStyleState(throwingStorage))
    assert.deepEqual(resetLocalStyleState(), DEFAULT_LOCAL_STYLE_STATE)
    assert.deepEqual(resetLocalStyleState(storage), DEFAULT_LOCAL_STYLE_STATE)
    assert.equal(values.has(LOCAL_STYLE_STORAGE_KEY), false)
  })

  it("resolves presets and custom CSS for global and site-specific state", () => {
    const state = normalizeLocalStyleState({
      preset: "dark-mode",
      customCss: "  body { color: white }  ",
      siteOverrides: {
        compact: { preset: "compact", customCss: " .extra {} " },
        empty: {}
      }
    })
    const global = resolveEffectiveLocalStyle(state)
    assert.equal(global.preset, "dark-mode")
    assert.match(global.css, /color-scheme: dark/u)
    assert.match(global.css, /body \{ color: white \}/u)
    const compact = resolveEffectiveLocalStyle(state, "compact")
    assert.deepEqual(compact, {
      preset: "compact",
      css: "#page-content { line-height: 1.38 !important; font-size: 94% !important; }\n.extra {}"
    })
    const empty = resolveEffectiveLocalStyle(state, "empty")
    assert.equal(empty.preset, "dark-mode")
    const invalid = resolveEffectiveLocalStyle(
      { preset: "unknown" as "default", customCss: "  ", siteOverrides: {} },
      null
    )
    assert.deepEqual(invalid, { preset: "default", css: "" })
  })

  it("applies, updates, removes, and skips local style elements", () => {
    const document = new StyleDocument()
    const state = normalizeLocalStyleState({ preset: "compact", customCss: "body{}" })
    const css = applyLocalStyleToDocument(document as unknown as Document, state)
    assert.match(css, /#page-content/u)
    const style = document.getElementById(LOCAL_STYLE_ELEMENT_ID)
    assert.ok(style)
    assert.equal(style.textContent, css)
    assert.equal(document.documentElement.getAttribute("data-wj-local-theme"), "compact")
    const updated = applyLocalStyleToDocument(
      document as unknown as Document,
      normalizeLocalStyleState({ preset: "default" })
    )
    assert.equal(updated, "")
    assert.equal(document.getElementById(LOCAL_STYLE_ELEMENT_ID), null)
    assert.equal(document.documentElement.getAttribute("data-wj-local-theme"), null)
    assert.equal(applyLocalStyleToDocument(null, state), css)
    assert.equal(
      applyLocalStyleToDocument(
        { head: null, documentElement: {} } as unknown as Document,
        state
      ),
      css
    )
  })
})

describe("Wikidot interwiki style runtime", () => {
  it("initializes immediately, parses declarations, resolves themes, and orders styles", () => {
    const frame = makeFrame({ readyState: "complete" })
    const localized: string[] = []
    install(frame.window, { siteUrl: "https://site.example" }, (url) => {
      localized.push(url)
      return `localized:${url}`
    })
    assert.equal(frame.window.isInterwikiFrame, true)
    frame.window.requestStyleChange!("priority=3&css=three&theme=theme/unknown")
    frame.window.requestStyleChange!("?priority=1&theme=theme-name&css=one")
    frame.window.requestStyleChange!("?priority=2&theme=part/code/7")
    frame.window.requestStyleChange!("?priority=4&theme=https://cdn.test/four.css")
    frame.window.requestStyleChange!("?priority=5&theme=//cdn.test/five.css")
    frame.window.requestStyleChange!("?priority=6&theme=theme/other")
    frame.window.requestStyleChange!("?priority=7&css=encoded%2Bvalue%20here")
    frame.window.requestStyleChange!("?priority=x&css=rejected")
    assert.deepEqual(
      frame.head
        .styles()
        .slice(1)
        .map((entry) => [entry.tagName, entry.priority, entry.value]),
      [
        ["LINK", "1", "localized:https://site.example/local--code/theme-name/1"],
        ["STYLE", "1", "one"],
        ["LINK", "2", "localized:https://site.example/local--code/part/7"],
        ["STYLE", "3", "three"],
        ["LINK", "4", "localized:https://cdn.test/four.css"],
        ["LINK", "5", "localized://cdn.test/five.css"],
        ["STYLE", "7", "encoded+value here"]
      ]
    )
    assert.deepEqual(localized, [
      "https://site.example/local--code/theme-name/1",
      "https://site.example/local--code/part/7",
      "https://cdn.test/four.css",
      "//cdn.test/five.css"
    ])
  })

  it("deduplicates declarations and handles malformed or empty theme inputs", () => {
    const frame = makeFrame({ readyState: "complete" })
    install(frame.window, { siteUrl: "https://site.example" }, (url) => url)
    frame.window.requestStyleChange!("?priority=1&theme=first.css")
    frame.window.requestStyleChange!("?priority=1&theme=first.css")
    frame.window.requestStyleChange!("?priority=1&css=repeat")
    frame.window.requestStyleChange!("?priority=1&css=repeat")
    frame.window.requestStyleChange!("?priority=1&css=other")
    frame.window.requestStyleChange!("?priority=1&theme=first.css&css=repeat")
    frame.window.requestStyleChange!("?priority=2&theme=bad/path")
    frame.window.requestStyleChange!("?priority=2&theme=/code/2")
    frame.window.requestStyleChange!("?priority=2&theme=code/other/2")
    frame.window.requestStyleChange!("?priority=2&theme=%")
    assert.deepEqual(
      frame.head
        .styles()
        .slice(1)
        .map((entry) => entry.value),
      [
        "https://site.example/local--code/first.css/1",
        "other",
        "repeat",
        "https://site.example/local--code//2"
      ]
    )
    assert.doesNotThrow(() => frame.window.requestStyleChange!("?priority=1&css=%"))
  })

  it("safely rejects an unexpected custom-style element during duplicate checks", () => {
    const frame = makeFrame({ readyState: "complete" })
    const odd = new StyleElement("div")
    odd.setAttribute("class", "custom-style")
    odd.setAttribute("data-priority", "1")
    const querySelectorAll = frame.head.querySelectorAll.bind(frame.head)
    frame.head.querySelectorAll = (selector: string) =>
      selector === "link.custom-style"
        ? [...querySelectorAll(selector), odd]
        : querySelectorAll(selector)
    install(frame.window, { siteUrl: "https://site.example" }, (url) => url)
    frame.window.requestStyleChange!("?priority=1&theme=odd-safe.css")
    assert.equal(
      frame.head.children.some((element) =>
        element.getAttribute("href")?.includes("odd-safe.css")
      ),
      true
    )
  })

  it("covers missing site URLs and every query parser fallback", () => {
    const frame = makeFrame({ readyState: "complete" })
    install(frame.window, { siteUrl: "" }, (url) => url)
    frame.window.requestStyleChange!("?priority=1&theme=theme-name")
    frame.window.requestStyleChange!("?priority=2&theme=bad/path")
    frame.window.requestStyleChange!("?priority=3&css=")
    frame.window.requestStyleChange!("?priority=4&theme=%E0%A4%A")
    frame.window.requestStyleChange!("?priority=5&css=&css=ok")
    assert.deepEqual(
      frame.head
        .styles()
        .slice(1)
        .map((entry) => entry.value),
      ["ok"]
    )
  })

  it("pulls earlier style frames, ignores non-style frames, and rethrows non-DOM errors", () => {
    const frame = makeFrame({
      readyState: "loading",
      siblings: [
        { isStyleFrame: true, location: { search: "?priority=2&css=from-frame" } },
        { isStyleFrame: false, location: { search: "?priority=3&css=ignored" } },
        {
          get isStyleFrame() {
            throw new DOMException("blocked", "SecurityError")
          }
        }
      ]
    })
    install(frame.window, { siteUrl: "https://site.example" }, (url) => url)
    assert.equal(frame.window.isInterwikiFrame, undefined)
    frame.dispatch("DOMContentLoaded")
    assert.equal(frame.window.isInterwikiFrame, true)
    assert.deepEqual(
      frame.head
        .styles()
        .slice(1)
        .map((entry) => entry.value),
      ["from-frame"]
    )

    const broken = makeFrame({
      readyState: "complete",
      siblings: [
        {
          get isStyleFrame() {
            throw new Error("unexpected frame failure")
          }
        }
      ]
    })
    assert.throws(
      () => install(broken.window, { siteUrl: "https://site.example" }, (url) => url),
      /unexpected frame failure/u
    )
  })

  it("holds the document until pending themes load, error, or timeout", () => {
    const frame = makeFrame({
      readyState: "complete",
      siblings: [
        {
          isStyleFrame: true,
          location: { search: "?priority=2&theme=https://cdn.test/a.css" }
        }
      ]
    })
    const events: string[] = []
    frame.window.dispatchEvent = (event) => events.push(event.type)
    frame.window.setTimeout = (callback) => frame.timers.push(callback)
    install(frame.window, { siteUrl: "https://site.example" }, (url) => url)
    const pending = frame.head.children.find(
      (element) => element.dataset.wikijumpThemePending === "true"
    )!
    const link = frame.head.children.find(
      (element) =>
        element.tagName === "LINK" && element.getAttribute("href")?.includes("a.css")
    )!
    assert.equal(pending.textContent, ".side-block{display:none}")
    link.fire("load")
    link.fire("error")
    assert.equal(pending.textContent, "")
    assert.deepEqual(events, ["wikijump-themes-settled"])
    assert.equal(frame.timers.length, 1)

    const noDispatch = makeFrame({
      readyState: "complete",
      siblings: [
        {
          isStyleFrame: true,
          location: { search: "?priority=1&theme=https://cdn.test/b.css" }
        }
      ]
    })
    noDispatch.window.setTimeout = (callback) => noDispatch.timers.push(callback)
    install(noDispatch.window, { siteUrl: "https://site.example" }, (url) => url)
    const noDispatchPending = noDispatch.head.children.find(
      (element) => element.dataset.wikijumpThemePending === "true"
    )!
    noDispatch.timers[0]()
    assert.equal(noDispatchPending.textContent, "")
  })

  it("releases immediately when no styles are waiting and supports missing timers", () => {
    const frame = makeFrame({ readyState: "complete", siblings: [] })
    const events: string[] = []
    frame.window.dispatchEvent = (event) => events.push(event.type)
    install(frame.window, { siteUrl: "https://site.example" }, (url) => url)
    assert.deepEqual(events, ["wikijump-themes-settled"])
    assert.equal(frame.window.isInterwikiFrame, true)

    const noTimer = makeFrame({
      readyState: "complete",
      siblings: [
        {
          isStyleFrame: true,
          location: { search: "?priority=1&theme=https://cdn.test/c.css" }
        }
      ]
    })
    noTimer.window.setTimeout = undefined
    install(noTimer.window, { siteUrl: "https://site.example" }, (url) => url)
    const pending = noTimer.head.children.find(
      (element) => element.dataset.wikijumpThemePending === "true"
    )!
    assert.equal(pending.textContent, ".side-block{display:none}")
    const link = noTimer.head.children.find(
      (element) =>
        element.tagName === "LINK" && element.getAttribute("href")?.includes("c.css")
    )!
    link.fire("error")
    assert.equal(pending.textContent, "")
  })
})

class StyleElement {
  readonly tagName: string
  readonly attributes = new Map<string, string>()
  readonly dataset: Record<string, string | undefined>
  readonly listeners = new Map<string, (() => void)[]>()
  textContent = ""
  sheet: unknown
  parentElement: StyleHead | null = null
  id = ""

  get classList() {
    return {
      add: (name: string) => {
        const names = new Set(
          (this.getAttribute("class") ?? "").split(" ").filter(Boolean)
        )
        names.add(name)
        this.setAttribute("class", [...names].join(" "))
      }
    }
  }

  set rel(value: string) {
    this.setAttribute("rel", value)
  }

  set href(value: string) {
    this.setAttribute("href", value)
  }

  constructor(tagName: string) {
    this.tagName = tagName.toUpperCase()
    this.dataset = new Proxy<Record<string, string | undefined>>(
      {},
      {
        get: (_target, key) => this.attributes.get(`data-${String(key)}`),
        set: (_target, key, value) => {
          this.attributes.set(`data-${String(key)}`, String(value))
          return true
        }
      }
    )
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, String(value))
  }

  remove() {
    this.parentElement?.removeChild(this)
  }

  addEventListener(type: string, listener: () => void) {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener])
  }

  fire(type: string) {
    for (const listener of this.listeners.get(type) ?? []) listener()
  }
}

class StyleHead {
  children: StyleElement[]

  constructor(children: StyleElement[] = []) {
    this.children = children
    for (const child of children) child.parentElement = this
  }

  querySelectorAll(selector: string) {
    const matchers = selector.split(",").map((part) => part.trim().split("."))
    return this.children.filter((element) =>
      matchers.some(
        ([tag, className]) =>
          element.tagName === tag.toUpperCase() &&
          (element.getAttribute("class") ?? "").split(" ").includes(className ?? "")
      )
    )
  }

  insertBefore(element: StyleElement, reference: StyleElement) {
    const index = this.children.indexOf(reference)
    element.parentElement = this
    this.children.splice(index < 0 ? this.children.length : index, 0, element)
  }

  appendChild(element: StyleElement) {
    element.parentElement = this
    this.children.push(element)
  }

  removeChild(element: StyleElement) {
    const index = this.children.indexOf(element)
    if (index >= 0) this.children.splice(index, 1)
    element.parentElement = null
  }

  styles() {
    return this.children
      .filter((element) => element.getAttribute("class") === "custom-style")
      .map((element) => ({
        tagName: element.tagName,
        priority: element.getAttribute("data-priority"),
        value:
          element.tagName === "LINK" ? element.getAttribute("href") : element.textContent
      }))
  }
}

class StyleDocumentElement {
  readonly attributes = new Map<string, string>()

  setAttribute(name: string, value: string) {
    this.attributes.set(name, value)
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }
}

class StyleDocument {
  readonly head = new StyleHead()
  readonly documentElement = new StyleDocumentElement()

  createElement(tagName: string) {
    return new StyleElement(tagName)
  }

  getElementById(id: string) {
    return (
      this.head.children.find(
        (element) => element.id === id || element.getAttribute("id") === id
      ) ?? null
    )
  }
}

type Frame = {
  window: {
    document: {
      readyState: string
      head: StyleHead
      createElement: (tagName: string) => StyleElement
    }
    location: { origin: string }
    parent: Record<string, unknown>
    DOMException: typeof DOMException
    Event: typeof Event
    addEventListener: (type: string, listener: () => void) => void
    dispatchEvent?: (event: Event) => unknown
    setTimeout?: (callback: () => void, delay: number) => unknown
    requestStyleChange?: (search: string) => void
    isInterwikiFrame?: boolean
  }
  head: StyleHead
  timers: (() => void)[]
  dispatch: (type: string) => void
}

function makeFrame(options: { readyState: string; siblings?: unknown[] }): Frame {
  const listeners = new Map<string, () => void>()
  const head = new StyleHead([baseLink()])
  const parent: Record<string, unknown> = { length: options.siblings?.length ?? 0 }
  options.siblings?.forEach((sibling, index) => {
    parent[index] = sibling
  })
  const timers: (() => void)[] = []
  const frameWindow = {
    document: {
      readyState: options.readyState,
      head,
      createElement: (tagName: string) => new StyleElement(tagName)
    },
    location: { origin: "https://frame.example" },
    parent,
    DOMException,
    Event,
    addEventListener: (type: string, listener: () => void) =>
      listeners.set(type, listener),
    setTimeout: (callback: () => void) => {
      timers.push(callback)
    }
  }
  return {
    window: frameWindow,
    head,
    timers,
    dispatch: (type: string) => listeners.get(type)?.()
  }
}

function baseLink() {
  const link = new StyleElement("link")
  link.setAttribute("rel", "stylesheet")
  link.setAttribute("href", "/base.css")
  link.setAttribute("class", "custom-style")
  link.setAttribute("data-priority", "-1")
  link.sheet = {}
  return link
}

function install(
  frameWindow: Frame["window"],
  config: { siteUrl: string },
  localize: (themeUrl: string, origin: string | null | undefined) => string
) {
  installWikidotInterwikiStyleRuntime(
    frameWindow as unknown as Parameters<typeof installWikidotInterwikiStyleRuntime>[0],
    config,
    localize
  )
}
