// Run from any directory: node framerail/tests/client-dom-scaling-bench.ts [baseline-ref]
// Baseline modules come from Git, never from a second hand-maintained implementation.
import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"

import { chromium, type Browser } from "@playwright/test"
import ts from "typescript"

const REPO_ROOT = fileURLToPath(new URL("../../", import.meta.url))
const baselineRef =
  process.argv.slice(2).find((argument) => !argument.startsWith("--")) ??
  "6634586d742a804d409a3bccc44c63e47502b82d"
const scenarioFilter = process.argv
  .find((argument) => argument.startsWith("--scenario="))
  ?.slice("--scenario=".length) as Scenario | undefined
const MUTATIONS = 100
const samplesArgument = process.argv
  .find((argument) => argument.startsWith("--samples="))
  ?.slice("--samples=".length)
const SAMPLES = samplesArgument === undefined ? 3 : Number.parseInt(samplesArgument, 10)
if (!Number.isInteger(SAMPLES) || SAMPLES < 1) {
  throw new Error("--samples must be a positive integer")
}

type Scenario =
  | "foldables"
  | "menus"
  | "tabviews"
  | "tabviews-idle-no-dummy"
  | "timers-active"
  | "timers-dynamic"
  | "timers-empty"
  | "timers-static"
  | "toc"

type BrowserResult = {
  activated?: number
  actualDomNodes: number
  folded?: number
  getElementsByTagName: number
  heapDeltaBytes: number
  intervalClears: number
  intervalStarts: number
  listenerAdds: number
  netListeners: number
  querySelector: number
  querySelectorAll: number
  selectorCalls: number
  selectorMatches: number
  timeoutClears: number
  timeoutStarts: number
  timerText?: string
  timerValueCount?: number
  tocOnclick?: number
  wallMs: number
  wrapped?: number
}

const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b)
  return sorted[Math.floor(sorted.length / 2)]
}

const medianResult = (results: BrowserResult[]): BrowserResult => {
  const pick = (key: keyof BrowserResult) =>
    median(results.map((result) => Number(result[key] ?? 0)))
  return {
    actualDomNodes: pick("actualDomNodes"),
    getElementsByTagName: pick("getElementsByTagName"),
    heapDeltaBytes: pick("heapDeltaBytes"),
    intervalClears: pick("intervalClears"),
    intervalStarts: pick("intervalStarts"),
    listenerAdds: pick("listenerAdds"),
    netListeners: pick("netListeners"),
    querySelector: pick("querySelector"),
    querySelectorAll: pick("querySelectorAll"),
    selectorCalls: pick("selectorCalls"),
    selectorMatches: pick("selectorMatches"),
    timeoutClears: pick("timeoutClears"),
    timeoutStarts: pick("timeoutStarts"),
    wallMs: pick("wallMs"),
    wrapped: results[0]?.wrapped,
    activated: results[0]?.activated,
    folded: results[0]?.folded,
    timerText: results[0]?.timerText,
    timerValueCount: results[0]?.timerValueCount,
    tocOnclick: results[0]?.tocOnclick
  }
}

const compileForBrowser = (source: string) =>
  ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.ES2022,
      target: ts.ScriptTarget.ES2022
    }
  }).outputText

const gitSource = (ref: string, path: string) =>
  execFileSync("git", ["show", `${ref}:framerail/${path}`], {
    cwd: REPO_ROOT,
    encoding: "utf8"
  })

const currentSource = (path: string) =>
  readFileSync(fileURLToPath(new URL(`../${path}`, import.meta.url)), "utf8")

