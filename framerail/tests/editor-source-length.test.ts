import assert from "node:assert/strict"
import test from "node:test"

import {
  MAX_PAGE_SOURCE_LENGTH,
  countPageSourceCharacters,
  formatPageSourceLength
} from "../src/lib/wikidot/editor-source-length.ts"

test("source length uses Deepwell's enforced maximum", () => {
  assert.equal(MAX_PAGE_SOURCE_LENGTH, 200_001)
})

test("source length counts Unicode characters instead of UTF-16 code units", () => {
  assert.equal(countPageSourceCharacters(""), 0)
  assert.equal(countPageSourceCharacters("abc"), 3)
  assert.equal(countPageSourceCharacters("あいう"), 3)
  assert.equal(countPageSourceCharacters("a😀b"), 3)
  assert.equal(countPageSourceCharacters("😀😀"), 2)
})

test("counter shows current and maximum source length", () => {
  assert.equal(formatPageSourceLength(""), "0/200001")
  assert.equal(formatPageSourceLength("abc"), "3/200001")
})

test("counter stays accurate at the save boundary", () => {
  const atLimit = "あ".repeat(MAX_PAGE_SOURCE_LENGTH)
  assert.equal(countPageSourceCharacters(atLimit), MAX_PAGE_SOURCE_LENGTH)
  assert.equal(formatPageSourceLength(atLimit), "200001/200001")
  assert.equal(formatPageSourceLength(`${atLimit}あ`), "200002/200001")
})
