import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, it } from "node:test"

import { CompletionContext } from "@codemirror/autocomplete"
import { EditorSelection, EditorState } from "@codemirror/state"
import { EditorView } from "@codemirror/view"

import type { SheafSettings } from "../src/lib/editor/settings.ts"
import type { StorageLike } from "../src/lib/editor/state.ts"
import {
  browserSpellcheck,
  checkFtmlSpelling,
  createFtmlSpellcheckLinter,
  cursorLinesChanged,
  extractSpellcheckTokens,
  PERSONAL_DICTIONARY_STORAGE_KEY,
  PersonalDictionary,
  shouldIgnoreSpellToken
} from "../src/lib/editor/sheaf/spellcheck.ts"
import {
  wikitextAssistExtensions,
  wikitextCompletionSource,
  wikitextHoverAt
} from "../src/lib/wikidot/wikitext-editor-assist.ts"

const wt = (text: string) => `[[${text}`

const stateFor = (document: string) => EditorState.create({ doc: document })

const completionsAt = async (document: string, position: number, explicit: boolean) =>
  wikitextCompletionSource(new CompletionContext(stateFor(document), position, explicit))

type FakeNode = {
  className?: string
  textContent?: string
  children: FakeNode[]
  append: (...children: FakeNode[]) => void
}

type HoverTooltipInstance = {
  source: (
    view: { state: { doc: EditorState["doc"] } },
    position: number,
    side: -1 | 1
  ) => {
    pos: number
    end?: number
    above?: boolean
    create: () => { dom: FakeNode }
  } | null
}

const hoverSourceFor = (): HoverTooltipInstance["source"] => {
  const [, hover] = wikitextAssistExtensions("en") as unknown as [
    unknown,
    { extension: unknown[] }
  ]
  const plugin = hover.extension[1] as {
    create: (
      view: { dom: { addEventListener: () => void } },
      arg: undefined
    ) => HoverTooltipInstance
  }
  return plugin.create({ dom: { addEventListener: () => {} } }, undefined).source
}

const settingsFor = (
  spellcheck: boolean,
  spellcheckNearCursor: boolean
): SheafSettings => ({
  gutters: true,
  spellcheck,
  spellcheckNearCursor,
  lineWrapping: true,
  darkMode: false,
  debugMode: false,
  restoreState: true,
  rtlPreview: false
})

