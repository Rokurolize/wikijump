import assert from "node:assert/strict"
import test from "node:test"

import { computeReadProgress, hasCompletedReading } from "../src/lib/join-read-gate.ts"

test("tracks scroll progress and unlocks completion at bottom", () => {
  assert.equal(
    computeReadProgress({ scrollTop: 0, clientHeight: 200, scrollHeight: 1000 }),
    0
  )
  assert.equal(
    hasCompletedReading({ scrollTop: 400, clientHeight: 200, scrollHeight: 1000 }),
    false
  )
  assert.equal(
    computeReadProgress({ scrollTop: 400, clientHeight: 200, scrollHeight: 1000 }),
    50
  )
  assert.equal(
    hasCompletedReading({ scrollTop: 795, clientHeight: 200, scrollHeight: 1000 }),
    true
  )
  assert.equal(
    hasCompletedReading({ scrollTop: 0, clientHeight: 500, scrollHeight: 300 }),
    true
  )
})
