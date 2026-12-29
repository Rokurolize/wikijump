import assert from "node:assert/strict"
import test from "node:test"

import { installWikidotTimers } from "../src/lib/wikidot/wikidot-timers.ts"
import { wikidotToc } from "../src/lib/wikidot/wikidot-toc.ts"

const TOC_SELECTOR = 'div#toc-action-bar a[onclick*="foldToc"]'
const TIMER_SELECTOR = '[data-wj-timer="1"]'

class FakeNode {
  parentElement: FakeElement | null = null
  nodeType: number

  constructor(nodeType: number) {
    this.nodeType = nodeType
  }
}

class FakeText extends FakeNode {
  data: string

  constructor(data: string) {
    super(3)
    this.data = data
  }

  get nodeValue() {
    return this.data
  }

  set nodeValue(value: string) {
    this.data = value
  }
}

const dataKey = (name: string) =>
  name.slice(5).replace(/-([a-z])/gu, (_match, letter: string) => letter.toUpperCase())

class FakeElement extends FakeNode {
  tagName: string
  childNodes: FakeNode[] = []
  classes = new Set<string>()
  attributes = new Map<string, string>()
  dataset: Record<string, string> = {}
  style: Record<string, string> = {}
  id = ""
  querySelectorAllCalls = 0

  constructor(tagName: string, className = "") {
    super(1)
    this.tagName = tagName.toUpperCase()
    this.className = className
  }

  get className() {
    return [...this.classes].join(" ")
  }

  set className(value: string) {
    this.classes = new Set(value.split(/\s+/u).filter(Boolean))
  }

  get classList() {
    return {
      toggle: (name: string, force?: boolean) => {
        const enabled = force ?? !this.classes.has(name)
        if (enabled) this.classes.add(name)
        else this.classes.delete(name)
        return enabled
      }
    }
  }

  get firstChild() {
    return this.childNodes[0] ?? null
  }

  get children() {
    return this.childNodes.filter(
      (node): node is FakeElement => node instanceof FakeElement
    )
  }

  get childElementCount() {
    return this.children.length
  }

  get textContent(): string {
    return this.childNodes
      .map((node) =>
        node instanceof FakeText ? node.data : (node as FakeElement).textContent
      )
      .join("")
  }

  set textContent(value: string) {
    for (const child of this.childNodes) {
      if (child.parentElement === this) child.parentElement = null
    }
    this.childNodes = []
    if (value) this.append(new FakeText(value))
  }

  append(...nodes: FakeNode[]) {
    for (const node of nodes) {
      node.parentElement?.removeChild(node)
      node.parentElement = this
      this.childNodes.push(node)
    }
  }

  removeChild(node: FakeNode) {
    const index = this.childNodes.indexOf(node)
    if (index !== -1) this.childNodes.splice(index, 1)
    if (node.parentElement === this) node.parentElement = null
    return node
  }

  remove() {
    this.parentElement?.removeChild(this)
  }

  contains(node: FakeNode | null) {
    for (let current: FakeNode | null = node; current; current = current.parentElement) {
      if (current === this) return true
    }
    return false
  }

  descendants(): FakeElement[] {
    return this.children.flatMap((child) => [child, ...child.descendants()])
  }

  matches(selector: string) {
    if (selector === TOC_SELECTOR) {
      return (
        this.tagName === "A" &&
        (this.attributes.get("onclick") ?? "").includes("foldToc") &&
        this.parentElement?.tagName === "DIV" &&
        this.parentElement.id === "toc-action-bar"
      )
    }
    if (selector === TIMER_SELECTOR) {
      return this.attributes.get("data-wj-timer") === "1"
    }
    if (selector.startsWith(".")) return this.classes.has(selector.slice(1))
    return this.tagName === selector.toUpperCase()
  }

  querySelectorAll(selector: string): FakeElement[] {
    this.querySelectorAllCalls += 1
    return this.descendants().filter((element) => element.matches(selector))
  }

  querySelector(selector: string): FakeElement | null {
    return this.querySelectorAll(selector)[0] ?? null
  }

  getAttribute(name: string) {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string) {
    const text = String(value)
    this.attributes.set(name, text)
    if (name.startsWith("data-")) this.dataset[dataKey(name)] = text
  }

  removeAttribute(name: string) {
    this.attributes.delete(name)
    if (name.startsWith("data-")) delete this.dataset[dataKey(name)]
  }

  addEventListener() {
    return undefined
  }
}

class FakeDocument {
  nodeType = 9
  documentElement = new FakeElement("html")

  querySelectorAll(selector: string) {
    return this.documentElement.querySelectorAll(selector)
  }

  contains(node: FakeNode | null) {
    return this.documentElement.contains(node)
  }
}

