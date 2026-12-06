import assert from "node:assert/strict"
import test from "node:test"

import {
  canceledPageRoute,
  savedPageRoute
} from "../src/lib/wikidot/page-save-navigation.ts"

test("savedPageRoute returns the bare slug without extra arguments", () => {
  assert.equal(savedPageRoute("scp-173", false), "scp-173")
})

test("savedPageRoute appends noredirect/true only when the redirect is effective", () => {
  assert.equal(savedPageRoute("scp-173", true), "scp-173/noredirect/true")
  assert.equal(savedPageRoute("category:page", true), "category:page/noredirect/true")
})

test("savedPageRoute preserves unrelated route arguments", () => {
  assert.equal(savedPageRoute("page", false, "offset/3"), "page/offset/3")
  assert.equal(
    savedPageRoute("page", false, "offset/3/norender/debug"),
    "page/offset/3/norender/debug"
  )
  assert.equal(savedPageRoute("page", true, "offset/3"), "page/offset/3/noredirect/true")
})

test("savedPageRoute drops the edit invocation and its boolean value", () => {
  assert.equal(savedPageRoute("page", false, "offset/3/edit"), "page/offset/3")
  assert.equal(savedPageRoute("page", false, "offset/3/edit/true"), "page/offset/3")
  assert.equal(savedPageRoute("page", false, "edit"), "page")
  assert.equal(savedPageRoute("page", false, "edit/false"), "page")
})

test("savedPageRoute drops only the last edit invocation", () => {
  assert.equal(savedPageRoute("page", false, "title/edit/edit"), "page/title/edit")
})

test("savedPageRoute normalizes an existing noredirect argument on save", () => {
  assert.equal(
    savedPageRoute("page", true, "noredirect/false/edit"),
    "page/noredirect/true"
  )
  assert.equal(
    savedPageRoute("page", true, "noredirect/true/noredirect/0/edit"),
    "page/noredirect/true"
  )
  assert.equal(
    savedPageRoute("page", false, "noredirect/false/edit"),
    "page/noredirect/false"
  )
  assert.equal(savedPageRoute("page", false, "noredirect/edit"), "page/noredirect")
})

test("savedPageRoute ignores empty path segments", () => {
  assert.equal(savedPageRoute("page", false, ""), "page")
  assert.equal(savedPageRoute("page", false, "/offset/3/edit/"), "page/offset/3")
})

test("canceledPageRoute keeps the no_render and no_redirect options", () => {
  assert.equal(canceledPageRoute("scp-173", {}), "scp-173")
  assert.equal(canceledPageRoute("scp-173", { noRender: true }), "scp-173/norender")
  assert.equal(
    canceledPageRoute("scp-173", { noRedirect: true }),
    "scp-173/noredirect/true"
  )
  assert.equal(
    canceledPageRoute("scp-173", { noRender: true, noRedirect: true }),
    "scp-173/norender/noredirect/true"
  )
})
