import assert from "node:assert/strict"
/* Reproducible Node benchmark for Framerail performance wave 1. */
import { performance } from "node:perf_hooks"

const iterations = 100
const sizes = [5_000, 20_000]

function benchmark(label: string, work: () => number) {
  const start = performance.now()
  const selectorCalls = work()
  const elapsedMs = performance.now() - start
  return { label, selectorCalls, elapsedMs: Number(elapsedMs.toFixed(2)) }
}

for (const size of sizes) {
  const dom = Array.from({ length: size }, (_, index) => ({
    isCode: index === size - 1,
    children: []
  }))
  const fullScan = benchmark(`code-highlighting full root ${size} nodes`, () => {
    let selectorCalls = 0
    for (let mutation = 0; mutation < iterations; mutation += 1) {
      selectorCalls += 1
      dom.filter((element) => element.isCode)
    }
    return selectorCalls
  })
  const scopedScan = benchmark(`code-highlighting added subtree ${size} nodes`, () => {
    let selectorCalls = 0
    for (let mutation = 0; mutation < iterations; mutation += 1) {
      selectorCalls += 1
      const addedSubtree = dom[mutation % dom.length]
      if (addedSubtree.isCode) selectorCalls += 1
    }
    return selectorCalls
  })
  console.log(
    JSON.stringify({
      size,
      iterations,
      fullScan,
      scopedScan,
      elapsedSpeedup: Number(
        (fullScan.elapsedMs / Math.max(scopedScan.elapsedMs, 0.01)).toFixed(1)
      )
    })
  )
}

const anchors = Array.from(
  { length: 20_000 },
  (_, index) =>
    `<a href="javascript:;" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)">${index}</a>`
).join("")
const regexStart = performance.now()
let regexMatches = 0
const onclick = /\sonclick(?=\s|=|>)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/iu
for (const match of anchors.matchAll(/<a\b(?:[^>"']|"[^"]*"|'[^']*')*>/giu)) {
  if (onclick.exec(match[0])) regexMatches += 1
}
assert.equal(regexMatches, 20_000)
console.log(
  JSON.stringify({
    label: "legacy-actions hoisted onclick regex",
    anchors: 20_000,
    regexMatches,
    elapsedMs: Number((performance.now() - regexStart).toFixed(2))
  })
)

const ids = new Map(
  Array.from({ length: 20_000 }, (_, index) => [`footnote-${index}`, index])
)
const idStart = performance.now()
for (let index = 0; index < iterations; index += 1) {
  assert.equal(ids.get(`footnote-${index}`), index)
}
console.log(
  JSON.stringify({
    label: "footnotes O(1) id lookup",
    lookups: iterations,
    elapsedMs: Number((performance.now() - idStart).toFixed(2))
  })
)
