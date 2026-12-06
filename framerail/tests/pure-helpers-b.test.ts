import { strict as assert } from "node:assert"
import test from "node:test"

import { urlHost } from "../src/lib/server/deepwell/url.ts"
import { classifyWikidotSiteChangesRequest } from "../src/lib/server/wikidot-site-changes.ts"
import { normalizeWikidotLocale } from "../src/lib/wikidot/wikidot-locale.ts"

const fields = (entries: Array<[string, string]>): Map<string, string> => new Map(entries)

test("normalizeWikidotLocale lowercases and normalizes separators", () => {
  assert.equal(normalizeWikidotLocale(null), "")
  assert.equal(normalizeWikidotLocale("JA_jp"), "ja-jp")
  assert.equal(normalizeWikidotLocale("en-US"), "en-us")
  assert.equal(normalizeWikidotLocale("ZH-HANS"), "zh-hans")
  assert.equal(normalizeWikidotLocale(""), "")
})

test("normalizeWikidotLocale treats undefined like an empty locale", () => {
  assert.equal(normalizeWikidotLocale(undefined), "")
})

test("urlHost brackets hosts containing a colon unless already bracketed", () => {
  assert.equal(urlHost("localhost"), "localhost")
  assert.equal(urlHost("::1"), "[::1]")
  assert.equal(urlHost("[::1]"), "[::1]")
  assert.equal(urlHost("example.com:8080"), "[example.com:8080]")
  assert.equal(urlHost(""), "")
})

test("classifyWikidotSiteChangesRequest accepts the browser field shape", () => {
  assert.deepEqual(
    classifyWikidotSiteChangesRequest(
      fields([
        ["page", "2"],
        ["perpage", "20"],
        ["pageId", "123"],
        ["categoryId", ""],
        ["options", "{}"],
        ["moduleName", "changes"],
        ["wikidot_token7", "abc"]
      ])
    ),
    { pageId: "123", page: "2", perpage: "20", categoryId: "", options: "{}" }
  )
})

test("classifyWikidotSiteChangesRequest defaults wikidot.py options", () => {
  assert.deepEqual(
    classifyWikidotSiteChangesRequest(
      fields([
        ["page", "1"],
        ["perpage", "20"]
      ])
    ),
    { page: "1", perpage: "20", options: '{"all":true}' }
  )
})

test("classifyWikidotSiteChangesRequest rejects an unsupported perpage", () => {
  assert.equal(
    classifyWikidotSiteChangesRequest(
      fields([
        ["page", "1"],
        ["perpage", "123"]
      ])
    ),
    null
  )
})

test("classifyWikidotSiteChangesRequest rejects a forbidden extra field", () => {
  assert.equal(
    classifyWikidotSiteChangesRequest(
      fields([
        ["page", "2"],
        ["perpage", "20"],
        ["pageId", "123"],
        ["categoryId", ""],
        ["options", "{}"],
        ["action", "x"]
      ])
    ),
    null
  )
})

test("classifyWikidotSiteChangesRequest strips control fields before classifying", () => {
  assert.deepEqual(
    classifyWikidotSiteChangesRequest(
      fields([
        ["page", "1"],
        ["perpage", "20"],
        ["moduleName", "changes"],
        ["wikidot_token7", "abc"],
        ["callbackIndex", "1"],
        ["eventSource", "x"]
      ])
    ),
    { page: "1", perpage: "20", options: '{"all":true}' }
  )
})

test("classifyWikidotSiteChangesRequest normalizes browser option aliases", () => {
  assert.deepEqual(
    classifyWikidotSiteChangesRequest(
      fields([
        ["page", "1"],
        ["perpage", "20"],
        ["pageId", "1"],
        ["categoryId", "1"],
        ["options", "{'all':true}"]
      ])
    ),
    { pageId: "1", page: "1", perpage: "20", categoryId: "1", options: '{"all":true}' }
  )
})
