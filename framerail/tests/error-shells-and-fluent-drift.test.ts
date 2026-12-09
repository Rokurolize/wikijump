import assert from "node:assert/strict"
import fs from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const repoRoot = path.resolve(root, "..")

let previousWorkingDirectory: string | undefined
let vite: Awaited<ReturnType<typeof createTestViteServer>> | undefined
let render: (
  component: unknown,
  options?: { context?: Map<unknown, unknown> }
) => { head: string; body: string }
let rootErrorPage: unknown
let appErrorPage: unknown
let appErrorDocumentTitle: (status: number, error: unknown) => string
let adminErrorPage: unknown
let userErrorPage: unknown

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  rootErrorPage = (await vite.ssrLoadModule("/src/routes/+error.svelte")).default
  const appErrorModule = await vite.ssrLoadModule("/src/routes/(app)/+error.svelte")
  appErrorPage = appErrorModule.default
  appErrorDocumentTitle = appErrorModule.appErrorDocumentTitle
  adminErrorPage = (
    await vite.ssrLoadModule("/src/routes/(native)/[x+2d]/admin/+error.svelte")
  ).default
  userErrorPage = (
    await vite.ssrLoadModule("/src/routes/(native)/[x+2d]/user/+error.svelte")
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

const makePageError = (
  view: "missing" | "permissions",
  overrides: Record<string, unknown> = {}
) => ({
  view,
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
  compiled_body_html: "",
  missing_template: false,
  ...overrides
})

const makeContext = (
  status: number,
  error: unknown,
  data: Record<string, unknown> = {},
  routeId = "/(app)/[slug]/[...extra]"
) =>
  new Map([
    [
      "__request__",
      {
        page: {
          data,
          error,
          form: null,
          params: { slug: "some-page" },
          route: { id: routeId },
          shallow: null,
          state: {},
          status,
          url: new URL("https://scp-wiki.wikijump.localhost/some-page")
        }
      }
    ]
  ])

test("(app)/+error.svelte never produces an empty <title> for a missing page without site.name", () => {
  const noNameError = makePageError("missing", {
    site: { site_id: 6000005, default_page: "main", name: "   " }
  })
  assert.equal(appErrorDocumentTitle(404, noNameError), "Not Found")
  const { head } = render(appErrorPage, { context: makeContext(404, noNameError) })
  assert.match(head, /<title>Not Found<\/title>/u)
})

test("root and (app) error shells localize status titles and messages when internationalization is present", () => {
  const i18n = {
    "error-http.not-found-title": "見つかりません",
    "error-http.not-found-message": "要求されたリソースは見つかりませんでした。"
  }

  for (const [label, component] of [
    ["root", rootErrorPage],
    ["(app)", appErrorPage]
  ] as const) {
    const { head, body } = render(component, {
      context: makeContext(
        404,
        { status: 404, message: "Not Found" },
        { internationalization: i18n }
      )
    })
    assert.match(head, /<title>見つかりません<\/title>/u, `${label} title`)
    assert.match(body, /<h1>見つかりません<\/h1>/u, `${label} h1`)
    assert.match(
      body,
      /<p>要求されたリソースは見つかりませんでした。<\/p>/u,
      `${label} message`
    )
  }
})

test("WikiPageError renders wiki-page-private and wiki-page-banned fallbacks when permissions body is empty", () => {
  const privateError = makePageError("permissions", {
    compiled_body_html: "   ",
    internationalization: {
      "wiki-page-private": "+ Private content\n\nThis area of the website is private."
    }
  })
  const { body: privateBody } = render(appErrorPage, {
    context: makeContext(403, privateError)
  })
  assert.match(privateBody, /<h1[^>]*>Private content<\/h1>/u)
  assert.match(privateBody, /This area of the website is private\./u)
  assert.doesNotMatch(privateBody, /\+ Private content/u)

  const bannedError = makePageError("permissions", {
    compiled_body_html: "",
    banned: true,
    internationalization: {
      "wiki-page-private": "+ Private content\n\nPrivate body.",
      "wiki-page-banned": "+ You have been banned\n\nYou are currently banned."
    }
  })
  const { body: bannedBody } = render(appErrorPage, {
    context: makeContext(403, bannedError)
  })
  assert.match(bannedBody, /<h1[^>]*>You have been banned<\/h1>/u)
  assert.match(bannedBody, /You are currently banned\./u)
})

test("WikiPageError localizes default 404 heading and create link when keys are supplied", () => {
  const missing = makePageError("missing", {
    compiled_body_html: "<p>存在しません。</p>",
    internationalization: {
      "wiki-page-missing-title": "このページはまだ存在しません。",
      "wiki-page-create-link": "ページを作成"
    }
  })
  const { body } = render(appErrorPage, { context: makeContext(404, missing) })
  assert.match(body, /<div id="page-title"[^>]*>このページはまだ存在しません。<\/div>/u)
  assert.match(body, />ページを作成<\/a>/u)
})

test("native admin and user error shells render non-empty fallbacks when internationalization is absent", () => {
  const { head: adminHead, body: adminBody } = render(adminErrorPage, {
    context: makeContext(403, { view: "admin_permissions" }, {}, "/(native)/[x+2d]/admin")
  })
  assert.match(adminHead, /<title>[^<]+<\/title>/u)
  assert.match(adminBody, /<h1>[^<]+<\/h1>/u)
  assert.match(adminBody, /permission|authorized/iu)

  const { head: userHead, body: userBody } = render(userErrorPage, {
    context: makeContext(
      404,
      { view: "user_missing" },
      {},
      "/(native)/[x+2d]/user/[slug]"
    )
  })
  assert.match(userHead, /<title>[^<]+<\/title>/u)
  assert.match(userBody, /<h1>[^<]+<\/h1>/u)
  assert.match(userBody, /user|exist/iu)
})

test("Locales TypeScript interface stays in sync with all locales/fluent/*/en.ftl keys", async () => {
  const fluentDir = path.join(repoRoot, "locales", "fluent")
  const folders = (await fs.readdir(fluentDir)).sort()
  const enKeys = new Set<string>()

  for (const folder of folders) {
    const enFile = path.join(fluentDir, folder, "en.ftl")
    let text: string
    try {
      text = await fs.readFile(enFile, "utf8")
    } catch {
      continue
    }
    let currentId: string | null = null
    for (const line of text.split(/\r?\n/u)) {
      const msg = /^([a-zA-Z][a-zA-Z0-9_-]*)\s*=/u.exec(line)
      if (msg) {
        currentId = msg[1]
        enKeys.add(currentId)
        continue
      }
      if (/^-[a-zA-Z]/u.test(line)) {
        currentId = null
        continue
      }
      const attr = /^\s+\.([a-zA-Z][a-zA-Z0-9_-]*)\s*=/u.exec(line)
      if (attr && currentId) {
        enKeys.add(`${currentId}.${attr[1]}`)
      }
    }
  }

  const typesText = await fs.readFile(path.join(root, "src/types/index.ts"), "utf8")
  const typeKeys = new Set<string>()
  for (const match of typesText.matchAll(/^\s+"?([a-zA-Z0-9_.-]+)"?:\s*string/gmu)) {
    typeKeys.add(match[1])
  }

  const missingFromTypes = [...enKeys].filter((key) => !typeKeys.has(key)).sort()
  const extraInTypes = [...typeKeys].filter((key) => !enKeys.has(key)).sort()
  assert.deepEqual(
    missingFromTypes,
    [],
    `Locales interface is missing ${missingFromTypes.length} en.ftl keys: ${missingFromTypes.slice(0, 10).join(", ")}`
  )
  assert.deepEqual(
    extraInTypes,
    [],
    `Locales interface has ${extraInTypes.length} stale keys not in en.ftl: ${extraInTypes.slice(0, 10).join(", ")}`
  )
})
