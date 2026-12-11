import assert from "node:assert/strict"
import test from "node:test"

import { PageSaveController } from "../src/lib/page-save-controller.ts"

test("cancelling an in-flight page save aborts signal and notifies listener", () => {
  const controller = new PageSaveController(5_000)
  let cancelled = false
  const handle = controller.start({
    onCancel: () => {
      cancelled = true
    }
  })
  assert.equal(controller.isSaving, true)
  assert.equal(handle.signal.aborted, false)

  assert.equal(controller.cancel(), true)
  assert.equal(cancelled, true)
  assert.equal(handle.signal.aborted, true)
  assert.equal(controller.isSaving, false)
  assert.equal(controller.stopReason, "cancelled")
  assert.equal(controller.cancel(), false)
})

test("stalled page save aborts automatically after bounded timeout", async () => {
  const controller = new PageSaveController(120)
  let timedOut = false
  const handle = controller.start({
    timeoutMs: 120,
    onTimeout: () => {
      timedOut = true
    }
  })

  await new Promise((resolve) => setTimeout(resolve, 200))
  assert.equal(timedOut, true)
  assert.equal(handle.signal.aborted, true)
  assert.equal(controller.isSaving, false)
  assert.equal(controller.stopReason, "timeout")
})

test("finishing a page save clears timeout without aborting", async () => {
  const controller = new PageSaveController(120)
  let timedOut = false
  const handle = controller.start({
    timeoutMs: 120,
    onTimeout: () => {
      timedOut = true
    }
  })
  handle.finish("completed")

  await new Promise((resolve) => setTimeout(resolve, 180))
  assert.equal(timedOut, false)
  assert.equal(handle.signal.aborted, false)
  assert.equal(controller.stopReason, "completed")
})
