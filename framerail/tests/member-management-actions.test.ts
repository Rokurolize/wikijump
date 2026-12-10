import assert from "node:assert/strict"
import test from "node:test"

import { validateMemberRemoveAndBanInput } from "../src/lib/admin/member-management.ts"

test("validateMemberRemoveAndBanInput requires valid userId and non-empty publicReason", () => {
  assert.equal(
    validateMemberRemoveAndBanInput({
      userId: 0,
      publicReason: "Spamming",
      privateReason: ""
    }),
    "Invalid member target."
  )

  assert.equal(
    validateMemberRemoveAndBanInput({
      userId: 42,
      publicReason: "   ",
      privateReason: ""
    }),
    "Ban reason is required and must be 200 characters or fewer."
  )

  assert.equal(
    validateMemberRemoveAndBanInput({
      userId: 42,
      publicReason: "Repeated vandalism",
      privateReason: "Confirmed sockpuppet"
    }),
    null
  )
})

test("validateMemberRemoveAndBanInput enforces length limits", () => {
  assert.equal(
    validateMemberRemoveAndBanInput({
      userId: 42,
      publicReason: "x".repeat(201),
      privateReason: ""
    }),
    "Ban reason is required and must be 200 characters or fewer."
  )

  assert.equal(
    validateMemberRemoveAndBanInput({
      userId: 42,
      publicReason: "Rule violation",
      privateReason: "y".repeat(501)
    }),
    "Private ban note must be 500 characters or fewer."
  )
})