describe("wikitext editor assist coverage", () => {
  let previousDocument: PropertyDescriptor | undefined

  beforeEach(() => {
    previousDocument = Object.getOwnPropertyDescriptor(globalThis, "document")
    Object.defineProperty(globalThis, "document", {
      configurable: true,
      value: {
        createElement: () => {
          const node: FakeNode = {
            children: [],
            append: (...children: FakeNode[]) => node.children.push(...children)
          }
          return node
        }
      }
    })
  })

  afterEach(() => {
    if (previousDocument) {
      Object.defineProperty(globalThis, "document", previousDocument)
    } else {
      Reflect.deleteProperty(globalThis, "document")
    }
  })

  it("completes module arguments, empty module arguments, and unknown modules", async () => {
    const automaticModuleArgument = await completionsAt(
      wt("module Backlinks pa"),
      21,
      false
    )
    assert.deepEqual(
      automaticModuleArgument?.options.map((option) => option.label),
      ["page"]
    )
    assert.equal(automaticModuleArgument?.from, 19)

    const explicitModuleArgument = await completionsAt(wt("module Backlinks "), 19, true)
    assert.deepEqual(
      explicitModuleArgument?.options.map((option) => option.label),
      ["page"]
    )
    assert.equal(explicitModuleArgument?.from, 19)

    const automaticEmptyModuleArgument = await completionsAt(
      wt("module Backlinks "),
      19,
      false
    )
    assert.equal(automaticEmptyModuleArgument, null)

    const unknownModule = await completionsAt(wt("module Unknown pa"), 19, false)
    assert.equal(unknownModule?.from, 17)
    assert.ok(unknownModule?.options.some((option) => option.label === "ListPages"))
    assert.ok(unknownModule?.options.some((option) => option.label === "Backlinks"))

    const automaticEmptyModule = await completionsAt(wt("module "), 9, false)
    assert.equal(automaticEmptyModule, null)
    const explicitEmptyModule = await completionsAt(wt("module "), 9, true)
    assert.ok(explicitEmptyModule?.options.some((option) => option.label === "TagCloud"))
    assert.equal(explicitEmptyModule?.from, 9)
  })

  it("completes block fallbacks, paired blocks, explicit syntax, and empty option lists", async () => {
    assert.equal(await completionsAt("plain", 5, false), null)
    const explicitProse = await completionsAt("plain", 5, true)
    assert.equal(explicitProse?.from, 5)
    assert.ok(explicitProse?.options.some((option) => option.label === "**strong text**"))
    assert.ok(explicitProse?.options.some((option) => option.label === "div"))

    const explicitEmptyBlock = await completionsAt("[[", 2, true)
    const explicitEmptyLabels =
      explicitEmptyBlock?.options.map((option) => option.label) ?? []
    assert.ok(explicitEmptyLabels.includes("**strong text**"))
    assert.ok(explicitEmptyLabels.includes("div"))
    assert.equal(explicitEmptyBlock?.from, 2)

    const explicitSpaceBlock = await completionsAt("[[ ", 3, true)
    assert.ok(explicitSpaceBlock?.options.some((option) => option.label === "div"))
    assert.ok(
      !explicitSpaceBlock?.options.some((option) => option.label === "**strong text**")
    )

    assert.equal(await completionsAt("[[", 2, false), null)
    assert.equal(await completionsAt("[[ ", 3, false), null)

    const explicitBlock = await completionsAt("[[di", 4, true)
    assert.ok(explicitBlock?.options.some((option) => option.label === "div"))
    assert.ok(
      !explicitBlock?.options.some((option) => option.label === "**strong text**")
    )

    const automaticNonMapBlock = await completionsAt("[[size x", 8, false)
    assert.equal(automaticNonMapBlock, null)
    const explicitNonMapBlock = await completionsAt("[[size x", 8, true)
    assert.equal(explicitNonMapBlock?.from, 2)
    assert.ok(explicitNonMapBlock?.options.some((option) => option.label === "size"))

    const automaticUnknownBlock = await completionsAt("[[unknown x", 11, false)
    assert.equal(automaticUnknownBlock, null)
    const explicitUnknownBlock = await completionsAt("[[unknown x", 11, true)
    assert.equal(explicitUnknownBlock?.from, 2)
    assert.ok(
      explicitUnknownBlock?.options.some((option) => option.label === "collapsible")
    )

    const automaticEmptyBlockArguments = await completionsAt(
      wt("collapsible "),
      14,
      false
    )
    assert.equal(automaticEmptyBlockArguments, null)
    const explicitEmptyBlockArguments = await completionsAt(wt("collapsible "), 14, true)
    assert.deepEqual(
      explicitEmptyBlockArguments?.options.map((option) => option.label),
      ["folded", "hide", "hideLocation", "show"]
    )

    const automaticEmptyArgumentList = await completionsAt("[[image x", 9, false)
    assert.equal(automaticEmptyArgumentList, null)
    const explicitEmptyArgumentList = await completionsAt("[[image x", 9, true)
    assert.equal(explicitEmptyArgumentList, null)

    for (const document of [wt("collapsible unknown=foo"), wt("collapsible folded=t")]) {
      const result = await completionsAt(document, document.length, false)
      assert.deepEqual(
        result?.options.map((option) => option.label),
        ["folded", "hide", "hideLocation", "show"]
      )
    }

    const automaticEmptyValue = await completionsAt(
      wt("collapsible hideLocation="),
      27,
      false
    )
    assert.equal(automaticEmptyValue, null)
    const explicitEmptyValue = await completionsAt(
      wt("collapsible hideLocation="),
      27,
      true
    )
    assert.deepEqual(
      explicitEmptyValue?.options.map((option) => option.label),
      ["top", "both", "bottom", "neither"]
    )
    assert.equal(explicitEmptyValue?.from, 27)
  })

  it("hovers module prefixes, module arguments, unknown modules, and malformed heads", () => {
    assert.equal(wikitextHoverAt(stateFor("ordinary prose").doc, 4), null)
    assert.equal(wikitextHoverAt(stateFor(wt("div]]")).doc, 0), null)
    assert.equal(wikitextHoverAt(stateFor(`foo${wt("div]]")}`).doc, 1), null)

    const modulePrefix = wikitextHoverAt(stateFor(wt("module Ra]]")).doc, 10)
    assert.equal(modulePrefix?.kind, "module")
    assert.equal(modulePrefix?.title, "Rate")
    assert.match(String(modulePrefix?.detail), /arguments: none/u)

    const moduleWithArguments = wikitextHoverAt(
      stateFor(wt("module Backlinks]]")).doc,
      13
    )
    assert.equal(moduleWithArguments?.kind, "module")
    assert.equal(moduleWithArguments?.title, "Backlinks")
    assert.match(String(moduleWithArguments?.detail), /arguments: page/u)

    const moduleKeyword = wikitextHoverAt(stateFor(wt("module Rate]]")).doc, 4)
    assert.equal(moduleKeyword?.kind, "block")
    assert.equal(moduleKeyword?.title, "module")

    assert.equal(wikitextHoverAt(stateFor(wt("module Unknown]]")).doc, 13), null)
    assert.equal(wikitextHoverAt(stateFor("[[ foo]]").doc, 4), null)

    const blockPrefix = wikitextHoverAt(stateFor("[[di]]").doc, 4)
    assert.equal(blockPrefix?.kind, "block")
    assert.equal(blockPrefix?.title, "div")
    assert.equal(blockPrefix?.from, 2)
    assert.equal(blockPrefix?.to, 4)

    assert.equal(wikitextHoverAt(stateFor("[[d]]").doc, 3), null)
    assert.equal(wikitextHoverAt(stateFor("[[zzz]]").doc, 4), null)
    assert.equal(wikitextHoverAt(stateFor(wt("div]]")).doc, 7), null)
    assert.equal(wikitextHoverAt(stateFor("[[!--comment]]").doc, 6), null)
  })

  it("hovers block arguments, ambiguous argument prefixes, and unmatched head text", () => {
    const argumentPrefix = wikitextHoverAt(stateFor(wt("collapsible sh]]")).doc, 14)
    assert.equal(argumentPrefix?.kind, "argument")
    assert.equal(argumentPrefix?.title, "collapsible.show")

    assert.equal(wikitextHoverAt(stateFor(wt("collapsible h]]")).doc, 15), null)
    assert.equal(wikitextHoverAt(stateFor(wt("collapsible z]]")).doc, 15), null)
    assert.equal(wikitextHoverAt(stateFor(wt("div class]]")).doc, 9), null)
    assert.equal(wikitextHoverAt(stateFor("[[unknown foo]]").doc, 11), null)
    assert.equal(wikitextHoverAt(stateFor(wt("div:foo]]")).doc, 7), null)
  })

  it("renders hover tooltips and walks neighboring positions", () => {
    const source = hoverSourceFor()
    const doc = stateFor(wt("div]]")).doc

    const fromNextPosition = source({ state: { doc } }, 6, 1)
    assert.equal(fromNextPosition?.pos, 2)
    assert.equal(fromNextPosition?.end, 5)
    assert.equal(fromNextPosition?.above, true)

    const fromPreviousPosition = source({ state: { doc } }, 3, -1)
    assert.equal(fromPreviousPosition?.pos, 2)
    assert.equal(fromPreviousPosition?.end, 5)

    assert.equal(source({ state: { doc } }, doc.length, 1), null)
    assert.equal(source({ state: { doc: stateFor("plain").doc } }, 2, 1), null)

    const moduleTooltip = source(
      { state: { doc: stateFor(wt("module Backlinks]]")).doc } },
      13,
      1
    )
    assert.equal(moduleTooltip?.pos, 9)
    const argumentTooltip = source(
      { state: { doc: stateFor(wt("collapsible folded]]")).doc } },
      15,
      1
    )
    assert.equal(argumentTooltip?.pos, 14)

    for (const tooltipCandidate of [fromNextPosition, moduleTooltip, argumentTooltip]) {
      assert.ok(tooltipCandidate)
    }
  })

  it("creates hover tooltip DOM nodes for block, module, and argument hovers", () => {
    const source = hoverSourceFor()
    const doc = stateFor(wt("div]]")).doc
    const tooltip = source({ state: { doc } }, 5, 1)
    assert.ok(tooltip)
    const dom = tooltip.create().dom
    assert.equal(dom.className, "wikitext-assist-hover wikitext-assist-hover-block")
    assert.deepEqual(
      dom.children.map((child) => [child.className, child.textContent]),
      [
        ["wikitext-assist-hover-title", "div — block"],
        ["wikitext-assist-hover-detail", "Block · head: map · body: elements"],
        [
          "wikitext-assist-hover-description",
          "Output: Element::Container(ContainerType::Div) / <div>\nbody: elements\nhead: map"
        ]
      ]
    )

    for (const [text, position] of [
      [wt("module Backlinks]]"), 13],
      [wt("collapsible folded]]"), 15]
    ] as const) {
      const candidate = source({ state: { doc: stateFor(text).doc } }, position, 1)
      assert.ok(candidate)
      const rendered = candidate.create().dom
      assert.match(String(rendered.className), /^wikitext-assist-hover /u)
      assert.equal(rendered.children.length, 3)
    }
  })
})

