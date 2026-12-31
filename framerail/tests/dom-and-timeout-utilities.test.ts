import assert from "node:assert/strict"
import { after, afterEach, before, beforeEach, describe, mock, test } from "node:test"
import { readFileSync } from "node:fs"
import { registerHooks } from "node:module"
import { fileURLToPath } from "node:url"

import ts from "typescript"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type Listener = EventListenerOrEventListenerObject

class FakeElement extends EventTarget {
  readonly children: FakeElement[] = []

  parentElement: FakeElement | null = null

  hidden = false

  id = ""

  className = ""

  tagName: string

  private readonly attributes = new Map<string, string>()

  constructor(tagName = "div", className = "") {
    super()
    this.tagName = tagName.toLowerCase()
    this.className = className
  }

  append(...nodes: FakeElement[]) {
    for (const node of nodes) {
      node.parentElement = this
      this.children.push(node)
    }
  }

  setAttribute(name: string, value: string) {
    this.attributes.set(name, value)
    if (name === "id") this.id = value
    if (name === "class") this.className = value
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  hasAttribute(name: string) {
    return this.attributes.has(name)
  }

  querySelectorAll<T extends FakeElement = FakeElement>(selector: string): T[] {
    const descendants: FakeElement[] = []
    const visit = (node: FakeElement) => {
      for (const child of node.children) {
        descendants.push(child)
        visit(child)
      }
    }
    visit(this)

    if (selector === ":scope > .wj-tabs-button-list > .wj-tabs-button") {
      return this.children
        .filter((child) => child.className.split(/\s+/u).includes("wj-tabs-button-list"))
        .flatMap((list) => list.children)
        .filter((child) =>
          child.className.split(/\s+/u).includes("wj-tabs-button")
        ) as T[]
    }
    if (selector === ":scope > .wj-tabs-panel-list > .wj-tabs-panel") {
      return this.children
        .filter((child) => child.className.split(/\s+/u).includes("wj-tabs-panel-list"))
        .flatMap((list) => list.children)
        .filter((child) => child.className.split(/\s+/u).includes("wj-tabs-panel")) as T[]
    }

    const selectors = selector.split(",").map((part) => part.trim())
    return descendants.filter((node) =>
      selectors.some((part) => node.matches(part))
    ) as T[]
  }

  matches(selector: string) {
    if (selector.startsWith(".")) {
      return this.className.split(/\s+/u).includes(selector.slice(1))
    }
    if (selector.startsWith("[")) {
      const name = selector.slice(1, -1).split("=")[0]
      return this.hasAttribute(name)
    }
    return this.tagName === selector.toLowerCase()
  }

  closest<T extends FakeElement = FakeElement>(selector: string): T | null {
    if (this.matches(selector)) return this as unknown as T
    let node = this.parentElement
    while (node) {
      if (node.matches(selector)) return node as T
      node = node.parentElement
    }
    return null
  }

  contains(node: unknown) {
    let current = node instanceof FakeElement ? node : null
    while (current) {
      if (current === this) return true
      current = current.parentElement
    }
    return false
  }

  focus() {
    fakeDocument.activeElement = this
  }

  addEventListener(
    type: string,
    listener: Listener,
    options?: AddEventListenerOptions | boolean
  ) {
    super.addEventListener(type, listener, options)
  }
}

const fakeDocument: { activeElement: FakeElement | null } = { activeElement: null }
const fakeCustomElements = new (class {
  private readonly definitions = new Map<string, CustomElementConstructor>()

  get(name: string) {
    return this.definitions.get(name)
  }

  define(name: string, element: CustomElementConstructor) {
    this.definitions.set(name, element)
  }

  upgrade() {}
})()

const previousGlobals = new Map<string, unknown>()
const setGlobal = (name: string, value: unknown) => {
  previousGlobals.set(name, (globalThis as Record<string, unknown>)[name])
  Object.defineProperty(globalThis, name, { configurable: true, writable: true, value })
}

const domGlobals = {
  Element: FakeElement,
  HTMLElement: FakeElement,
  document: fakeDocument,
  customElements: fakeCustomElements,
  window: {
    getComputedStyle(element: FakeElement) {
      return {
        overflowX: element.getAttribute("data-overflow-x") ?? "visible",
        overflowY: element.getAttribute("data-overflow-y") ?? "visible"
      }
    }
  },
  matchMedia: () => ({
    get matches() {
      return hoverMatches
    }
  })
}

const installDomGlobals = () => {
  for (const [name, value] of Object.entries(domGlobals)) {
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value })
  }
}

