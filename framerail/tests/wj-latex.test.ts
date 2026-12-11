import assert from "node:assert/strict"
import { test } from "node:test"

import {
  normalizeLatexDisplay,
  resolveLatexRenderer,
  setLatexRenderer
} from "../src/lib/dom/wj-latex.ts"

test("normalizeLatexDisplay defaults to inline and detects block modes", () => {
  assert.equal(normalizeLatexDisplay(null), "inline")
  assert.equal(normalizeLatexDisplay("inline"), "inline")
  assert.equal(normalizeLatexDisplay("false"), "inline")
  assert.equal(normalizeLatexDisplay(""), "block")
  assert.equal(normalizeLatexDisplay("block"), "block")
  assert.equal(normalizeLatexDisplay("true"), "block")
  assert.equal(normalizeLatexDisplay("  BLOCK "), "block")
})

test("setLatexRenderer configures and clears custom KaTeX-compatible renderer", () => {
  const calls: Array<{ tex: string; displayMode: boolean }> = []
  const renderer = {
    render(tex: string, _target: HTMLElement, options: { displayMode: boolean }) {
      calls.push({ tex, displayMode: options.displayMode })
    }
  }
  setLatexRenderer(renderer)
  try {
    const resolved = resolveLatexRenderer()
    assert.equal(resolved, renderer)
    resolved?.render("E = mc^2", {} as HTMLElement, {
      displayMode: true,
      throwOnError: false
    })
    assert.deepEqual(calls, [{ tex: "E = mc^2", displayMode: true }])
  } finally {
    setLatexRenderer(null)
  }
  assert.equal(resolveLatexRenderer(), null)
})
