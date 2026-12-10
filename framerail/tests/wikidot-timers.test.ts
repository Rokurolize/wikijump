import assert from "node:assert/strict"
import test from "node:test"

import {
  computeTimerDisplay,
  formatTimerDelta
} from "../src/lib/wikidot/wikidot-timers.ts"

test("formats full, compact, and days timer deltas", () => {
  assert.equal(formatTimerDelta(3665, "compact"), "01:01:05")
  assert.equal(formatTimerDelta(90061, "compact"), "1d 01h 01m 01s")
  assert.equal(formatTimerDelta(90061, "days"), "1 day")
  assert.equal(formatTimerDelta(90061, "full"), "1 day, 1 hour, 1 minute, 1 second")
})

test("computes active countdown, expired countdown, and countup states", () => {
  assert.deepEqual(computeTimerDisplay(1000, 900, "countdown", "compact", "Done"), {
    text: "00:01:40",
    expired: false
  })
  assert.deepEqual(computeTimerDisplay(1000, 1005, "countdown", "compact", "Done"), {
    text: "Done",
    expired: true
  })
  assert.deepEqual(computeTimerDisplay(1000, 1065, "countup", "compact", "Done"), {
    text: "00:01:05",
    expired: false
  })
})
