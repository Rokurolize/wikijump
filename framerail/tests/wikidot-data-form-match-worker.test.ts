import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, test } from "node:test"

type MatchField = {
  name: string
  pattern: string
  value: string
}

type MatchResult =
  | { kind: "complete"; results: { name: string; matches: boolean }[] }
  | { kind: "invalid"; name: string }

type MatchWorkerScope = {
  onmessage: ((event: MessageEvent<{ fields: MatchField[] }>) => void) | null
  postMessage: (message: MatchResult) => void
}

const posted: MatchResult[] = []
const workerScope: MatchWorkerScope = {
  onmessage: null,
  postMessage: (message) => {
    posted.push(message)
  }
}

describe("wikidot data form match worker", () => {
  let originalSelfDescriptor: PropertyDescriptor | undefined

  beforeEach(async () => {
    posted.length = 0
    originalSelfDescriptor = Object.getOwnPropertyDescriptor(globalThis, "self")
    Object.defineProperty(globalThis, "self", {
      configurable: true,
      writable: true,
      value: workerScope
    })
    await import("../src/lib/wikidot/wikidot-data-form-match.worker.ts")
  })

  afterEach(() => {
    posted.length = 0
    if (originalSelfDescriptor) {
      Object.defineProperty(globalThis, "self", originalSelfDescriptor)
    } else {
      Reflect.deleteProperty(globalThis, "self")
    }
    originalSelfDescriptor = undefined
  })

  const run = (fields: MatchField[]): MatchResult[] => {
    const handler = workerScope.onmessage
    assert.ok(handler)
    posted.length = 0
    handler({ data: { fields } } as MessageEvent<{ fields: MatchField[] }>)
    return [...posted]
  }

  test("matches delimited patterns and preserves field order and names", () => {
    assert.deepEqual(
      run([
        { name: "matched", pattern: "/^ok-[0-9]+$/", value: "ok-42" },
        { name: "unmatched", pattern: "/^ok-[0-9]+$/", value: "bad" },
        { name: "slashed", pattern: "/^a\\/b$/", value: "a/b" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "matched", matches: true },
            { name: "unmatched", matches: false },
            { name: "slashed", matches: true }
          ]
        }
      ]
    )
  })

  test("an empty field list completes with no results", () => {
    assert.deepEqual(run([]), [{ kind: "complete", results: [] }])
  })

  test("an empty pattern still matches every value", () => {
    assert.deepEqual(run([{ name: "empty", pattern: "//", value: "" }]), [
      { kind: "complete", results: [{ name: "empty", matches: true }] }
    ])
  })

  test("non-delimited patterns report a non-match instead of aborting", () => {
    assert.deepEqual(
      run([
        { name: "plain", pattern: "abc", value: "abc" },
        { name: "unclosed", pattern: "/abc", value: "abc" },
        { name: "numeric-flag", pattern: "/abc/1", value: "abc" },
        { name: "valid", pattern: "/^abc$/", value: "abc" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "plain", matches: false },
            { name: "unclosed", matches: false },
            { name: "numeric-flag", matches: false },
            { name: "valid", matches: true }
          ]
        }
      ]
    )
  })

  test("unsupported flags report a non-match instead of aborting", () => {
    assert.deepEqual(
      run([
        { name: "global", pattern: "/abc/g", value: "abc" },
        { name: "sticky", pattern: "/abc/y", value: "abc" },
        { name: "uppercase", pattern: "/abc/I", value: "abc" },
        { name: "valid", pattern: "/abc/i", value: "ABC" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "global", matches: false },
            { name: "sticky", matches: false },
            { name: "uppercase", matches: false },
            { name: "valid", matches: true }
          ]
        }
      ]
    )
  })

  test("supports the i, m, s, and u flags", () => {
    assert.deepEqual(
      run([
        { name: "ignore-case", pattern: "/^abc$/i", value: "ABC" },
        { name: "multiline", pattern: "/^b$/m", value: "a\nb\nc" },
        { name: "dot-all", pattern: "/^a.b$/s", value: "a\nb" },
        { name: "unicode", pattern: "/^\\p{Letter}+$/u", value: "é" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "ignore-case", matches: true },
            { name: "multiline", matches: true },
            { name: "dot-all", matches: true },
            { name: "unicode", matches: true }
          ]
        }
      ]
    )
  })

  test("duplicate flags are collapsed before constructing the regular expression", () => {
    assert.deepEqual(
      run([
        { name: "duplicate-i", pattern: "/^ok$/ii", value: "OK" },
        { name: "duplicate-x", pattern: "/^a b$/xx", value: "ab" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "duplicate-i", matches: true },
            { name: "duplicate-x", matches: true }
          ]
        }
      ]
    )
  })

  test("the x flag ignores unescaped whitespace outside character classes", () => {
    assert.deepEqual(
      run([
        { name: "matched", pattern: "/^a b\tc$/x", value: "abc" },
        { name: "literal-space", pattern: "/^a b$/x", value: "a b" },
        { name: "escaped-space", pattern: "/^a\\ b$/x", value: "a b" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "matched", matches: true },
            { name: "literal-space", matches: false },
            { name: "escaped-space", matches: true }
          ]
        }
      ]
    )
  })

  test("the x flag treats unescaped hashes as comments until newline or carriage return", () => {
    assert.deepEqual(
      run([
        { name: "no-newline", pattern: "/^a# trailing comment$/x", value: "a" },
        { name: "lf-comment", pattern: "/^a#comment\nb$/x", value: "ab" },
        { name: "cr-comment", pattern: "/^a#comment\rb$/x", value: "ab" },
        { name: "escaped-hash", pattern: "/^a\\#b$/x", value: "a#b" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "no-newline", matches: true },
            { name: "lf-comment", matches: true },
            { name: "cr-comment", matches: true },
            { name: "escaped-hash", matches: true }
          ]
        }
      ]
    )
  })

  test("the x flag preserves escapes and character class contents", () => {
    assert.deepEqual(
      run([
        { name: "space-in-class", pattern: "/^[ ]$/x", value: " " },
        { name: "hash-in-class", pattern: "/^[#]$/x", value: "#" },
        { name: "open-bracket-in-class", pattern: "/^[[]$/x", value: "[" },
        { name: "escaped-close-in-class", pattern: "/^[\\]]$/x", value: "]" },
        { name: "close-bracket-outside-class", pattern: "/^a]b$/x", value: "a]b" },
        { name: "escaped-backslash", pattern: "/^a\\\\b$/x", value: "a\\b" }
      ]),
      [
        {
          kind: "complete",
          results: [
            { name: "space-in-class", matches: true },
            { name: "hash-in-class", matches: true },
            { name: "open-bracket-in-class", matches: true },
            { name: "escaped-close-in-class", matches: true },
            { name: "close-bracket-outside-class", matches: true },
            { name: "escaped-backslash", matches: true }
          ]
        }
      ]
    )
  })

  test("an invalid regular expression aborts the batch with the failing field name", () => {
    assert.deepEqual(
      run([
        { name: "valid-before", pattern: "/^ok$/", value: "ok" },
        { name: "broken", pattern: "/(/", value: "anything" },
        { name: "never-reached", pattern: "/^ok$/", value: "ok" }
      ]),
      [{ kind: "invalid", name: "broken" }]
    )
  })

  test("an extended pattern left with a trailing escape is reported invalid", () => {
    assert.deepEqual(run([{ name: "dangling-escape", pattern: "/^a\\/x", value: "a" }]), [
      { kind: "invalid", name: "dangling-escape" }
    ])
  })
})
