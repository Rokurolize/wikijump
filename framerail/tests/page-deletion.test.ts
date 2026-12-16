import assert from "node:assert/strict"
import { test } from "node:test"
import { deletionControls } from "../src/lib/page-deletion.ts"

test("the pane distinguishes request, approval, withdrawal and final confirmation", () => {
  const controls = (count: number, approved: boolean) =>
    deletionControls({
      can_delete: count === 3,
      staff_override: false,
      consensus: { author_count: 3, approval_count: count, approved }
    })
  assert.equal(controls(0, false).action, "request")
  assert.equal(controls(0, false).canReject, false)
  assert.equal(controls(1, false).action, "approve")
  assert.equal(controls(1, false).canReject, true)
  assert.equal(controls(2, true).action, "withdraw")
  assert.equal(controls(2, true).canDelete, false)
  assert.equal(controls(2, true).canOpen, true)
  assert.equal(controls(3, true).canDelete, true)
  assert.equal(controls(3, true).action, "withdraw")
})

test("direct deletion, staff override and denial have no approval controls", () => {
  for (const override of [true, false]) {
    const controls = deletionControls({
      can_delete: true,
      staff_override: override,
      consensus: null
    })
    assert.equal(controls.override, override)
    assert.equal(controls.action, null)
    assert.equal(controls.canDelete, true)
  }
  assert.equal(
    deletionControls({ can_delete: false, staff_override: false, consensus: null })
      .canOpen,
    false
  )
})