const restoreGlobals = () => {
  for (const [name, value] of previousGlobals) {
    if (value === undefined) delete (globalThis as Record<string, unknown>)[name]
    else {
      Object.defineProperty(globalThis, name, {
        configurable: true,
        writable: true,
        value
      })
    }
  }
}

let hoverMatches = true
let hooks: ReturnType<typeof registerNodeTestModuleHooks>
let transpileHooks: ReturnType<typeof registerHooks>
let Timeout: typeof import("../src/lib/util/timeout.ts").Timeout
let timeout: typeof import("../src/lib/util/timeout.ts").timeout
let tick: typeof import("../src/lib/util/timeout.ts").tick
let clearTimeoutClass: typeof import("../src/lib/util/timeout.ts").clearTimeout
let timedout: typeof import("../src/lib/util/timeout.ts").timedout
let TIMED_OUT_SYMBOL: typeof import("../src/lib/util/timeout.ts").TIMED_OUT_SYMBOL
let WjTabsElement: typeof import("../src/lib/dom/wj-tabs.ts").WjTabsElement
let installWjTabs: typeof import("../src/lib/dom/wj-tabs.ts").installWjTabs
let getFoci: typeof import("../src/lib/dom/focus.ts").getFoci
let FocusGroup: typeof import("../src/lib/dom/focus.ts").FocusGroup
let HoverObserver: typeof import("../src/lib/dom/hover.ts").HoverObserver
let HeldObserver: typeof import("../src/lib/dom/held.ts").HeldObserver
let scrollsVertically: typeof import("../src/lib/dom/scrolling.ts").scrollsVertically
let scrollsHorizontally: typeof import("../src/lib/dom/scrolling.ts").scrollsHorizontally
let scrolls: typeof import("../src/lib/dom/scrolling.ts").scrolls
let scrollElement: typeof import("../src/lib/dom/scrolling.ts").scrollElement

const event = (type: string, relatedTarget: FakeElement | null = null, key?: string) => {
  const result = new Event(type, { bubbles: true, cancelable: true })
  Object.defineProperties(result, {
    relatedTarget: { value: relatedTarget },
    key: { value: key }
  })
  return result
}

const targetedEvent = (target: FakeElement, type: string, key?: string) => {
  const result = event(type, null, key)
  Object.defineProperty(result, "target", { configurable: true, value: target })
  return result
}

