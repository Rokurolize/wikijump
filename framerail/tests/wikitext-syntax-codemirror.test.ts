import assert from "node:assert/strict"
import test from "node:test"

import type { EditorView } from "@codemirror/view"

import {
  diagnoseWikitextForCodeMirror,
  ftmlLinterSource,
  WIKITEXT_SYNTAX_SOURCE,
  wikitextLinterSource
} from "../src/lib/editor/sheaf/ftml-language-service.ts"

const viewFor = (source: string) =>
  ({
    state: {
      doc: {
        toString: () => source
      }
    }
  }) as EditorView

test("the CodeMirror adapter preserves UTF-16 ranges and diagnostic identity", () => {
  const source = "日本😀[[div]]"
  const result = diagnoseWikitextForCodeMirror(source)
  assert.equal(result.length, 1)
  assert.deepEqual(result[0], {
    from: "日本😀".length,
    to: source.length,
    severity: "error",
    source: WIKITEXT_SYNTAX_SOURCE,
    message: "Unclosed [[div]] block"
  })
})

test("the structural linter source reads the current CodeMirror document", () => {
  assert.deepEqual(wikitextLinterSource(viewFor("[[div]]valid[[/div]]")), [])
  const result = wikitextLinterSource(viewFor("[[div]][[span]]x[[/div]][[/span]]"))
  assert.equal(result.length, 1)
  assert.equal(result[0].source, WIKITEXT_SYNTAX_SOURCE)
  assert.equal(result[0].severity, "error")
  assert.equal(result[0].message, "Crossed [[/span]] closer")
  assert.equal(result[0].from, 24)
  assert.equal(result[0].to, 33)
})

test("the Sheaf linter keeps legacy coverage outside the structural scanner contract", () => {
  const result = ftmlLinterSource(viewFor("[[div]][[table]]"))
  assert.deepEqual(
    result.map(({ source, message }) => [source, message]),
    [
      [WIKITEXT_SYNTAX_SOURCE, "Unclosed [[div]] block"],
      ["ftml", "Unclosed [[table]] block."]
    ]
  )
})

test("the Sheaf linter does not duplicate canonical block pairing findings", () => {
  const result = ftmlLinterSource(viewFor("[[div]][[span]]x[[/div]][[/span]]"))
  assert.equal(result.length, 1)
  assert.equal(result[0].source, WIKITEXT_SYNTAX_SOURCE)
  assert.equal(result[0].message, "Crossed [[/span]] closer")
})
