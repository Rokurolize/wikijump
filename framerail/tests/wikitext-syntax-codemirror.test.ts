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

test("the CodeMirror adapter keeps UTF-16 ranges and explains the finding", () => {
  const source = "日本😀[[span]]"
  const [diagnostic, ...rest] = diagnoseWikitextForCodeMirror(source)
  assert.deepEqual(rest, [])
  assert.deepEqual([diagnostic.from, diagnostic.to], [4, source.length])
  assert.equal(diagnostic.severity, "error")
  assert.equal(diagnostic.source, WIKITEXT_SYNTAX_SOURCE)
  assert.match(diagnostic.message, /^\[\[span\]\] does not seem to be closed\nWrite /u)
  assert.equal(diagnostic.actions, undefined)
  assert.match(
    diagnoseWikitextForCodeMirror(source, "ja")[0].message,
    /^\[\[span\]\]が閉じられていないようです\n/u
  )
  assert.equal(diagnoseWikitextForCodeMirror("[[span]]".repeat(500)).length, 200)
})

test("the tooltip separates the title from the help text", () => {
  type FakeNode = { className?: string; textContent?: string; children: FakeNode[] }
  const createElement = () => {
    const node = {
      children: [] as FakeNode[],
      append: (...children: FakeNode[]) => node.children.push(...children)
    }
    return node
  }
  Object.defineProperty(globalThis, "document", {
    configurable: true,
    value: { createElement }
  })
  try {
    const [diagnostic] = diagnoseWikitextForCodeMirror("[[span]]")
    const dom = diagnostic.renderMessage?.({} as EditorView) as unknown as FakeNode
    assert.deepEqual(
      dom.children.map((child) => [child.className, child.textContent]),
      [
        ["wikitext-lint-title", "[[span]] does not seem to be closed"],
        [
          undefined,
          "Write [[/span]] where the block should end. Until then, [[span]] may show up as plain text."
        ]
      ]
    )
  } finally {
    Reflect.deleteProperty(globalThis, "document")
  }
})

test("the fix action follows a finding that has moved", () => {
  const [diagnostic] = diagnoseWikitextForCodeMirror("[[[page|text]]", "ja")
  const [action] = diagnostic.actions ?? []
  assert.equal(action.name, "直す")
  const changes: unknown[] = []
  const view = {
    dispatch: (transaction: { changes: unknown }) => changes.push(transaction.changes)
  } as unknown as EditorView
  action.apply(view, 5, 19)
  assert.deepEqual(changes, [{ from: 19, to: 19, insert: "]" }])
})

test("the linter source reads the current CodeMirror document", () => {
  const lint = wikitextLinterSource()
  assert.deepEqual(lint(viewFor("[[span]]valid[[/span]]")), [])
  const result = lint(viewFor("[[size 80%]][[span]]x[[/size]][[/span]]"))
  assert.equal(result.length, 1)
  assert.match(result[0].message, /^\[\[\/span\]\] seems to be out of order/u)
  assert.deepEqual([result[0].from, result[0].to], [30, 39])
})

test("the Sheaf linter reports every paired tag once", () => {
  const result = ftmlLinterSource(viewFor("[[div]]\n[[table]]"))
  assert.deepEqual(
    result.map(({ from, source }) => [from, source]),
    [
      [0, WIKITEXT_SYNTAX_SOURCE],
      [8, WIKITEXT_SYNTAX_SOURCE]
    ]
  )
})
