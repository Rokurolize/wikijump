import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string | undefined
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let pageComponent: SsrModuleExport
let revisionBannerComponent: SsrModuleExport
let buildPageTranslateKeys: SsrModuleExport
let PAGE_LAYOUT_CONTEXT_KEY: SsrModuleExport
let Layout: typeof import("../src/lib/types.ts").Layout

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ default: pageComponent } = await vite.ssrLoadModule(
    "/src/routes/(app)/[slug]/[...extra]/PageView.svelte"
  ))
  ;({ default: revisionBannerComponent } = await vite.ssrLoadModule(
    "/src/routes/(app)/[slug]/[...extra]/RevisionBanner.svelte"
  ))
  ;({ buildPageTranslateKeys } = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page-presentation.ts"
  ))
  ;({ PAGE_LAYOUT_CONTEXT_KEY } = await vite.ssrLoadModule(
    "/src/lib/layout/page-layout-context.ts"
  ))
  ;({ Layout } = await vite.ssrLoadModule("/src/lib/types.ts"))
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const baseFoundPageData = {
  page: {
    page_id: 77,
    slug: "untitled-sample",
    from_wikidot: true,
    created_at: "2026-12-01T00:00:00Z",
    updated_at: "2026-12-01T00:00:00Z",
    discussion_thread_id: null
  },
  page_revision: {
    revision_id: 1,
    revision_number: 1,
    title: "",
    tags: []
  },
  site: { site_id: 1, name: "Sandbox", locale: "en" },
  wikidot_snapshot: null,
  wikidot_breadcrumbs: [],
  page_rating: { enabled: false },
  page_discussion: { enabled: false },
  options: {},
  wikitext: "Body text",
  compiled_body_html: "<p>Body text</p>",
  compiled_body_styles: [],
  theme: {},
  legacy_actions: [],
  rate_actions: null,
  membership_actions: [],
  meta_tags: [],
  attributions: [],
  data_form: null,
  internationalization: {}
}

const renderPage = (data: SsrModuleExport, layout: SsrModuleExport) =>
  render(pageComponent, {
    props: { data },
    context: new Map([[PAGE_LAYOUT_CONTEXT_KEY, { current: layout }]])
  }).body

test("page presentation requests wiki-page-no-title for found pages", () => {
  const keys = buildPageTranslateKeys(
    {
      type: "found",
      data: {
        page: { created_at: "2026-12-01T00:00:00.000Z" },
        page_revision: { revision_number: 1 }
      }
    },
    {
      licenseName: "CC BY-SA",
      licenseUrl: "https://example.test/license",
      locales: ["ja"],
      now: 0
    }
  )

  assert.ok(Object.hasOwn(keys, "wiki-page-no-title"))
})

test("every wiki-page Fluent locale defines wiki-page-no-title", async () => {
  const expected: Record<string, string> = {
    en: "(no title)",
    ja: "(タイトルなし)",
    ko: "(제목 없음)",
    pl: "(bez tytułu)",
    vi: "(không có tiêu đề)",
    zh_Hans: "(无标题)"
  }

  for (const [locale, label] of Object.entries(expected)) {
    const source = await readFile(
      new URL(`../../locales/fluent/wiki-page/${locale}.ftl`, import.meta.url),
      "utf8"
    )
    assert.ok(
      source.includes(`wiki-page-no-title = ${label}`),
      `${locale}.ftl should define wiki-page-no-title = ${label}`
    )
  }
})

test("PageView renders localized fallback in Wikidot and native layouts for empty titles", () => {
  const localizedData = {
    ...baseFoundPageData,
    page_revision: { ...baseFoundPageData.page_revision, title: "   " },
    internationalization: { "wiki-page-no-title": "(タイトルなし)" }
  }

  const wikidotBody = renderPage(localizedData, Layout.WIKIDOT)
  assert.match(wikidotBody, /<div id="page-title"[^>]*>\s*\(タイトルなし\)\s*<\/div>/u)

  const nativeBody = renderPage(localizedData, Layout.WIKIJUMP)
  assert.match(
    nativeBody,
    /<h2 class="page-title[^"]*"[^>]*>\s*\(タイトルなし\)\s*<\/h2>/u
  )

  const defaultFallbackBody = renderPage(baseFoundPageData, Layout.WIKIDOT)
  assert.match(
    defaultFallbackBody,
    /<div id="page-title"[^>]*>\s*\(no title\)\s*<\/div>/u
  )
})

test("PageView breadcrumbs replace blank titles with the localized fallback so links stay clickable", () => {
  const body = renderPage(
    {
      ...baseFoundPageData,
      wikidot_breadcrumbs: [
        { slug: "untitled-parent", title: "" },
        { slug: "untitled-sample", title: "   " }
      ],
      internationalization: { "wiki-page-no-title": "(bez tytułu)" }
    },
    Layout.WIKIDOT
  )

  assert.match(
    body,
    /<div id="breadcrumbs"> <a href="\/untitled-parent">\(bez tytułu\)<\/a> » \(bez tytułu\) <\/div>/u
  )
})

test("RevisionBanner shows the localized fallback when a historical revision has an empty title", () => {
  const body = render(revisionBannerComponent, {
    props: {
      data: {
        ...baseFoundPageData,
        internationalization: {
          "wiki-page-no-title": "(无标题)",
          "wiki-page-revision-banner.title": "历史版本",
          "wiki-page-revision-banner.page": "页面",
          "wiki-page-revision-banner.close": "关闭",
          "wiki-page-revision-number": "版本 #",
          "wiki-page-revision-user": "用户"
        }
      },
      revision: {
        revision_id: 2,
        revision_number: 2,
        title: "",
        created_at: "2026-12-01T00:00:00Z",
        author: null,
        user_id: null
      },
      showRevision: true,
      revisionContext: null,
      onClose: () => {}
    }
  }).body

  assert.match(body, /页面: \(无标题\)/u)
})
