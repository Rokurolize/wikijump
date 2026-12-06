import assert from "node:assert/strict"
import test from "node:test"

import {
  canceledPageRoute,
  savedPageRoute
} from "../src/lib/wikidot/page-save-navigation.ts"

test("save keeps route arguments and drops the edit invocation", () => {
  assert.equal(savedPageRoute("page", false, "offset/3/edit"), "page/offset/3")
  assert.equal(
    savedPageRoute("page", false, "noredirect/true/edit"),
    "page/noredirect/true"
  )
  assert.equal(savedPageRoute("page", false, "edit/true"), "page")
  assert.equal(savedPageRoute("page", false, "edit"), "page")
  assert.equal(savedPageRoute("page", false, "noredirect/edit"), "page/noredirect")
})

test("save keeps the order of the other arguments", () => {
  assert.equal(
    savedPageRoute("page", false, "offset/3/norender/edit"),
    "page/offset/3/norender"
  )
  assert.equal(
    savedPageRoute("page", false, "norender/debug/edit/true"),
    "page/norender/debug"
  )
  assert.equal(savedPageRoute("page", false, "title/edit/edit"), "page/title/edit")
})

test("save adds exactly one noredirect/true when the redirect is effective", () => {
  assert.equal(
    savedPageRoute("page", true, "offset/3/edit"),
    "page/offset/3/noredirect/true"
  )
  assert.equal(
    savedPageRoute("page", true, "noredirect/true/edit"),
    "page/noredirect/true"
  )
  assert.equal(
    savedPageRoute("page", true, "noredirect/false/edit"),
    "page/noredirect/true"
  )
  assert.equal(
    savedPageRoute("page", true, "noredirect/true/noredirect/false/edit"),
    "page/noredirect/true"
  )
  assert.equal(savedPageRoute("page", true), "page/noredirect/true")
})

test("save keeps an existing noredirect argument when no redirect is effective", () => {
  assert.equal(
    savedPageRoute("page", false, "noredirect/true/edit"),
    "page/noredirect/true"
  )
  assert.equal(
    savedPageRoute("page", false, "noredirect/false/edit"),
    "page/noredirect/false"
  )
  assert.equal(savedPageRoute("page", false, "noredirect/edit"), "page/noredirect")
})

test("save normalizes empty segments and a missing extra", () => {
  assert.equal(savedPageRoute("page", false), "page")
  assert.equal(savedPageRoute("page", false, ""), "page")
  assert.equal(savedPageRoute("page", false, "/offset/3/edit/"), "page/offset/3")
})

test("cancel keeps its no_render and no_redirect arguments", () => {
  assert.equal(canceledPageRoute("page", {}), "page")
  assert.equal(canceledPageRoute("page", { noRender: true }), "page/norender")
  assert.equal(canceledPageRoute("page", { noRedirect: true }), "page/noredirect/true")
  assert.equal(
    canceledPageRoute("page", { noRedirect: true, noRender: true }),
    "page/norender/noredirect/true"
  )
})
