import assert from "node:assert/strict"
import test from "node:test"

import {
  compileSassSource,
  MAX_SASS_SOURCE_BYTES
} from "../src/lib/server/sass-compile.ts"

test("compiles SCSS variables, nesting, and compressed output", () => {
  const result = compileSassSource({
    source: "$accent: #b01; .box { a { color: $accent; } }",
    style: "compressed"
  })
  assert.equal(result.ok, true)
  if (result.ok) {
    assert.equal(result.css.trim(), ".box a{color:#b01}")
  }
})

test("compiles indented Sass syntax", () => {
  const result = compileSassSource({
    source: "$fg: #222\n.card\n  color: $fg\n",
    syntax: "indented",
    style: "compressed"
  })
  assert.equal(result.ok, true)
  if (result.ok) {
    assert.equal(result.css.trim(), ".card{color:#222}")
  }
})

test("reports syntax errors with line and column metadata", () => {
  const result = compileSassSource({
    source: ".broken { color: ; }"
  })
  assert.equal(result.ok, false)
  if (!result.ok) {
    assert.equal(result.status, 400)
    assert.ok(result.error.length > 0)
    assert.equal(typeof result.line, "number")
  }
})

test("blocks filesystem imports and oversized inputs", () => {
  const importResult = compileSassSource({
    source: '@use "nonexistent-local-file";'
  })
  assert.equal(importResult.ok, false)

  const hugeResult = compileSassSource({
    source: "a".repeat(MAX_SASS_SOURCE_BYTES + 1)
  })
  assert.equal(hugeResult.ok, false)
  if (!hugeResult.ok) {
    assert.equal(hugeResult.status, 413)
  }
})
