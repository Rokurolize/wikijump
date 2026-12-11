import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let pageComponent: SsrModuleExport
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
  ;({ PAGE_LAYOUT_CONTEXT_KEY } = await vite.ssrLoadModule(
    "/src/lib/layout/page-layout-context.ts"
  ))
  ;({ Layout } = await vite.ssrLoadModule("/src/lib/types.ts"))
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const foundPageData = {
  page: {
    page_id: 42,
    slug: "breadcrumb-child",
    from_wikidot: true,
    created_at: "2026-09-08T00:00:00Z",
    updated_at: "2026-09-08T00:00:00Z",
    discussion_thread_id: null
  },
  page_revision: {
    revision_id: 9,
    revision_number: 1,
    title: "Breadcrumb child",
    tags: []
  },
  site: { site_id: 1, name: "Sandbox For Codex", locale: "en" },
  wikidot_snapshot: null,
  wikidot_breadcrumbs: [
    { slug: "breadcrumb-root", title: "Breadcrumb root" },
    { slug: "breadcrumb-parent", title: "Breadcrumb parent" }
  ],
  page_rating: { enabled: false },
  page_discussion: { enabled: false },
  options: {},
  wikitext: "Child body",
  compiled_body_html: "<p>Child body</p>",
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

const renderWikidotPage = (data: SsrModuleExport) =>
  render(pageComponent, {
    props: { data },
    context: new Map([[PAGE_LAYOUT_CONTEXT_KEY, { current: Layout.WIKIDOT }]])
  }).body

const renderLayout = (data: SsrModuleExport, layout: SsrModuleExport) =>
  render(pageComponent, {
    props: { data },
    context: new Map([[PAGE_LAYOUT_CONTEXT_KEY, { current: layout }]])
  }).body

test("imported Wikidot page SSR emits the parent breadcrumb trail", () => {
  const body = renderWikidotPage({
    ...foundPageData,
    page: { ...foundPageData.page, slug: "djkaktus-s-proposal" },
    page_revision: {
      ...foundPageData.page_revision,
      title: "Different revision title"
    },
    wikidot_breadcrumbs: [
      { slug: "scp-001", title: "SCP-001" },
      { slug: "ouroboros", title: "Ouroboros" },
      { slug: "djkaktus-s-proposal", title: "djkaktus's Proposal I" }
    ]
  })

  assert.equal((body.match(/id="breadcrumbs"/gu) ?? []).length, 1)
  assert.match(
    body,
    /<div id="page-title"[^>]*>[\s\S]*?<\/div>[\s\S]*?<div id="breadcrumbs"> <a href="\/scp-001">SCP-001<\/a> » <a href="\/ouroboros">Ouroboros<\/a> » djkaktus's Proposal I <\/div>[\s\S]*?<div id="page-content"/u
  )
  assert.doesNotMatch(body, /<a[^>]*href="\/djkaktus-s-proposal"/u)
  assert.doesNotMatch(body, /class="breadcrumbs/u)
})

test("imported fragment SSR emits one parent breadcrumb", () => {
  const body = renderWikidotPage({
    ...foundPageData,
    page: { ...foundPageData.page, slug: "fragment:2117-1" },
    page_revision: { ...foundPageData.page_revision, title: "SCP-2117-1" },
    wikidot_breadcrumbs: [
      { slug: "scp-2117", title: "SCP-2117" },
      { slug: "fragment:2117-1", title: "SCP-2117-1" }
    ]
  })

  assert.match(
    body,
    /<div id="breadcrumbs"> <a href="\/scp-2117">SCP-2117<\/a> » SCP-2117-1 <\/div>/u
  )
  assert.doesNotMatch(body, /<a[^>]*href="\/fragment:2117-1"/u)
})

test("breadcrumb titles are escaped and slug hrefs are URL-encoded while category colons stay literal", () => {
  const body = renderWikidotPage({
    ...foundPageData,
    wikidot_breadcrumbs: [
      { slug: 'component:theme&"x"?q=1#top', title: "Tom & <Jerry>" },
      { slug: "breadcrumb-child", title: "Child & Co" }
    ]
  })

  assert.match(
    body,
    /<div id="breadcrumbs"> <a href="\/component:theme%26%22x%22%3Fq%3D1%23top">Tom &amp; &lt;Jerry&gt;<\/a> » Child &amp; Co <\/div>/u
  )
})

test("imported pages without parents omit the breadcrumb element", () => {
  const body = renderWikidotPage({ ...foundPageData, wikidot_breadcrumbs: [] })

  assert.match(body, /<div id="page-title"/u)
  assert.doesNotMatch(body, /id="breadcrumbs"/u)
})

test("a single breadcrumb is not a parent trail", () => {
  const body = renderWikidotPage({
    ...foundPageData,
    wikidot_breadcrumbs: [{ slug: "breadcrumb-child", title: "Breadcrumb child" }]
  })

  assert.doesNotMatch(body, /id="breadcrumbs"/u)
})

test("locally authored pages do not emit Wikidot breadcrumbs from parent metadata", () => {
  const body = renderWikidotPage({
    ...foundPageData,
    page: { ...foundPageData.page, from_wikidot: false }
  })

  assert.doesNotMatch(body, /id="breadcrumbs"/u)
  assert.doesNotMatch(body, /breadcrumb-root/u)
})

test("Wikijump layout does not emit the Wikidot breadcrumb element", () => {
  const body = renderLayout(foundPageData, Layout.WIKIJUMP)

  assert.doesNotMatch(body, /id="breadcrumbs"/u)
})
