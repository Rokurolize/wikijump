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

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  const errorModule = await vite.ssrLoadModule("/src/routes/(app)/+error.svelte")
  errorPage = errorModule.default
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

const pageError = (view: "missing" | "permissions", compiledBody: string) => ({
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
  compiled_body_html: compiledBody,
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
          params: { slug: "some-page" },
          route: { id: "/(app)/[slug]/[...extra]" },
          shallow: null,
          state: {},
          status,
          url: new URL("https://scp-wiki.wikijump.localhost/some-page")
        }
      }
    ]
  ])

const countOccurrences = (body: string, needle: string) => body.split(needle).length - 1

test("a permissions (403) page wraps its body in exactly one #page-content", () => {
  const { body } = render(errorPage, {
    context: pageContext(403, pageError("permissions", "<p>You must be logged in.</p>"))
  })
  assert.match(
    body,
    /<div id="page-content"[^>]*>(?:<!--[^>]*-->)*<p>You must be logged in\.<\/p>/u
  )
  assert.equal(countOccurrences(body, 'id="page-content"'), 1)
})

test("a missing page still renders exactly one #page-content (no duplicate wrapper)", () => {
  const { body } = render(errorPage, {
    context: pageContext(404, pageError("missing", "<p>Missing template body.</p>"))
  })
  assert.equal(countOccurrences(body, 'id="page-content"'), 1)
  assert.match(body, /Missing template body\./u)
})

test("a generic non-page error keeps the route-error shell without #page-content", () => {
  const { body } = render(errorPage, {
    context: pageContext(500, { status: 500, message: "Internal Error" })
  })
  assert.match(body, /id="route-error"/u)
  assert.equal(countOccurrences(body, 'id="page-content"'), 0)
})