class FakeMutationObserver {
  static instances: FakeMutationObserver[] = []
  callback: (records: MutationRecord[]) => void
  disconnected = false
  options: MutationObserverInit | undefined
  target: unknown

  constructor(callback: (records: MutationRecord[]) => void) {
    this.callback = callback
    FakeMutationObserver.instances.push(this)
  }

  observe(target: unknown, options: MutationObserverInit) {
    this.target = target
    this.options = options
  }

  disconnect() {
    this.disconnected = true
  }
}

const installFakeBrowser = () => {
  const globals = globalThis as Record<string, unknown>
  const keys = ["Element", "MutationObserver", "setInterval", "clearInterval"]
  const previous = Object.fromEntries(keys.map((key) => [key, globals[key]]))
  FakeMutationObserver.instances = []
  const intervals = new Map<number, { callback: () => void; delay: number }>()
  let nextInterval = 1
  Object.assign(globals, {
    Element: FakeElement,
    MutationObserver: FakeMutationObserver,
    setInterval: (callback: () => void, delay: number) => {
      const id = nextInterval++
      intervals.set(id, { callback, delay })
      return id
    },
    clearInterval: (id: number) => {
      intervals.delete(id)
    }
  })
  return {
    intervals,
    restore: () => Object.assign(globals, previous)
  }
}

const mutationRecord = (
  target: unknown,
  addedNodes: unknown[] = [],
  removedNodes: unknown[] = [],
  type = "childList"
) =>
  ({
    type,
    target,
    addedNodes,
    removedNodes
  }) as unknown as MutationRecord

const notify = (records: MutationRecord[], index = 0) => {
  const observer = FakeMutationObserver.instances[index]
  assert.ok(observer)
  observer.callback(records)
}

const makeTimer = (
  targetUnix: string,
  options: { countup?: boolean; format?: string; value?: boolean } = {}
) => {
  const timer = new FakeElement("span", "wj-timer")
  timer.setAttribute("data-wj-timer", "1")
  timer.dataset.targetUnix = targetUnix
  if (options.countup) timer.dataset.timerMode = "countup"
  if (options.format) timer.dataset.timerFormat = options.format
  if (options.value) {
    const value = new FakeElement("time", "wj-timer-value")
    timer.append(value)
  }
  return timer
}

test("TOC initialization scans only added subtrees after the initial pass", () => {
  const browser = installFakeBrowser()
  try {
    const root = new FakeElement("main")
    const initialBar = new FakeElement("div")
    initialBar.id = "toc-action-bar"
    const initialLink = new FakeElement("a")
    initialLink.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    initialBar.append(initialLink)
    root.append(initialBar)

    const action = wikidotToc(root as unknown as HTMLElement)
    assert.equal(initialLink.getAttribute("onclick"), null)
    assert.equal(root.querySelectorAllCalls, 1)

    const host = new FakeElement("div")
    root.append(host)
    const wrapper = new FakeElement("div")
    const replacementBar = new FakeElement("div")
    replacementBar.id = "toc-action-bar"
    const replacementLink = new FakeElement("a")
    replacementLink.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    replacementBar.append(replacementLink)
    wrapper.append(replacementBar)
    host.append(wrapper)
    notify([mutationRecord(host, [wrapper])])
    assert.equal(replacementLink.getAttribute("onclick"), null)
    assert.equal(root.querySelectorAllCalls, 1)

    const directLink = new FakeElement("a")
    directLink.setAttribute("onclick", "WIKIDOT.page.listeners.foldToc(event)")
    replacementBar.append(directLink)
    notify([mutationRecord(replacementBar, [directLink])])
    assert.equal(directLink.getAttribute("onclick"), null)

    const unrelated = new FakeElement("span")
    unrelated.setAttribute("onclick", "foldToc")
    host.append(unrelated)
    notify([mutationRecord(host, [unrelated, new FakeText("text")])])
    assert.equal(unrelated.getAttribute("onclick"), "foldToc")
    assert.equal(root.querySelectorAllCalls, 1)

    action.destroy()
    assert.equal(FakeMutationObserver.instances[0].disconnected, true)
  } finally {
    browser.restore()
  }
})

