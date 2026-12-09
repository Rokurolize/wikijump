import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string | undefined
let vite: Awaited<ReturnType<typeof createTestViteServer>> | undefined
let render: (
  component: unknown,
  options?: { context?: Map<unknown, unknown> }
) => { head: string; body: string }
let errorPage: unknown
let appErrorDocumentTitle: (status: number, error: unknown) => string

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  const errorModule = await vite.ssrLoadModule("/src/routes/(app)/+error.svelte")
  errorPage = errorModule.default
  appErrorDocumentTitle = errorModule.appErrorDocumentTitle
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

const missingPage = (name?: string) => ({
  view: "missing" as const,
  forms: {
    pageEditForm: validatedForm("page-edit"),
    pageRestoreForm: validatedForm("page-restore")
  },
  site: {
    site_id: 6000005,
    default_page: "main",
    ...(name === undefined ? {} : { name })
  },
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
  compiled_body_html: "<p>This page doesn't exist.</p>",
  missing_template: true
})

const pageContext = (status: number, error: unknown) =>
  new Map([
    [
      "__request__",
      {
        page: {
          data: {},
          error,
          form: null,
          params: { slug: "par-smp-spec-missing-20261206" },
          route: { id: "/(app)/[slug]/[...extra]" },
          shallow: null,
          state: {},
          status,
          url: new URL(
            "https://scp-wiki.wikijump.localhost/par-smp-spec-missing-20261206"
          )
        }
      }
    ]
  ])

test("a missing-page 404 document title is the site name alone", () => {
  assert.equal(
    appErrorDocumentTitle(404, missingPage("SCP Foundation")),
    "SCP Foundation"
  )
  assert.equal(appErrorDocumentTitle(404, missingPage("")), "Not Found")
  assert.equal(appErrorDocumentTitle(404, missingPage()), "Not Found")
})

test("a generic non-page 404 keeps the HTTP error title", () => {
  assert.equal(
    appErrorDocumentTitle(404, { status: 404, message: "Not Found" }),
    "Not Found"
  )
  assert.equal(
    appErrorDocumentTitle(404, {
      status: 404,
      message: "Not Found",
      site: { name: "SCP Foundation" }
    }),
    "Not Found"
  )
})

test("permission and server errors keep their HTTP titles", () => {
  assert.equal(
    appErrorDocumentTitle(403, { ...missingPage("SCP Foundation"), view: "permissions" }),
    "Forbidden"
  )
  assert.equal(
    appErrorDocumentTitle(500, missingPage("SCP Foundation")),
    "Internal Error"
  )
  assert.equal(
    appErrorDocumentTitle(400, { status: 400, message: "Bad Request" }),
    "Request Error"
  )
})

test("rendered error pages title a missing page with the site name and a generic 404 with Not Found", () => {
  const missing = render(errorPage, {
    context: pageContext(404, missingPage("SCP Foundation"))
  })
  assert.match(missing.head, /<title>SCP Foundation<\/title>/)
  assert.match(missing.body, /This page doesn't exist\./)
  assert.doesNotMatch(missing.body, /id="route-error"/)

  const generic = render(errorPage, {
    context: pageContext(404, { status: 404, message: "Not Found" })
  })
  assert.match(generic.head, /<title>Not Found<\/title>/)
  assert.match(generic.body, /id="route-error"/)
  assert.match(generic.body, /data-status="404"/)
  assert.match(generic.body, /The requested resource could not be found\./)
  assert.doesNotMatch(generic.head, /<title>SCP Foundation<\/title>/)
})
