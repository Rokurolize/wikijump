import assert from "node:assert/strict"
import test from "node:test"

import {
  detectHorizontalSwipe,
  nextMobilePaneForSwipe
} from "../src/lib/wikidot/mobile-editor.ts"

test("detects horizontal swipes and ignores vertical scrolling", () => {
  assert.equal(
    detectHorizontalSwipe({ x: 240, y: 100, timeMs: 0 }, { x: 120, y: 110, timeMs: 180 }),
    "left"
  )
  assert.equal(
    detectHorizontalSwipe({ x: 100, y: 100, timeMs: 0 }, { x: 220, y: 105, timeMs: 180 }),
    "right"
  )
  assert.equal(
    detectHorizontalSwipe({ x: 100, y: 100, timeMs: 0 }, { x: 110, y: 260, timeMs: 180 }),
    null
  )
})

test("switches between write and preview panes on swipe", () => {
  assert.equal(nextMobilePaneForSwipe("write", "left"), "preview")
  assert.equal(nextMobilePaneForSwipe("preview", "right"), "write")
  assert.equal(nextMobilePaneForSwipe("write", "right"), "write")
  assert.equal(nextMobilePaneForSwipe("preview", "left"), "preview")
})
