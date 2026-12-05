import assert from "node:assert/strict"
import test from "node:test"

import {
  buildRevisionDiffView,
  formatRevisionDiffGapLabel,
  INITIAL_REVISION_DIFF_MODE,
  revisionDiffHasGaps
} from "../src/lib/revision-diff-hunks.ts"

type Line = { kind: "added" | "removed" | "unchanged"; text: string }

const makeLines = (changedIndexes: readonly number[], count = 60): Line[] =>
  Array.from({ length: count }, (_value, index) => ({
    kind: changedIndexes.includes(index) ? "added" : "unchanged",
    text: `line ${index}`
  }))

const lineIndexes = (segments: ReturnType<typeof buildRevisionDiffView>) =>
  segments.flatMap((segment) => (segment.type === "line" ? [segment.index] : []))

const gaps = (segments: ReturnType<typeof buildRevisionDiffView>) =>
  segments.filter((segment) => segment.type === "gap")

test("full view renders every fetched line in order", () => {
  const lines = makeLines([1], 3)
  const view = buildRevisionDiffView(lines, "full")

  assert.deepEqual(view, [
    { type: "line", index: 0 },
    { type: "line", index: 1 },
    { type: "line", index: 2 }
  ])
  assert.deepEqual(lineIndexes(view), [0, 1, 2])
})

test("changes view keeps exactly three unchanged lines around a change", () => {
  const view = buildRevisionDiffView(makeLines([20]), "changes")

  assert.deepEqual(view[0], { type: "gap", start: 0, end: 17 })
  assert.deepEqual(lineIndexes(view), [17, 18, 19, 20, 21, 22, 23])
  assert.deepEqual(view.at(-1), { type: "gap", start: 24, end: 60 })
})

test("an unchanged gap of six lines is merged, never collapsed", () => {
  const view = buildRevisionDiffView(makeLines([20, 33]), "changes")

  assert.deepEqual(
    lineIndexes(view),
    Array.from({ length: 20 }, (_, i) => 17 + i)
  )
  assert.deepEqual(
    gaps(view).map((segment) => [segment.start, segment.end]),
    [
      [0, 17],
      [37, 60]
    ]
  )
})

test("an unchanged gap of seven lines is collapsed into one expand control", () => {
  const view = buildRevisionDiffView(makeLines([20, 34]), "changes")

  assert.deepEqual(
    gaps(view).map((segment) => [segment.start, segment.end]),
    [
      [0, 17],
      [24, 31],
      [38, 60]
    ]
  )
  assert.deepEqual(
    lineIndexes(view),
    [17, 18, 19, 20, 21, 22, 23, 31, 32, 33, 34, 35, 36, 37]
  )
})

test("adjacent change hunks merge into one continuous block", () => {
  const view = buildRevisionDiffView(makeLines([20, 21, 23]), "changes")

  assert.deepEqual(
    lineIndexes(view),
    Array.from({ length: 10 }, (_, i) => 17 + i)
  )
  assert.equal(
    gaps(view).filter((segment) => segment.start > 0 && segment.end < 60).length,
    0
  )
})

test("expanding one gap reveals only that gap", () => {
  const lines = makeLines([20, 34])
  const view = buildRevisionDiffView(lines, "changes", [24])

  assert.deepEqual(
    gaps(view).map((segment) => [segment.start, segment.end]),
    [
      [0, 17],
      [38, 60]
    ]
  )
  assert.deepEqual(
    lineIndexes(view),
    [17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37]
  )
})

test("a loaded diff starts in the truncated changes-only view", () => {
  const lines = makeLines([20, 34])

  assert.equal(INITIAL_REVISION_DIFF_MODE, "changes")
  const initialView = buildRevisionDiffView(lines, INITIAL_REVISION_DIFF_MODE)

  assert.deepEqual(
    gaps(initialView).map((segment) => [segment.start, segment.end]),
    [
      [0, 17],
      [24, 31],
      [38, 60]
    ]
  )
  assert.equal(initialView.length < lines.length, true)
})

test("a full-diff toggle restores every line even after a gap was expanded", () => {
  const lines = makeLines([20, 34])
  const changesView = buildRevisionDiffView(lines, "changes", [24])
  const fullView = buildRevisionDiffView(lines, "full", [24])

  assert.equal(revisionDiffHasGaps(lines), true)
  assert.equal(changesView.length < lines.length, true)
  assert.deepEqual(
    lineIndexes(fullView),
    lineIndexes(buildRevisionDiffView(lines, "full"))
  )
  assert.equal(gaps(fullView).length, 0)
  assert.equal(fullView.length, lines.length)
})

test("short leading and trailing gaps stay visible instead of becoming controls", () => {
  const view = buildRevisionDiffView(makeLines([3], 10), "changes")

  assert.deepEqual(gaps(view), [])
  assert.deepEqual(lineIndexes(view), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9])
  assert.equal(revisionDiffHasGaps(makeLines([3], 10)), false)
})

test("a diff with no changes renders unchanged and offers no gaps", () => {
  const lines = makeLines([], 12)

  assert.deepEqual(
    buildRevisionDiffView(lines, "changes"),
    buildRevisionDiffView(lines, "full")
  )
  assert.equal(revisionDiffHasGaps(lines), false)
})

test("an empty diff has nothing to render", () => {
  assert.deepEqual(buildRevisionDiffView([], "changes"), [])
  assert.equal(revisionDiffHasGaps([]), false)
})

test("gap labels interpolate the hidden line count", () => {
  assert.equal(
    formatRevisionDiffGapLabel("Show {count} unchanged lines", 7),
    "Show 7 unchanged lines"
  )
  assert.equal(
    formatRevisionDiffGapLabel("未変更の {count} 行を表示", 8),
    "未変更の 8 行を表示"
  )
})