test("timers update from a live registry without root sweeps", () => {
  const browser = installFakeBrowser()
  try {
    const root = new FakeElement("main")
    let now = 900
    const countdown = makeTimer("1000", { format: "compact", value: true })
    const invalid = makeTimer("not-a-number", { value: true })
    const expired = makeTimer("800", { value: true })
    const countup = makeTimer("800", { countup: true })
    root.append(countdown, invalid, expired, countup)

    const uninstall = installWikidotTimers(root as unknown as HTMLElement, () => now)
    const interval = browser.intervals.get(1)
    assert.ok(interval)
    assert.equal(interval.delay, 1_000)
    assert.equal(root.querySelectorAllCalls, 1)
    const countdownValue = countdown.querySelector(".wj-timer-value") as FakeElement
    const expiredValue = expired.querySelector(".wj-timer-value") as FakeElement
    assert.equal(countdownValue.textContent, "00:01:40")
    assert.equal(expiredValue.textContent, "Time expired")
    assert.equal(expired.classes.has("wj-timer-expired"), true)
    assert.equal(countup.textContent, "1 minute, 40 seconds")

    now = 901
    interval.callback()
    assert.equal(countdownValue.textContent, "00:01:39")
    assert.equal(root.querySelectorAllCalls, 1)

    const direct = makeTimer("1000", { format: "compact" })
    root.append(direct)
    notify([mutationRecord(root, [direct])])
    direct.remove()
    notify([mutationRecord(root, [], [direct])])

    const wrapper = new FakeElement("div")
    const added = makeTimer("1000", { format: "compact", value: true })
    wrapper.append(added)
    root.append(wrapper)
    notify([mutationRecord(root, [wrapper, new FakeText("noise")])])
    now = 902
    interval.callback()
    const addedValue = added.querySelector(".wj-timer-value") as FakeElement
    assert.equal(addedValue.textContent, "00:01:38")
    assert.equal(root.querySelectorAllCalls, 1)

    wrapper.remove()
    notify([mutationRecord(root, [], [wrapper, new FakeText("noise")])])
    now = 903
    interval.callback()
    assert.equal(addedValue.textContent, "00:01:38")

    const host = new FakeElement("div")
    root.append(host)
    const outgoing = makeTimer("1000", { format: "compact", value: true })
    host.append(outgoing)
    notify([mutationRecord(host, [outgoing])])
    const incoming = makeTimer("1000", { format: "compact", value: true })
    host.removeChild(outgoing)
    host.append(incoming)
    notify([mutationRecord(host, [incoming], [outgoing])])
    now = 904
    interval.callback()
    assert.equal(
      (incoming.querySelector(".wj-timer-value") as FakeElement).textContent,
      "00:01:36"
    )
    assert.equal(root.querySelectorAllCalls, 1)

    uninstall()
    assert.equal(browser.intervals.size, 0)
    assert.equal(FakeMutationObserver.instances[0].disconnected, true)
  } finally {
    browser.restore()
  }
})

test("timer attribute mutations, detached cleanup, empty ticks, and document roots are handled", () => {
  const browser = installFakeBrowser()
  try {
    const root = new FakeElement("main")
    let now = 900
    const candidate = new FakeElement("span")
    candidate.textContent = "server"
    root.append(candidate)
    const uninstall = installWikidotTimers(root as unknown as HTMLElement, () => now)
    const interval = browser.intervals.get(1)
    assert.ok(interval)
    interval.callback()
    assert.equal(candidate.textContent, "server")

    candidate.setAttribute("data-wj-timer", "1")
    candidate.dataset.targetUnix = "1000"
    notify([mutationRecord(candidate, [], [], "attributes")])
    interval.callback()
    assert.equal(candidate.textContent, "1 minute, 40 seconds")

    candidate.removeAttribute("data-wj-timer")
    notify([mutationRecord(candidate, [], [], "attributes")])
    now = 901
    interval.callback()
    assert.equal(candidate.textContent, "1 minute, 40 seconds")

    candidate.setAttribute("data-wj-timer", "1")
    notify([mutationRecord(candidate, [], [], "attributes")])
    candidate.remove()
    now = 902
    interval.callback()
    assert.equal(candidate.textContent, "1 minute, 40 seconds")
    interval.callback()

    const detached = makeTimer("1000", { format: "compact" })
    const detachedHost = new FakeElement("div")
    detachedHost.append(detached)
    root.append(detachedHost)
    notify([mutationRecord(root, [detachedHost])])
    detachedHost.remove()
    notify([mutationRecord(root, [], [detachedHost])])
    detached.removeAttribute("data-wj-timer")
    root.append(detachedHost)
    notify([mutationRecord(root, [detachedHost])])
    now = 903
    interval.callback()
    assert.equal(detached.textContent, "")
    detached.setAttribute("data-wj-timer", "1")
    notify([mutationRecord(detached, [], [], "attributes")])
    interval.callback()
    assert.equal(detached.textContent, "00:01:37")
    uninstall()

    const documentRoot = new FakeDocument()
    const documentTimer = makeTimer("1000", { format: "compact", value: true })
    documentRoot.documentElement.append(documentTimer)
    const uninstallDocument = installWikidotTimers(
      documentRoot as unknown as Document,
      () => 900
    )
    assert.equal(
      (documentTimer.querySelector(".wj-timer-value") as FakeElement).textContent,
      "00:01:40"
    )
    assert.equal(FakeMutationObserver.instances[1].target, documentRoot.documentElement)
    uninstallDocument()
  } finally {
    browser.restore()
  }
})
