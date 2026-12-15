import { EditorSelection, EditorState } from "@codemirror/state"
import assert from "node:assert/strict"
import { describe, it } from "node:test"

import {
  createFtmlSpellcheckLinter,
  cursorLinesChanged,
  PersonalDictionary
} from "../src/lib/editor/sheaf/spellcheck.ts"

const dictionary = { locale: "en", hasWord: (word: string) => word === "known" }

describe("Sheaf spellcheck scope", () => {
  it("checks the whole document by default regardless of cursor position", () => {
    const lint = createFtmlSpellcheckLinter(dictionary)
    const doc = "frst\nknown\nlastt"
    for (const anchor of [0, 5, doc.length]) {
      const state = EditorState.create({ doc, selection: { anchor } })
      assert.deepEqual(
        lint({ state }).map(({ from, to }) => [from, to]),
        [
          [0, 4],
          [11, 16]
        ]
      )
    }
  })

  it("replaces diagnostics on line changes without looking up distant words", () => {
    const lookups = new Set<string>()
    const lint = createFtmlSpellcheckLinter(
      {
        ...dictionary,
        hasWord(word) {
          lookups.add(word)
          return dictionary.hasWord(word)
        }
      },
      undefined,
      true
    )
    const doc = "frst\n\n😀 known lastt"
    let state = EditorState.create({ doc })
    const move = (anchor: number, refresh: boolean) => {
      const startState = state
      state = state.update({ selection: { anchor } }).state
      assert.equal(cursorLinesChanged({ startState, state, selectionSet: true }), refresh)
      lookups.clear()
      return lint({ state }).map(({ from, to }) => [from, to])
    }
    assert.deepEqual(move(4, false), [[0, 4]])
    assert.deepEqual([...lookups], ["frst"])
    assert.deepEqual(move(5, true), [])
    assert.equal(lookups.size, 0)
    assert.deepEqual(move(6, true), [[doc.indexOf("lastt"), doc.length]])
    assert.deepEqual([...lookups], ["known", "lastt"])
    assert.deepEqual(move(doc.length, false), [[doc.indexOf("lastt"), doc.length]])
    assert.deepEqual(move(0, true), [[0, 4]])
  })

  it("uses the head of a selection in either direction and deduplicates cursor lines", () => {
    const lint = createFtmlSpellcheckLinter(dictionary, undefined, true)
    const doc = "frst\nmiddle\nlastt"
    const state = EditorState.create({
      doc,
      extensions: EditorState.allowMultipleSelections.of(true)
    })
    const words = (selection: EditorSelection) =>
      lint({ state: state.update({ selection }).state }).map(({ from, to }) =>
        doc.slice(from, to)
      )
    assert.deepEqual(words(EditorSelection.single(0, doc.length)), ["lastt"])
    assert.deepEqual(words(EditorSelection.single(doc.length, 0)), ["frst"])
    assert.deepEqual(
      words(
        EditorSelection.create([
          EditorSelection.cursor(0),
          EditorSelection.cursor(2),
          EditorSelection.cursor(doc.length)
        ])
      ),
      ["frst", "lastt"]
    )
  })

  it("preserves multiline FTML exclusions, personal words and offsets across edits", () => {
    const lint = createFtmlSpellcheckLinter(
      dictionary,
      new PersonalDictionary(["Sheaf"]),
      true
    )
    for (const [open, close] of [
      ["[[code]]", "[[/code]]"],
      ["[[html]]", "[[/html]]"],
      ["[!--", "--]"],
      ["@@", "@@"]
    ]) {
      const doc = `${open}\nskipped ${close} Sheaf typo https://example.org`
      const state = EditorState.create({ doc, selection: { anchor: doc.length } })
      const words = (state: EditorState) =>
        lint({ state }).map(({ from, to }) => state.sliceDoc(from, to))
      assert.deepEqual(words(state), ["typo"])
      const edited = state.update({
        changes: { from: open.length + 1, to: doc.length, insert: "changed" }
      }).state
      assert.deepEqual(words(edited), ["changed"])
    }
    assert.deepEqual(lint({ state: EditorState.create() }), [])
    assert.deepEqual(
      lint({ state: EditorState.create({ doc: "typo\n", selection: { anchor: 5 } }) }),
      []
    )
  })
})
