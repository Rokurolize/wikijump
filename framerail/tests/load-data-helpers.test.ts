import { strict as assert } from "node:assert"
import test from "node:test"

import {
  MAX_LOCALE_PREFERENCES,
  parseAcceptLangHeader,
  withFallbackLocale
} from "../src/lib/locales.ts"
import {
  buildPageLoadData,
  measureSerializedPageFieldBytes,
  projectPageViewData
} from "../src/lib/server/load/page-data.ts"

const requestWithAcceptLanguage = (value: string | null) => {
  return new Request("https://scp-wiki.example/", {
    headers: value === null ? {} : { "Accept-Language": value }
  })
}

test("Accept-Language parsing ignores wildcards and preserves ordered locales", () => {
  assert.deepEqual(parseAcceptLangHeader(requestWithAcceptLanguage(null)), [])
  assert.deepEqual(
    parseAcceptLangHeader(requestWithAcceptLanguage("fr-CA, fr;q=0.8, *, en;q=0.7")),
    ["fr-CA", "fr", "en"]
  )
  assert.deepEqual(parseAcceptLangHeader(requestWithAcceptLanguage("*")), [])
  assert.deepEqual(
    parseAcceptLangHeader(
      requestWithAcceptLanguage("en-US, en;q=0.9, *;q=0.1, en-US;q=0.5")
    ),
    ["en-US", "en"]
  )
})

test("Accept-Language parsing bounds request locale preferences", () => {
  const header = Array.from({ length: 50 }, (_, index) => {
    const first = String.fromCharCode(97 + Math.floor(index / 26))
    const second = String.fromCharCode(97 + (index % 26))
    return `${first}${second}`
  }).join(",")

  assert.equal(
    parseAcceptLangHeader(requestWithAcceptLanguage(header)).length,
    MAX_LOCALE_PREFERENCES
  )
})

test("fallback locale is appended only when missing", () => {
  assert.deepEqual(withFallbackLocale([]), ["en"])
  assert.deepEqual(withFallbackLocale(["ja-JP"]), ["ja-JP", "en"])
  assert.deepEqual(withFallbackLocale(["en"]), ["en"])
  assert.deepEqual(withFallbackLocale(["ja-JP", "en"]), ["ja-JP", "en"])
})

test("article route data includes preload data and page-specific data", () => {
  const parentData = {
    site: { name: "SCP Wiki", locale: "en" },
    site_file_domain: "files.example",
    license_name: "CC BY-SA 3.0",
    license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
    user_session: null,
    locales: ["en-US", "en"]
  }
  const viewData = {
    view: "found",
    compiled_body_html: "<p>body</p>",
    wikidot_page_watch: null,
    authorship: { creator: "unused" },
    page_reading_time: { word_count: 3 }
  }
  const forms = { pageEditForm: { valid: true } }

  assert.deepEqual(buildPageLoadData(parentData, viewData, forms), {
    ...parentData,
    view: "found",
    compiled_body_html: "<p>body</p>",
    wikidot_page_watch: null,
    forms
  })
  assert.deepEqual(buildPageLoadData(parentData, viewData, {}), {
    ...parentData,
    view: "found",
    compiled_body_html: "<p>body</p>",
    wikidot_page_watch: null
  })
})

test("page view projection omits fields with no route consumer", () => {
  assert.deepEqual(
    projectPageViewData({
      compiled_body_html: "<p>body</p>",
      authorship: { creator: "unused" },
      page_reading_time: { word_count: 3 },
      wikidot_page_actions: null
    }),
    {
      compiled_body_html: "<p>body</p>",
      wikidot_page_actions: null
    }
  )
})

test("read-only found pages omit wikitext while source-dependent views retain it", () => {
  const source = "[[module ListPages]]"
  const base = {
    view: "found",
    options: { edit: false, debug: false, no_render: false },
    wikitext: source,
    compiled_body_html: "<p>body</p>"
  }

  assert.equal(projectPageViewData(base).wikitext, undefined)
  for (const options of [
    { edit: true, debug: false, no_render: false },
    { edit: false, debug: true, no_render: false },
    { edit: false, debug: false, no_render: true }
  ]) {
    assert.equal(projectPageViewData({ ...base, options }).wikitext, source)
  }
  assert.equal(projectPageViewData({ ...base, view: "missing" }).wikitext, source)
  assert.equal(projectPageViewData({ ...base, options: undefined }).wikitext, undefined)
})

test("serialized page field measurements use UTF-8 JSON byte sizes", () => {
  assert.deepEqual(
    measureSerializedPageFieldBytes({
      title: "ページ",
      empty: null
    }),
    {
      title: Buffer.byteLength(JSON.stringify({ title: "ページ" })),
      empty: Buffer.byteLength(JSON.stringify({ empty: null }))
    }
  )
})
