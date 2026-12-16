import assert from "node:assert/strict"
import test from "node:test"

import { compareSourceLines } from "../src/lib/translate-source-diff.ts"

test("normalizes CRLF and CR while retaining a final blank line", () => {
  const diff = compareSourceLines("a\r\nb\rc\n", "甲\n乙\n丙")
  assert.equal(diff.sourceLines, 4)
  assert.equal(diff.targetLines, 3)
  assert.equal(diff.delta, -1)
  assert.deepEqual(diff.mismatches, [4])
  assert.deepEqual(
    diff.rows.map((row) => row.left),
    ["a", "b", "c", ""]
  )
  assert.equal(diff.rows[3].right, undefined)
})

test("empty documents have zero lines, and an absent line differs from a blank", () => {
  const empty = compareSourceLines("", "")
  assert.equal(empty.delta, 0)
  assert.deepEqual(empty.rows, [])
  assert.deepEqual(empty.mismatches, [])
  const added = compareSourceLines("", "\nx\n")
  assert.equal(added.delta, 3)
  assert.deepEqual(added.mismatches, [1, 2, 3])
  assert.deepEqual(compareSourceLines("x\ny", "").mismatches, [1, 2])
})

test("paired tags ignore case, underscores and translated attributes", () => {
  for (const tag of ["collapsible", "div", "tab", "span"]) {
    const diff = compareSourceLines(
      `[[${tag.toUpperCase()}_ title="Hi"]]\n[[/${tag}]]`,
      `[[${tag} 例]]\n[[/${tag}]]`
    )
    const entry = diff.tags.find((item) => item.tag === tag)!
    assert.equal(entry.source.open, 1)
    assert.equal(entry.source.close, 1)
    assert.ok(entry.parity && entry.balanced)
    assert.deepEqual(diff.mismatches, [])
  }
})

test("reports extra closes and remaining opens even when totals match", () => {
  const diff = compareSourceLines("[[/div]]\n[[div]]", "[[div]]\n[[/div]]")
  const div = diff.tags.find((item) => item.tag === "div")!
  assert.ok(div.parity)
  assert.equal(div.balanced, false)
  assert.deepEqual(div.source.extra, [1])
  assert.deepEqual(div.source.unclosed, [2])
  assert.deepEqual(diff.mismatches, [1, 2])
})

test("directives allow standalone modules and compare optional closing tags", () => {
  const text = "[[include x\n|a=b]]\n[[Module Rate]]\n[[module CSS]]"
  const diff = compareSourceLines(text, `${text}\n[[/MODULE]]`)
  const include = diff.tags.find((item) => item.tag === "include")!
  const module = diff.tags.find((item) => item.tag === "module")!
  assert.equal(include.source.open, 1)
  assert.ok(include.balanced && include.parity)
  assert.equal(module.target.open, 2)
  assert.equal(module.target.close, 1)
  assert.ok(module.balanced && !module.parity)
  assert.deepEqual(diff.mismatches, [5])
  assert.ok(compareSourceLines("[[/module]]", "").tags.some((item) => !item.balanced))
})

test("detects whitespace drift, different ordering and repeated tags but ignores prose", () => {
  const diff = compareSourceLines(
    "hello\n \t\n[[div]][[span]]\n[[include x]][[include y]]\n\t",
    "こんにちは\n文\n[[span]][[div]]\n[[include z]]\n "
  )
  assert.equal(diff.delta, 0)
  assert.deepEqual(diff.mismatches, [2, 3, 4])
  assert.ok(diff.tags.some((item) => item.tag === "include" && !item.parity))
})

test("ignores links, longer tag names and unfinished markup", () => {
  const diff = compareSourceLines("[[[div]]][[tabview]][[spanish]][[div x", "文")
  assert.deepEqual(diff.mismatches, [])
  assert.ok(diff.tags.every((item) => item.parity))
})