const browserModule = async (
  browser: Browser,
  source: string,
  scenario: Scenario,
  nodeCount: number
): Promise<BrowserResult> => {
  const page = await browser.newPage()
  try {
    const moduleUrl = `data:text/javascript;charset=utf-8,${encodeURIComponent(source)}`
    return await page.evaluate(
      async ({ moduleUrl, scenario, nodeCount, mutationCount }) => {
        type CounterName =
          | "getElementsByTagName"
          | "intervalClears"
          | "intervalStarts"
          | "listenerAdds"
          | "listenerRemoves"
          | "querySelector"
          | "querySelectorAll"
          | "timeoutClears"
          | "timeoutStarts"
          | "selectorMatches"
        const counters: Record<CounterName, number> = {
          getElementsByTagName: 0,
          intervalClears: 0,
          intervalStarts: 0,
          listenerAdds: 0,
          listenerRemoves: 0,
          querySelector: 0,
          querySelectorAll: 0,
          timeoutClears: 0,
          timeoutStarts: 0,
          selectorMatches: 0
        }
        const patchCounter = (
          prototype: object,
          key: "getElementsByTagName" | "querySelector" | "querySelectorAll"
        ) => {
          const original = Reflect.get(prototype, key) as (
            this: unknown,
            ...args: unknown[]
          ) => unknown
          Reflect.set(prototype, key, function (this: unknown, ...args: unknown[]) {
            counters[key] += 1
            const result = original.apply(this, args)
            if (key === "querySelector") {
              if (result) counters.selectorMatches += 1
            } else {
              counters.selectorMatches +=
                (result as { length?: number } | null)?.length ?? 0
            }
            return result
          })
        }
        for (const prototype of [Document.prototype, Element.prototype]) {
          patchCounter(prototype, "getElementsByTagName")
          patchCounter(prototype, "querySelector")
          patchCounter(prototype, "querySelectorAll")
        }
        const addEventListener = Reflect.get(
          EventTarget.prototype,
          "addEventListener"
        ) as EventTarget["addEventListener"]
        EventTarget.prototype.addEventListener = function (
          this: EventTarget,
          ...args: Parameters<EventTarget["addEventListener"]>
        ) {
          counters.listenerAdds += 1
          return addEventListener.apply(this, args)
        }
        const removeEventListener = Reflect.get(
          EventTarget.prototype,
          "removeEventListener"
        ) as EventTarget["removeEventListener"]
        EventTarget.prototype.removeEventListener = function (
          this: EventTarget,
          ...args: Parameters<EventTarget["removeEventListener"]>
        ) {
          counters.listenerRemoves += 1
          return removeEventListener.apply(this, args)
        }
        const setTimeoutOriginal = window.setTimeout.bind(window) as unknown as (
          ...args: unknown[]
        ) => unknown
        Reflect.set(window, "setTimeout", (...args: unknown[]) => {
          counters.timeoutStarts += 1
          return setTimeoutOriginal(...args)
        })
        const clearTimeoutOriginal = window.clearTimeout.bind(window) as unknown as (
          ...args: unknown[]
        ) => unknown
        Reflect.set(window, "clearTimeout", (...args: unknown[]) => {
          counters.timeoutClears += 1
          return clearTimeoutOriginal(...args)
        })
        const intervalCallbacks: (() => void)[] = []
        Reflect.set(window, "setInterval", (callback: () => void) => {
          counters.intervalStarts += 1
          intervalCallbacks.push(callback)
          return intervalCallbacks.length
        })
        Reflect.set(window, "clearInterval", () => {
          counters.intervalClears += 1
        })

        const module = (await import(moduleUrl)) as {
          wikidotMenu?: (
            root: Element,
            options?: { list?: boolean }
          ) => { destroy: () => void } | undefined
          installWikidotTimers?: (
            root: Document | HTMLElement,
            nowProvider?: () => number
          ) => () => void
          wikidotFoldableLists?: (root: HTMLElement) => { destroy: () => void }
          wikidotTabviews?: (root: HTMLElement) => { destroy: () => void }
          wikidotToc?: (root: HTMLElement) => { destroy: () => void }
        }
        const heapUsed = () =>
          (
            performance as Performance & {
              memory?: { usedJSHeapSize: number }
            }
          ).memory?.usedJSHeapSize ?? 0
        const flushMutations = async () => {
          await Promise.resolve()
          await Promise.resolve()
        }
        const selectorCalls = () =>
          counters.getElementsByTagName +
          counters.querySelector +
          counters.querySelectorAll
        const snapshot = (wallMs: number, heapDeltaBytes: number) => ({
          actualDomNodes: 0,
          getElementsByTagName: counters.getElementsByTagName,
          heapDeltaBytes,
          intervalClears: counters.intervalClears,
          intervalStarts: counters.intervalStarts,
          listenerAdds: counters.listenerAdds,
          netListeners: counters.listenerAdds - counters.listenerRemoves,
          querySelector: counters.querySelector,
          querySelectorAll: counters.querySelectorAll,
          selectorCalls: selectorCalls(),
          selectorMatches: counters.selectorMatches,
          timeoutClears: counters.timeoutClears,
          timeoutStarts: counters.timeoutStarts,
          wallMs
        })
        const resetSelectorCounters = () => {
          counters.getElementsByTagName = 0
          counters.querySelector = 0
          counters.querySelectorAll = 0
        }

        document.body.replaceChildren()
        const root = document.createElement("main")
        document.body.append(root)
        let result: ReturnType<typeof snapshot> & {
          activated?: number
          folded?: number
          timerText?: string
          timerValueCount?: number
          tocOnclick?: number
          wrapped?: number
        }

        if (scenario === "foldables") {
          const foldableItem = '<li>Item<ul><li><a href="/other">child</a></li></ul></li>'
          const foldableReplacement =
            '<div class="foldable-list-container"><ul><li>Replacement<ul><li><a href="/other">child</a></li></ul></li></ul></div>'
          const itemCount = Math.ceil(nodeCount / 6)
          root.innerHTML =
            `<div class="foldable-list-container"><ul>${foldableItem.repeat(itemCount)}</ul></div>` +
            '<div id="mutation-host"></div>'
          const collectGarbage = (window as Window & { gc?: () => void }).gc
          collectGarbage?.()
          const action = module.wikidotFoldableLists?.(root)
          await flushMutations()
          collectGarbage?.()
          const heapStart = heapUsed()
          const host = root.querySelector("#mutation-host") as HTMLElement
          resetSelectorCounters()
          const start = performance.now()
          for (let index = 0; index < mutationCount; index += 1) {
            const holder = document.createElement("div")
            holder.innerHTML = foldableReplacement
            host.append(holder)
            await flushMutations()
          }
          const wallMs = performance.now() - start
          collectGarbage?.()
          result = snapshot(wallMs, heapUsed() - heapStart)
          result.folded = root.querySelectorAll("li.folded").length
          action?.destroy()
        } else if (scenario === "menus") {
          root.innerHTML =
            `<div class="top-bar"><ul>${"<li></li>".repeat(nodeCount)}</ul>` +
            '<ul id="mutation-host"></ul></div>'
          const collectGarbage = (window as Window & { gc?: () => void }).gc
          collectGarbage?.()
          const action = module.wikidotMenu?.(root, { list: true })
          await flushMutations()
          collectGarbage?.()
          const heapStart = heapUsed()
          const host = root.querySelector("#mutation-host") as HTMLElement
          resetSelectorCounters()
          const start = performance.now()
          for (let index = 0; index < mutationCount; index += 1) {
            const item = document.createElement("li")
            item.textContent = `Added ${index}`
            host.append(item)
            await flushMutations()
          }
          const wallMs = performance.now() - start
          collectGarbage?.()
          result = snapshot(wallMs, heapUsed() - heapStart)
          result.wrapped = host.querySelectorAll('li > a[href="javascript:;"]').length
          action?.destroy()
        } else if (scenario === "toc") {
          const tocView =
            '<div id="toc"><div id="toc-action-bar"><a href="javascript:;" onclick="WIKIDOT.page.listeners.foldToc(event)">Fold</a><a style="display:none" href="javascript:;" onclick="WIKIDOT.page.listeners.unfoldToc(event)">Unfold</a></div><div id="toc-list"><a href="#heading">Heading</a></div></div>'
          root.innerHTML =
            `${'<div class="filler"></div>'.repeat(nodeCount)}${tocView}` +
            '<div id="mutation-host"></div>'
          const collectGarbage = (window as Window & { gc?: () => void }).gc
          collectGarbage?.()
          const action = module.wikidotToc?.(root)
          await flushMutations()
          collectGarbage?.()
          const heapStart = heapUsed()
          const host = root.querySelector("#mutation-host") as HTMLElement
          resetSelectorCounters()
          const start = performance.now()
          for (let index = 0; index < mutationCount; index += 1) {
            const holder = document.createElement("div")
            holder.innerHTML = tocView
            host.append(holder)
            await flushMutations()
          }
          const wallMs = performance.now() - start
          collectGarbage?.()
          result = snapshot(wallMs, heapUsed() - heapStart)
          result.tocOnclick = root.querySelectorAll("#toc-action-bar a[onclick]").length
          action?.destroy()
        } else if (
          scenario === "timers-active" ||
          scenario === "timers-dynamic" ||
          scenario === "timers-empty" ||
          scenario === "timers-static"
        ) {
          const activeTimer =
            '<span class="wj-timer" data-wj-timer="1" data-target-unix="2000" data-timer-format="compact"><time class="wj-timer-value"></time></span>'
          root.innerHTML =
            '<div class="filler"></div>'.repeat(nodeCount) +
            (scenario === "timers-active" || scenario === "timers-static"
              ? activeTimer
              : "") +
            (scenario === "timers-dynamic" ? '<div id="mutation-host"></div>' : "")
          const collectGarbage = (window as Window & { gc?: () => void }).gc
          collectGarbage?.()
          let nowUnix = 1_000
          const uninstall = module.installWikidotTimers?.(document, () => nowUnix)
          await flushMutations()
          collectGarbage?.()
          const heapStart = heapUsed()
          resetSelectorCounters()
          const tick = intervalCallbacks[0]
          const start = performance.now()
          const host = root.querySelector("#mutation-host") as HTMLElement | null
          for (let index = 0; index < mutationCount; index += 1) {
            if (scenario === "timers-dynamic") {
              if (!host) {
                throw new Error("missing timer mutation host")
              }
              host.innerHTML = activeTimer
              await flushMutations()
            }
            if (scenario === "timers-active" || scenario === "timers-dynamic") {
              nowUnix += 1
            }
            tick?.()
            await flushMutations()
          }
          const wallMs = performance.now() - start
          collectGarbage?.()
          result = snapshot(wallMs, heapUsed() - heapStart)
          result.timerValueCount = root.querySelectorAll(".wj-timer-value").length
          result.timerText = root.querySelector(".wj-timer-value")?.textContent ?? ""
          uninstall?.()
          result.intervalClears = counters.intervalClears
        } else {
          const dummy = document.createElement("div")
          dummy.id = "dummy-ondomready-block"
          if (scenario === "tabviews") document.body.append(dummy)
          const tabView = `<div class="yui-navset"><ul class="yui-nav"><li class="selected"><a href="javascript:;">One</a></li><li><a href="javascript:;">Two</a></li></ul><div class="yui-content"><div style="display:block">one</div><div style="display:none">two</div></div></div>`
          root.innerHTML = `${'<div class="filler"></div>'.repeat(nodeCount)}${tabView}<div id="mutation-host"></div>`
          const collectGarbage = (window as Window & { gc?: () => void }).gc
          collectGarbage?.()
          const action = module.wikidotTabviews?.(root)
          await flushMutations()
          collectGarbage?.()
          const heapStart = heapUsed()
          const host = root.querySelector("#mutation-host") as HTMLElement
          resetSelectorCounters()
          const start = performance.now()
          if (scenario === "tabviews") {
            for (let index = 0; index < mutationCount; index += 1) {
              const holder = document.createElement("div")
              holder.innerHTML = tabView
              host.append(holder)
              await flushMutations()
            }
          } else {
            await new Promise((resolve) => setTimeoutOriginal(resolve, 450))
          }
          const wallMs = performance.now() - start
          collectGarbage?.()
          result = snapshot(wallMs, heapUsed() - heapStart)
          result.activated = root.querySelectorAll(".yui-navset-top").length
          action?.destroy()
        }

        result.actualDomNodes = document.getElementsByTagName("*").length
        return result
      },
      { moduleUrl, scenario, nodeCount, mutationCount: MUTATIONS }
    )
  } finally {
    await page.close()
  }
}