describe("dom and timeout utilities", () => {
  before(async () => {
    for (const [name, value] of Object.entries(domGlobals)) setGlobal(name, value)

    hooks = registerNodeTestModuleHooks()
    const sourceRoot = fileURLToPath(new URL("../src/", import.meta.url))
    transpileHooks = registerHooks({
      load(url, context, nextLoad) {
        if (url.startsWith(`file://${sourceRoot}`) && url.endsWith(".ts")) {
          const source = readFileSync(fileURLToPath(url), "utf8")
          const output = ts.transpileModule(source, {
            compilerOptions: {
              module: ts.ModuleKind.ESNext,
              target: ts.ScriptTarget.ES2022,
              inlineSourceMap: true,
              inlineSources: true
            },
            fileName: fileURLToPath(url)
          })
          return { format: "module", source: output.outputText, shortCircuit: true }
        }
        return nextLoad(url, context)
      }
    })
    const modules = await Promise.all([
      import("../src/lib/util/timeout.ts"),
      import("../src/lib/dom/wj-tabs.ts"),
      import("../src/lib/dom/focus.ts"),
      import("../src/lib/dom/hover.ts"),
      import("../src/lib/dom/held.ts"),
      import("../src/lib/dom/scrolling.ts")
    ])
    ;({
      Timeout,
      timeout,
      tick,
      clearTimeout: clearTimeoutClass,
      timedout,
      TIMED_OUT_SYMBOL
    } = modules[0])
    ;({ WjTabsElement, installWjTabs } = modules[1])
    ;({ getFoci, FocusGroup } = modules[2])
    ;({ HoverObserver } = modules[3])
    ;({ HeldObserver } = modules[4])
    ;({ scrollsVertically, scrollsHorizontally, scrolls, scrollElement } = modules[5])
    restoreGlobals()
  })

  beforeEach(installDomGlobals)
  afterEach(restoreGlobals)

  after(() => {
    transpileHooks.deregister()
    hooks.deregister()
    restoreGlobals()
  })

  describe("timeout utilities", () => {
    test("resets, resolves, clears, extends, and reports timer state", async () => {
      mock.timers.enable({ apis: ["setTimeout", "Date"] })
      try {
        const values: number[] = []
        const timer = new Timeout(15, () => {
          values.push(7)
          return 7
        })
        assert.equal(timer.running, true)
        assert.equal(timer.expired(), false)
        assert.equal(timer.delay, 15)
        assert.equal(timer.remaining(), 15)
        mock.timers.tick(5)
        assert.equal(timer.remaining(), 10)
        timer.extend(10)
        assert.equal(timer.delay, 20)
        assert.equal(timer.remaining(), 15)
        mock.timers.tick(20)
        assert.equal(await timer, 7)
        assert.deepEqual(values, [7])
        assert.equal(timer.running, false)
        assert.equal(timer.expired(), true)
        assert.equal(timer.value, 7)
        assert.equal(timer.remaining(), 0)

        timer.extend(20)
        timer.reset(null, null)
        assert.equal(timer.delay, 0)
        timer.clear()
        assert.equal(timer.running, false)
      } finally {
        mock.timers.reset()
      }
    })

    test("supports delayed start, callback replacement, and invalid callbacks", async () => {
      const timer = new Timeout(20, () => "first", false)
      assert.equal(timer.running, false)
      assert.equal(timer.expired(), true)
      timer.reset(0, () => "second")
      assert.equal(await timer, "second")

      assert.throws(
        () => timer.reset(1, "not a function" as unknown as () => string),
        /Timeout callback must be a function/u
      )
    })

    test("provides timeout, tick, clearTimeout, and timedout helpers", async () => {
      const immediate = tick(() => "tick")
      assert.equal(await immediate, "tick")

      const cleared = timeout(50, () => "late")
      clearTimeoutClass(cleared as unknown as Parameters<typeof clearTimeoutClass>[0])
      clearTimeoutClass(undefined)
      clearTimeoutClass(null)
      assert.equal(cleared.running, false)

      assert.equal(await timedout(Promise.resolve("done"), 100), "done")
      assert.equal(
        await timedout(new Promise((resolve) => setTimeout(resolve, 100)), 1),
        TIMED_OUT_SYMBOL
      )
    })
  })

  describe("focus and held observers", () => {
    test("collects enabled focusable descendants and supports directional focus groups", () => {
      const root = new FakeElement()
      const first = new FakeElement("button")
      const disabled = new FakeElement("button")
      disabled.setAttribute("disabled", "")
      const excluded = new FakeElement("a")
      excluded.setAttribute("tabindex", "-1")
      const second = new FakeElement("input")
      root.append(first, disabled, excluded, second)
      assert.deepEqual(
        getFoci(root as unknown as Element).map((node) => node.tagName),
        ["button", "input"]
      )
      assert.deepEqual(
        getFoci(root as unknown as Element, true).map((node) => node.tagName),
        ["button", "a", "input"]
      )

      const group = new FocusGroup(root as unknown as HTMLElement, "horizontal")
      first.focus()
      root.dispatchEvent(event("keydown", null, "ArrowRight"))
      assert.equal(fakeDocument.activeElement, excluded)
      root.dispatchEvent(event("keydown", null, "ArrowLeft"))
      assert.equal(fakeDocument.activeElement, first)
      root.dispatchEvent(event("keydown", null, "End"))
      assert.equal(fakeDocument.activeElement, second)
      group.update("vertical")
      root.dispatchEvent(event("keydown", null, "ArrowDown"))
      assert.equal(fakeDocument.activeElement, first)
      root.dispatchEvent(event("keydown", null, "Home"))
      assert.equal(fakeDocument.activeElement, first)
      root.dispatchEvent(event("keydown", null, "Escape"))
      group.destroy()
      root.dispatchEvent(event("keydown", null, "End"))
      assert.equal(fakeDocument.activeElement, first)
    })

    test("held observer deduplicates presses, handles cancellation, updates, and destroys", () => {
      const target = new FakeElement("button")
      const calls: string[] = []
      const observer = new HeldObserver(target as unknown as HTMLElement, {
        pressed: (node) => calls.push(`pressed:${node.tagName}`),
        released: (node) => calls.push(`released:${node.tagName}`)
      })
      target.dispatchEvent(event("pointerdown"))
      target.dispatchEvent(event("pointerdown"))
      target.dispatchEvent(event("pointerup"))
      target.dispatchEvent(event("pointercancel"))
      assert.deepEqual(calls, ["pressed:button", "released:button"])
      observer.update({ pressed: () => calls.push("new-pressed") })
      target.dispatchEvent(event("pointerdown"))
      assert.deepEqual(calls, ["pressed:button", "released:button", "new-pressed"])
      observer.destroy()
      target.dispatchEvent(event("pointerup"))
      assert.deepEqual(calls, ["pressed:button", "released:button", "new-pressed"])
    })
  })

  describe("hover observer", () => {
    test("tracks pointer and focus transitions, movement, updates, and destruction", () => {
      hoverMatches = true
      const target = new FakeElement("div")
      const child = new FakeElement("button")
      target.append(child)
      const calls: string[] = []
      const observer = new HoverObserver(target as unknown as HTMLElement, {
        alsoOnFocus: true,
        on: () => calls.push("on"),
        off: () => calls.push("off"),
        move: () => calls.push("move")
      })
      target.dispatchEvent(event("pointerover"))
      target.dispatchEvent(event("pointerover", child))
      target.dispatchEvent(event("pointermove"))
      target.dispatchEvent(event("focusin"))
      target.dispatchEvent(event("focusout"))
      target.dispatchEvent(event("pointerout"))
      assert.deepEqual(calls, ["on", "move", "off"])

      observer.update({
        on: () => calls.push("updated-on"),
        off: () => calls.push("updated-off")
      })
      target.dispatchEvent(event("pointerover"))
      observer.destroy()
      target.dispatchEvent(event("pointerout"))
      assert.deepEqual(calls, ["on", "move", "off", "updated-on"])
    })

    test("ignores pointer hover when the media query does not match", () => {
      hoverMatches = false
      const target = new FakeElement()
      const calls: string[] = []
      const observer = new HoverObserver(target as unknown as HTMLElement, {
        on: () => calls.push("on"),
        off: () => calls.push("off")
      })
      target.dispatchEvent(event("pointerover"))
      target.dispatchEvent(event("pointerout"))
      assert.deepEqual(calls, [])
      observer.destroy()
      hoverMatches = true
    })
  })

  describe("scrolling helpers", () => {
    test("detects Firefox max values and CSS overflow fallbacks", () => {
      const firefoxVertical = new FakeElement()
      Object.assign(firefoxVertical, { scrollTopMax: 12 })
      assert.equal(scrollsVertically(firefoxVertical as unknown as HTMLElement), true)
      Object.assign(firefoxVertical, { scrollTopMax: 0 })
      assert.equal(scrollsVertically(firefoxVertical as unknown as HTMLElement), false)

      const firefoxHorizontal = new FakeElement()
      Object.assign(firefoxHorizontal, { scrollLeftMax: 8 })
      assert.equal(scrollsHorizontally(firefoxHorizontal as unknown as HTMLElement), true)
      Object.assign(firefoxHorizontal, { scrollLeftMax: 0 })
      assert.equal(
        scrollsHorizontally(firefoxHorizontal as unknown as HTMLElement),
        false
      )

      const noHeight = new FakeElement()
      Object.assign(noHeight, { clientHeight: 0, scrollHeight: 100 })
      assert.equal(scrollsVertically(noHeight as unknown as HTMLElement), false)
      const vertical = new FakeElement()
      Object.assign(vertical, { clientHeight: 20, scrollHeight: 30 })
      vertical.setAttribute("data-overflow-y", "auto")
      assert.equal(scrollsVertically(vertical as unknown as HTMLElement), true)
      vertical.setAttribute("data-overflow-y", "hidden")
      assert.equal(scrollsVertically(vertical as unknown as HTMLElement), false)

      const noWidth = new FakeElement()
      Object.assign(noWidth, { clientWidth: 0, scrollWidth: 100 })
      assert.equal(scrollsHorizontally(noWidth as unknown as HTMLElement), false)
      const horizontal = new FakeElement()
      Object.assign(horizontal, { clientWidth: 20, scrollWidth: 30 })
      horizontal.setAttribute("data-overflow-x", "scroll")
      assert.equal(scrollsHorizontally(horizontal as unknown as HTMLElement), true)
      assert.equal(scrolls(horizontal as unknown as HTMLElement, "horizontal"), true)
      assert.equal(scrolls(vertical as unknown as HTMLElement, "vertical"), false)
      assert.equal(scrolls(vertical as unknown as HTMLElement), false)
    })

    test("finds the first scrollable ancestor in the requested direction", () => {
      const outer = new FakeElement()
      const middle = new FakeElement()
      const inner = new FakeElement()
      outer.append(middle)
      middle.append(inner)
      Object.assign(outer, { clientHeight: 20, scrollHeight: 30 })
      outer.setAttribute("data-overflow-y", "auto")
      assert.equal(scrollElement(inner as unknown as HTMLElement), outer)
      assert.equal(scrollElement(inner as unknown as HTMLElement, "horizontal"), null)
      assert.equal(scrollElement(outer as unknown as HTMLElement), outer)
    })
  })

  describe("wj-tabs custom element", () => {
    const buildTabs = () => {
      const tabs = new WjTabsElement()
      Object.defineProperty(tabs, "tagName", { configurable: true, value: "wj-tabs" })
      const list = new FakeElement("div", "wj-tabs-button-list")
      const panels = new FakeElement("div", "wj-tabs-panel-list")
      const first = new FakeElement("button", "wj-tabs-button")
      const second = new FakeElement("button", "wj-tabs-button")
      const firstPanel = new FakeElement("div", "wj-tabs-panel")
      const secondPanel = new FakeElement("div", "wj-tabs-panel")
      first.setAttribute("aria-controls", "first-panel")
      second.setAttribute("aria-controls", "second-panel")
      firstPanel.id = "first-panel"
      secondPanel.id = "second-panel"
      list.append(first, second)
      panels.append(firstPanel, secondPanel)
      ;(tabs as unknown as FakeElement).append(list, panels)
      return { tabs, first, second, firstPanel, secondPanel }
    }

    test("installs, selects an initial tab, responds to clicks and keyboard navigation", () => {
      installWjTabs()
      assert.equal(fakeCustomElements.get("wj-tabs"), WjTabsElement)
      const { tabs, first, second, firstPanel, secondPanel } = buildTabs()
      tabs.connectedCallback()
      assert.equal(first.getAttribute("aria-selected"), "true")
      assert.equal(first.getAttribute("tabindex"), "0")
      assert.equal(second.getAttribute("aria-selected"), "false")
      assert.equal(firstPanel.hidden, false)
      assert.equal(secondPanel.hidden, true)

      tabs.dispatchEvent(targetedEvent(second, "click"))
      assert.equal(second.getAttribute("aria-selected"), "true")
      tabs.dispatchEvent(targetedEvent(first, "keydown", "ArrowLeft"))
      assert.equal(fakeDocument.activeElement, second)
      tabs.dispatchEvent(targetedEvent(second, "keydown", "ArrowRight"))
      assert.equal(fakeDocument.activeElement, first)
      tabs.dispatchEvent(targetedEvent(first, "keydown", "End"))
      assert.equal(fakeDocument.activeElement, second)
      tabs.dispatchEvent(targetedEvent(second, "keydown", "Home"))
      assert.equal(fakeDocument.activeElement, first)
      tabs.dispatchEvent(targetedEvent(first, "keydown", " "))
      tabs.dispatchEvent(targetedEvent(first, "keydown", "Enter"))
      tabs.disconnectedCallback()
      tabs.dispatchEvent(targetedEvent(second, "click"))
      assert.equal(first.getAttribute("aria-selected"), "true")
    })

    test("keeps an explicitly selected tab and ignores outside or unknown events", () => {
      const { tabs, first, second } = buildTabs()
      first.setAttribute("aria-selected", "false")
      second.setAttribute("aria-selected", "true")
      tabs.connectedCallback()
      assert.equal(second.getAttribute("aria-selected"), "true")
      const outside = new FakeElement("button", "wj-tabs-button")
      tabs.dispatchEvent(targetedEvent(outside, "click"))
      tabs.dispatchEvent(targetedEvent(first, "keydown", "PageDown"))
      assert.equal(second.getAttribute("aria-selected"), "true")
      tabs.disconnectedCallback()
    })
  })
})
