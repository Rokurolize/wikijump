import assert from "node:assert/strict"
import test from "node:test"

import { pageSourceLineCount } from "../src/routes/(app)/[slug]/[...extra]/page-source-lines.ts"

test("pageSourceLineCount counts empty source as one line", () => {
  assert.equal(pageSourceLineCount(""), 1)
})

test("pageSourceLineCount counts logical lines", () => {
  assert.equal(pageSourceLineCount("one"), 1)
  assert.equal(pageSourceLineCount("one\ntwo"), 2)
  assert.equal(pageSourceLineCount("one\ntwo\nthree"), 3)
})

test("pageSourceLineCount counts a trailing newline as another line", () => {
  assert.equal(pageSourceLineCount("one\n"), 2)
  assert.equal(pageSourceLineCount("one\ntwo\n"), 3)
})

test("pageSourceLineCount handles CRLF line endings", () => {
  assert.equal(pageSourceLineCount("one\r\ntwo\r\nthree"), 3)
})