const sample = async (
  browser: Browser,
  source: string,
  scenario: Scenario,
  nodeCount: number,
  samples: number
) => {
  const results: BrowserResult[] = []
  for (let index = 0; index < samples; index += 1) {
    results.push(await browserModule(browser, source, scenario, nodeCount))
  }
  return medianResult(results)
}

const records: Record<string, unknown>[] = []
const compare = async (
  browser: Browser,
  scenario: Scenario,
  path: string,
  nodeCount: number,
  samples = SAMPLES
) => {
  const beforeSource = compileForBrowser(gitSource(baselineRef, path))
  const afterSource = compileForBrowser(currentSource(path))
  const before = await sample(browser, beforeSource, scenario, nodeCount, samples)
  const after = await sample(browser, afterSource, scenario, nodeCount, samples)
  if (scenario === "foldables") {
    assert.equal(before.folded, after.folded)
    assert.ok((after.folded ?? 0) > MUTATIONS)
  } else if (scenario === "menus") {
    assert.equal(before.wrapped, MUTATIONS)
    assert.equal(after.wrapped, MUTATIONS)
  } else if (scenario === "tabviews") {
    assert.equal(before.activated, MUTATIONS + 1)
    assert.equal(after.activated, MUTATIONS + 1)
  } else if (scenario === "toc") {
    assert.equal(before.tocOnclick, 0)
    assert.equal(after.tocOnclick, 0)
  } else if (
    scenario === "timers-active" ||
    scenario === "timers-dynamic" ||
    scenario === "timers-static"
  ) {
    assert.equal(before.timerValueCount, 1)
    assert.equal(after.timerValueCount, 1)
    assert.equal(before.timerText, after.timerText)
    assert.notEqual(after.timerText, "")
  } else if (scenario === "timers-empty") {
    assert.equal(before.timerValueCount, 0)
    assert.equal(after.timerValueCount, 0)
    assert.equal(after.timerText, "")
  }
  records.push({
    path,
    scenario,
    dom_nodes: nodeCount,
    mutations: scenario === "tabviews-idle-no-dummy" ? 0 : MUTATIONS,
    before_ms: Number(before.wallMs.toFixed(3)),
    after_ms: Number(after.wallMs.toFixed(3)),
    speedup: Number((before.wallMs / Math.max(after.wallMs, 0.001)).toFixed(2)),
    before_selector_calls: before.selectorCalls,
    after_selector_calls: after.selectorCalls,
    before_selector_matches: before.selectorMatches,
    after_selector_matches: after.selectorMatches,
    before_querySelectorAll: before.querySelectorAll,
    after_querySelectorAll: after.querySelectorAll,
    before_getElementsByTagName: before.getElementsByTagName,
    after_getElementsByTagName: after.getElementsByTagName,
    before_net_listeners: before.netListeners,
    after_net_listeners: after.netListeners,
    before_heap_delta_bytes: Math.round(before.heapDeltaBytes),
    after_heap_delta_bytes: Math.round(after.heapDeltaBytes),
    before_interval_starts: before.intervalStarts,
    after_interval_starts: after.intervalStarts,
    before_interval_clears: before.intervalClears,
    after_interval_clears: after.intervalClears,
    before_timeout_starts: before.timeoutStarts,
    after_timeout_starts: after.timeoutStarts,
    before_timeout_clears: before.timeoutClears,
    after_timeout_clears: after.timeoutClears
  })
}

