import { strict as assert } from "node:assert"
import test from "node:test"
import { registerHooks } from "node:module"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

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

registerNodeTestModuleHooks()
const stubModule = (exports: string) =>
  `data:text/javascript,${encodeURIComponent(exports)}`
registerHooks({
  resolve(specifier, context, nextResolve) {
    const stubs: Record<string, string> = {
      "$lib/server/load/page/page-edit-actions":
        "export const layoutSchema = {}; export const pageDeleteSchema = {}; export const pageEditSchema = {}; export const pageMoveSchema = {}; export const pageThemeSchema = {};",
      "$lib/server/load/page/page-file-actions":
        "export const pageFileEditSchema = {}; export const pageFileMoveSchema = {}; export const pageFileRestoreSchema = {}; export const pageFileUploadSchema = {};",
      "$lib/server/load/page/page-relation-actions":
        "export const pageParentFormSchema = {};",
      "$lib/server/load/page/page-revision-actions":
        "export const pageRestoreSchema = {};",
      "$lib/server/load/page/page-lock-actions": "export const pageLockSchema = {};"
    }
    if (stubs[specifier]) return { url: stubModule(stubs[specifier]), shortCircuit: true }
    return nextResolve(specifier, context)
  }
})
const { buildPageForms, projectArticlePageForms } =
  await import("../src/lib/server/load/page/page-forms.ts")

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

test("printer-friendly page forms skip mutation validation while article forms retain their shape", async () => {
  const articleForms = await buildPageForms(new Request("https://wikijump.test/example"))
  assert.deepEqual(Object.keys(articleForms).sort(), [
    "fileEditForm",
    "fileMoveForm",
    "fileRestoreForm",
    "fileUploadForm",
    "layoutForm",
    "pageDeleteForm",
    "pageEditForm",
    "pageLockForm",
    "pageMoveForm",
    "pageParentForm",
    "pageRestoreForm",
    "pageThemeForm"
  ])
  assert.deepEqual(
    await buildPageForms(new Request("https://wikijump.test/printer--friendly//example")),
    {}
  )
})

test("read-only page form projection keeps only forms reachable by the viewer", async () => {
  const forms = await buildPageForms(new Request("https://wikijump.test/example"))
  const readOnlyKeys = [
    "fileEditForm",
    "fileMoveForm",
    "fileRestoreForm",
    "fileUploadForm",
    "layoutForm",
    "pageEditForm"
  ]

  assert.deepEqual(
    Object.keys(
      projectArticlePageForms(forms, { edit: false, hasUserSession: false })
    ).sort(),
    readOnlyKeys
  )
  assert.deepEqual(
    Object.keys(
      projectArticlePageForms(forms, { edit: false, hasUserSession: true })
    ).sort(),
    [
      ...readOnlyKeys,
      "pageDeleteForm",
      "pageLockForm",
      "pageMoveForm",
      "pageParentForm"
    ].sort()
  )
  assert.deepEqual(
    Object.keys(
      projectArticlePageForms(forms, {
        edit: false,
        hasUserSession: true,
        pageLockCanEdit: false
      })
    ).sort(),
    [...readOnlyKeys, "pageDeleteForm", "pageMoveForm"].sort()
  )
  assert.equal(
    projectArticlePageForms(forms, { edit: true, hasUserSession: false }),
    forms
  )
  assert.deepEqual(Object.keys(forms).sort(), [
    "fileEditForm",
    "fileMoveForm",
    "fileRestoreForm",
    "fileUploadForm",
    "layoutForm",
    "pageDeleteForm",
    "pageEditForm",
    "pageLockForm",
    "pageMoveForm",
    "pageParentForm",
    "pageRestoreForm",
    "pageThemeForm"
  ])
})

test("GET form contexts use the cached blank forms while POST validation remains per-request", async () => {
  const request = new Request("https://wikijump.test/example")
  const first = await buildPageForms(request)
  const second = await buildPageForms(request)
  assert.equal(second, first)

  const anonymousKeys = Object.keys(
    await buildPageForms(request, { edit: false, hasUserSession: false })
  ).sort()
  assert.deepEqual(anonymousKeys, [
    "fileEditForm",
    "fileMoveForm",
    "fileRestoreForm",
    "fileUploadForm",
    "layoutForm",
    "pageEditForm"
  ])

  const postForms = await buildPageForms(
    new Request("https://wikijump.test/example", { method: "POST" })
  )
  const secondPostForms = await buildPageForms(
    new Request("https://wikijump.test/example", { method: "POST" })
  )
  assert.notEqual(postForms, first)
  assert.notEqual(secondPostForms, postForms)
  assert.deepEqual(Object.keys(postForms).sort(), Object.keys(first).sort())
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