describe("sheaf spellcheck coverage", () => {
  const dictionaryWithoutSuggestions = {
    locale: "en",
    hasWord: (word: string) => word === "known"
  }

  it("normalizes personal dictionary entries and removal results", () => {
    const dictionary = new PersonalDictionary()
    assert.deepEqual(dictionary.list(), [])
    dictionary.add("  Zebra ")
    dictionary.add("alpha")
    dictionary.add("")
    dictionary.add("   ")
    assert.equal(dictionary.has("ZEBRA"), true)
    assert.equal(dictionary.has("  absent  "), false)
    assert.deepEqual(dictionary.list(), ["alpha", "zebra"])
    assert.equal(dictionary.remove(" ALPHA "), true)
    assert.equal(dictionary.remove("alpha"), false)
    assert.equal(dictionary.remove("   "), false)
    assert.deepEqual(dictionary.list(), ["zebra"])

    const seeded = new PersonalDictionary(["  One ", "", "TWO", "one"])
    assert.deepEqual(seeded.list(), ["one", "two"])
  })

  it("saves and loads personal dictionaries through forgiving storage adapters", () => {
    const entries = new Map<string, string>()
    const storage: StorageLike = {
      getItem: (key) => entries.get(key) ?? null,
      setItem: (key, value) => {
        entries.set(key, value)
      },
      removeItem: (key) => {
        entries.delete(key)
      }
    }

    const saved = new PersonalDictionary([" Beta ", "alpha"])
    assert.equal(saved.save(storage), true)
    assert.equal(
      entries.get(PERSONAL_DICTIONARY_STORAGE_KEY),
      JSON.stringify(["alpha", "beta"])
    )
    assert.deepEqual(PersonalDictionary.load(storage).list(), ["alpha", "beta"])
    assert.equal(saved.save(null), false)
    assert.equal(saved.save(undefined), false)
    assert.deepEqual(PersonalDictionary.load(null).list(), [])
    assert.deepEqual(PersonalDictionary.load(undefined).list(), [])

    const storageWith = (getItem: StorageLike["getItem"]): StorageLike => ({
      getItem,
      setItem: () => {},
      removeItem: () => {}
    })

    assert.deepEqual(PersonalDictionary.load(storageWith(() => null)).list(), [])
    assert.deepEqual(PersonalDictionary.load(storageWith(() => "")).list(), [])
    assert.deepEqual(PersonalDictionary.load(storageWith(() => "{")).list(), [])
    assert.deepEqual(
      PersonalDictionary.load(storageWith(() => JSON.stringify({ word: "x" }))).list(),
      []
    )
    assert.deepEqual(
      PersonalDictionary.load(
        storageWith(() => JSON.stringify(["Term", 4, null, "  Other ", false]))
      ).list(),
      ["other", "term"]
    )
    assert.deepEqual(
      PersonalDictionary.load(
        storageWith(() => {
          throw new Error("storage unavailable")
        })
      ).list(),
      []
    )

    const rejectingStorage: StorageLike = {
      getItem: () => null,
      setItem: () => {
        throw new Error("quota exceeded")
      },
      removeItem: () => {}
    }
    assert.equal(saved.save(rejectingStorage), false)
  })

  it("classifies acronyms, numbers, camelCase, and ordinary words for spellcheck", () => {
    for (const ignored of [
      "",
      "a",
      "A",
      "SCP",
      "AB_1",
      "__",
      "abc1",
      "camelCase",
      "iPhone"
    ]) {
      assert.equal(shouldIgnoreSpellToken(ignored), true, ignored)
    }
    for (const kept of ["hello", "Hello", "don't", "well-known", "scp"]) {
      assert.equal(shouldIgnoreSpellToken(kept), false, kept)
    }
  })

  it("masks markup and keeps token offsets aligned with the original source", () => {
    assert.deepEqual(extractSpellcheckTokens(""), [])
    assert.deepEqual(extractSpellcheckTokens("日本"), [])
    assert.deepEqual(extractSpellcheckTokens("[[code language=rust]]hidden[[/code]]"), [])
    assert.deepEqual(extractSpellcheckTokens("[[CODE]]Hidden[[/CODE]]"), [])
    assert.deepEqual(extractSpellcheckTokens(wt("html]]<b>hidden</b>[[/html]]")), [])
    assert.deepEqual(extractSpellcheckTokens("[!-- hidden --]"), [])
    assert.deepEqual(extractSpellcheckTokens("@@hidden@@"), [])
    assert.deepEqual(
      extractSpellcheckTokens("http://example.org/Hidden HTTPS://EXAMPLE.ORG/SECRET"),
      []
    )
    assert.deepEqual(
      extractSpellcheckTokens(wt(`div class="x"]]kept[[/div]]`)).map((t) => t.word),
      ["kept"]
    )
    assert.deepEqual(
      extractSpellcheckTokens("don't well-known x").map((token) => token.word),
      ["don't", "well-known"]
    )

    const mixed = "[[code]]skip[[/code]] visible don't"
    const tokens = extractSpellcheckTokens(mixed)
    assert.deepEqual(
      tokens.map((token) => token.word),
      ["visible", "don't"]
    )
    for (const token of tokens) {
      assert.equal(mixed.slice(token.from, token.to), token.word)
    }
  })

  it("checks case-sensitive, lowercase, personal, and suggested dictionaries", () => {
    const exactCalls: string[] = []
    const exactDictionary = {
      locale: "en",
      hasWord(word: string) {
        exactCalls.push(word)
        return word === "Proper"
      }
    }
    assert.deepEqual(checkFtmlSpelling("Proper all", exactDictionary), [
      {
        from: 7,
        to: 10,
        severity: "info",
        message: 'Unknown word "all" (en).'
      }
    ])
    assert.deepEqual(exactCalls, ["Proper", "all", "all"])

    const lowerCalls: string[] = []
    const lowerDictionary = {
      locale: "en",
      hasWord(word: string) {
        lowerCalls.push(word)
        return word === "known"
      }
    }
    assert.deepEqual(checkFtmlSpelling("Known", lowerDictionary), [])
    assert.deepEqual(lowerCalls, ["Known", "known"])

    const personalCalls: string[] = []
    const personalDictionary = {
      locale: "en",
      hasWord(word: string) {
        personalCalls.push(word)
        return false
      }
    }
    const personal = new PersonalDictionary(["Custom"])
    assert.deepEqual(
      checkFtmlSpelling("custom Other", personalDictionary, personal).map(
        (diagnostic) => diagnostic.message
      ),
      ['Unknown word "Other" (en).']
    )
    assert.deepEqual(personalCalls, ["Other", "other"])

    const suggestions: string[] = []
    const suggestedDictionary = {
      locale: "fr",
      hasWord: () => false,
      suggest(word: string) {
        suggestions.push(word)
        return ["fix", "fixed", "fixes", "extra"]
      }
    }
    assert.deepEqual(checkFtmlSpelling("Typo", suggestedDictionary), [
      {
        from: 0,
        to: 4,
        severity: "info",
        message: 'Unknown word "Typo" (fr). Suggestions: fix, fixed, fixes'
      }
    ])
    assert.deepEqual(suggestions, ["Typo"])

    const emptySuggestions = {
      locale: "en",
      hasWord: () => false,
      suggest: () => []
    }
    assert.equal(
      checkFtmlSpelling("typo", emptySuggestions)[0]?.message,
      'Unknown word "typo" (en).'
    )
    assert.equal(
      checkFtmlSpelling("typo", dictionaryWithoutSuggestions)[0]?.message,
      'Unknown word "typo" (en).'
    )
  })

  it("detects cursor line transitions for single and multiple selections", () => {
    const base = EditorState.create({
      doc: "one\ntwo\nthree",
      extensions: EditorState.allowMultipleSelections.of(true)
    })
    assert.equal(
      cursorLinesChanged({ selectionSet: false, startState: base, state: base }),
      false
    )

    const sameLine = base.update({ selection: EditorSelection.cursor(1) }).state
    assert.equal(
      cursorLinesChanged({ selectionSet: true, startState: base, state: sameLine }),
      false
    )

    const nextLine = base.update({ selection: EditorSelection.cursor(4) }).state
    assert.equal(
      cursorLinesChanged({ selectionSet: true, startState: base, state: nextLine }),
      true
    )

    const multipleLines = base.update({
      selection: EditorSelection.create([
        EditorSelection.cursor(0),
        EditorSelection.cursor(4)
      ])
    }).state
    assert.equal(
      cursorLinesChanged({
        selectionSet: true,
        startState: base,
        state: multipleLines
      }),
      true
    )
    assert.equal(
      cursorLinesChanged({
        selectionSet: true,
        startState: multipleLines,
        state: base
      }),
      true
    )

    const sameLineMultiple = base.update({
      selection: EditorSelection.create([
        EditorSelection.cursor(0),
        EditorSelection.cursor(1)
      ])
    }).state
    assert.equal(
      cursorLinesChanged({
        selectionSet: true,
        startState: base,
        state: sameLineMultiple
      }),
      false
    )
  })

  it("configures browser spellcheck attributes and near-cursor line decorations", () => {
    const attrOnly = EditorState.create({
      doc: "abc\ndef",
      extensions: browserSpellcheck(settingsFor(true, false))
    })
    assert.deepEqual(attrOnly.facet(EditorView.contentAttributes), [
      { spellcheck: "true" }
    ])
    assert.equal(attrOnly.facet(EditorView.decorations).length, 0)

    const disabled = EditorState.create({
      doc: "abc",
      extensions: browserSpellcheck(settingsFor(false, false))
    })
    assert.deepEqual(disabled.facet(EditorView.contentAttributes), [
      { spellcheck: "false" }
    ])
    assert.equal(disabled.facet(EditorView.decorations).length, 0)

    const disabledNear = EditorState.create({
      doc: "abc",
      extensions: browserSpellcheck(settingsFor(false, true))
    })
    assert.deepEqual(disabledNear.facet(EditorView.contentAttributes), [
      { spellcheck: "false" }
    ])
    assert.equal(disabledNear.facet(EditorView.decorations).length, 0)

    const nearCursor = EditorState.create({
      doc: "abc\ndef ghi",
      selection: EditorSelection.create([
        EditorSelection.cursor(1),
        EditorSelection.cursor(5)
      ]),
      extensions: [
        EditorState.allowMultipleSelections.of(true),
        browserSpellcheck(settingsFor(true, true))
      ]
    })
    assert.deepEqual(nearCursor.facet(EditorView.contentAttributes), [
      { spellcheck: "false" }
    ])
    const decorationSets = nearCursor.facet(EditorView.decorations) as unknown as {
      between: (
        from: number,
        to: number,
        fn: (
          from: number,
          to: number,
          value: { spec: { attributes?: Record<string, string> } }
        ) => void
      ) => void
    }[]
    assert.equal(decorationSets.length, 1)
    const ranges: {
      from: number
      to: number
      attributes: Record<string, string> | undefined
    }[] = []
    decorationSets[0]!.between(0, nearCursor.doc.length, (from, to, value) => {
      ranges.push({ from, to, attributes: value.spec.attributes })
    })
    assert.deepEqual(ranges, [
      { from: 0, to: 0, attributes: { spellcheck: "true" } },
      { from: 4, to: 4, attributes: { spellcheck: "true" } }
    ])
  })

  it("reuses masked markup across cursor-only updates and refreshes after edits", () => {
    const lint = createFtmlSpellcheckLinter(
      dictionaryWithoutSuggestions,
      new PersonalDictionary(["Custom"]),
      true
    )
    const doc = "[[code]]hidden[[/code]]\ntypo Custom"
    let state = EditorState.create({ doc, selection: { anchor: 0 } })
    const words = (input: EditorState) =>
      lint({ state: input }).map(({ from, to }) => input.sliceDoc(from, to))

    assert.deepEqual(words(state), [])
    state = state.update({ selection: { anchor: doc.length } }).state
    assert.deepEqual(words(state), ["typo"])

    state = state.update({
      changes: { from: doc.length, insert: " edited" }
    }).state
    assert.deepEqual(words(state), ["typo", "edited"])

    const defaultLint = createFtmlSpellcheckLinter(dictionaryWithoutSuggestions)
    assert.deepEqual(
      defaultLint({ state: EditorState.create({ doc: "known typo" }) }).map(
        ({ from, to }) => [from, to]
      ),
      [[6, 10]]
    )
  })
})