const browser = await chromium.launch({
  headless: true,
  args: ["--enable-precise-memory-info", "--js-flags=--expose-gc"]
})
try {
  const include = (scenario: Scenario) => !scenarioFilter || scenarioFilter === scenario
  for (const nodeCount of [5_000, 20_000]) {
    if (include("menus")) {
      await compare(browser, "menus", "src/lib/wikidot/wikidot-menus.ts", nodeCount)
    }
    if (include("tabviews")) {
      await compare(browser, "tabviews", "src/lib/wikidot/wikidot-tabviews.ts", nodeCount)
    }
    if (include("foldables")) {
      await compare(
        browser,
        "foldables",
        "src/lib/wikidot/wikidot-foldable-lists.ts",
        nodeCount
      )
    }
    if (include("toc")) {
      await compare(browser, "toc", "src/lib/wikidot/wikidot-toc.ts", nodeCount)
    }
    if (include("timers-active")) {
      await compare(
        browser,
        "timers-active",
        "src/lib/wikidot/wikidot-timers.ts",
        nodeCount
      )
    }
    if (include("timers-dynamic")) {
      await compare(
        browser,
        "timers-dynamic",
        "src/lib/wikidot/wikidot-timers.ts",
        nodeCount
      )
    }
    if (include("timers-empty")) {
      await compare(
        browser,
        "timers-empty",
        "src/lib/wikidot/wikidot-timers.ts",
        nodeCount
      )
    }
    if (include("timers-static")) {
      await compare(
        browser,
        "timers-static",
        "src/lib/wikidot/wikidot-timers.ts",
        nodeCount
      )
    }
  }
  if (include("tabviews-idle-no-dummy")) {
    await compare(
      browser,
      "tabviews-idle-no-dummy",
      "src/lib/wikidot/wikidot-tabviews.ts",
      5_000,
      1
    )
  }
} finally {
  await browser.close()
}

console.log(
  JSON.stringify(
    {
      baseline: baselineRef,
      node: process.version,
      samples: SAMPLES,
      statistic: "median",
      mutations: MUTATIONS,
      records
    },
    null,
    2
  )
)
