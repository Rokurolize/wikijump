import assert from "node:assert/strict"
import fs from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { localizeSiteFileUrl, parseSiteFileReference } from "../src/lib/site-settings.ts"
import { toIntlLocales } from "../src/lib/wikidot/wikidot-locale.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

const SITE = { slug: "scp-wiki", from_wikidot: true }
const FILES = "scp-wiki.wjfiles.localhost:18443"
const PRESENT = () => true

let previousWorkingDirectory: string | undefined
let vite: Awaited<ReturnType<typeof createTestViteServer>> | undefined
let render: (
  component: unknown,
  options?: { props?: Record<string, unknown>; context?: Map<unknown, unknown> }
) => { head: string; body: string }
let errorPage: unknown
let userPageView: unknown

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  errorPage = (await vite.ssrLoadModule("/src/routes/(app)/+error.svelte")).default
  userPageView = (
    await vite.ssrLoadModule("/src/routes/(native)/[x+2d]/user/[slug]/PageView.svelte")
  ).default
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const validatedForm = (id: string) => ({
  id,
  valid: true,
  posted: false,
  data: { title: "", altTitle: "", wikitext: "", tags: "", comments: "" },
  errors: {},
  constraints: {}
})

const missingError = (compiledBody: string) => ({
  view: "missing",
  forms: {
    pageEditForm: validatedForm("page-edit"),
    pageRestoreForm: validatedForm("page-restore")
  },
  site: { site_id: 6000005, default_page: "main", name: "SCP Foundation" },
  options: {
    edit: false,
    no_redirect: false,
    no_render: false,
    debug: false,
    rerender: false,
    comments: false,
    history: false,
    data: ""
  },
  compiled_body_html: compiledBody,
  missing_template: false
})

const errorContext = (error: unknown) =>
  new Map([
    [
      "__request__",
      {
        page: {
          data: { locales: ["en"] },
          error,
          form: null,
          params: { slug: "missing-page" },
          route: { id: "/(app)/[slug]/[...extra]" },
          shallow: null,
          state: {},
          status: 404,
          url: new URL("https://scp-wiki.wikijump.localhost/missing-page")
        }
      }
    ]
  ])

test("default 404 message injects #404-message even when compiled body does not start with bare <p>", () => {
  for (const [label, html, expectedPattern] of [
    [
      "bare <p>",
      "<p>This page does not exist.</p>",
      /<p id="404-message">This page does not exist\.<\/p>/u
    ],
    [
      "<p> with attributes",
      '<p class="lead">This page does not exist.</p>',
      /<p id="404-message" class="lead">This page does not exist\.<\/p>/u
    ],
    [
      "non-<p> block element",
      "<div>This page does not exist.</div>",
      /<div id="404-message"><div>This page does not exist\.<\/div><\/div>/u
    ],
    [
      "plain text",
      "This page does not exist.",
      /<div id="404-message">This page does not exist\.<\/div>/u
    ]
  ] as const) {
    const { body } = render(errorPage, {
      context: errorContext(missingError(html))
    })
    assert.match(body, expectedPattern, `failed for ${label}: ${body}`)
  }

  const { body: emptyBody } = render(errorPage, {
    context: errorContext(missingError("   "))
  })
  assert.doesNotMatch(emptyBody, /id="404-message"/u)
})

test("native user PageView formats vote timestamps with explicit locale and UTC", () => {
  const createdAt = "2026-05-15T18:30:00.000Z"
  const locales = ["ja-corrections", "en"]
  const { body } = render(userPageView, {
    props: {
      data: {
        locales,
        site: { name: "SCP-JP", locale: "ja" },
        site_file_domain: "scp-jp.wjfiles.localhost",
        user: { user_id: 1, name: "Agent", slug: "agent", avatar_s3_hash: null },
        internationalization: {},
        voteHistory: {
          total: 1,
          page: 1,
          pageCount: 1,
          hasPrevious: false,
          hasNext: false,
          path: "/-/user/agent",
          entries: [
            {
              page_vote_id: 10,
              page_id: 20,
              page_slug: "scp-173",
              page_title: "SCP-173",
              rating_system: "plusminus",
              value: 1,
              created_at: createdAt
            }
          ]
        }
      },
      userData: { name: "Agent" }
    }
  })

  const expected = new Date(createdAt).toLocaleString(toIntlLocales(locales), {
    timeZone: "UTC"
  })
  assert.ok(
    body.includes(expected),
    `expected UTC explicit-locale timestamp "${expected}" in rendered body`
  )
})

test("WikiPageError and native user PageView contain no bare toLocaleString() calls", async () => {
  for (const relPath of [
    "src/routes/(app)/WikiPageError.svelte",
    "src/routes/(native)/[x+2d]/user/[slug]/PageView.svelte"
  ]) {
    const source = await fs.readFile(path.join(root, relPath), "utf8")
    assert.doesNotMatch(
      source,
      /\.toLocaleString\(\s*\)/u,
      `${relPath} must not call bare toLocaleString()`
    )
  }
})

test("splitAbsoluteHttpUrl accepts default :443/:80 ports and still rejects non-default :8443", () => {
  assert.equal(
    localizeSiteFileUrl(
      "https://scp-wiki.wdfiles.com:443/local--files/scp-173/pic.png",
      SITE,
      FILES,
      PRESENT
    ),
    "https://scp-wiki.wjfiles.localhost:18443/local--files/scp-173/pic.png"
  )
  assert.equal(
    localizeSiteFileUrl(
      "//scp-wiki.wdfiles.com:443/local--files/scp-173/pic.png",
      SITE,
      FILES,
      PRESENT
    ),
    "https://scp-wiki.wjfiles.localhost:18443/local--files/scp-173/pic.png"
  )
  assert.equal(
    localizeSiteFileUrl(
      "http://scp-wiki.wdfiles.com:80/local--files/scp-173/pic.png",
      SITE,
      FILES,
      PRESENT
    ),
    "https://scp-wiki.wjfiles.localhost:18443/local--files/scp-173/pic.png"
  )
  assert.equal(
    parseSiteFileReference(
      "https://scp-wiki.wdfiles.com:8443/local--files/scp-173/pic.png",
      SITE
    ),
    null
  )
  assert.equal(
    parseSiteFileReference(
      "http://scp-wiki.wdfiles.com:443/local--files/scp-173/pic.png",
      SITE
    ),
    null
  )
})
