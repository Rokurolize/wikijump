import { strict as assert } from "node:assert"
import test from "node:test"

import { pageMutationDestinationSlug } from "../src/lib/page-mutation-destination.ts"

test("edit mode returns the requested slug even when a response slug exists", () => {
  assert.equal(
    pageMutationDestinationSlug({
      creating: false,
      requestedSlug: "requested-page",
      responseSlug: "response-page"
    }),
    "requested-page"
  )
})

test("create mode returns the response slug when non-empty", () => {
  assert.equal(
    pageMutationDestinationSlug({
      creating: true,
      requestedSlug: "requested-page",
      responseSlug: "created-page"
    }),
    "created-page"
  )
})

test("create mode returns null when the response slug is missing or empty", () => {
  assert.equal(
    pageMutationDestinationSlug({
      creating: true,
      requestedSlug: "requested-page"
    }),
    null
  )
  assert.equal(
    pageMutationDestinationSlug({
      creating: true,
      requestedSlug: "requested-page",
      responseSlug: ""
    }),
    null
  )
})
