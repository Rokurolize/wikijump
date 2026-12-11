import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { test } from "node:test"
import { fileURLToPath } from "node:url"

import { createJiti } from "jiti"

const libRoot = fileURLToPath(new URL("../src/lib/", import.meta.url))
const superformsStub = fileURLToPath(
  new URL("./fixtures/history-action-superforms-stub.ts", import.meta.url)
)
const jiti = createJiti(import.meta.url, {
  alias: {
    $lib: libRoot,
    "sveltekit-superforms": superformsStub,
    "sveltekit-superforms/adapters": superformsStub
  }
})

const { pageRevisionEditAction } = await jiti.import<{
  pageRevisionEditAction: (event: unknown) => Promise<Record<string, unknown>>
}>(
  fileURLToPath(
    new URL("../src/lib/server/load/page/page-revision-actions.ts", import.meta.url)
  )
)
const { client } = await jiti.import<{
  client: {
    request: (
      method: string,
      params: Record<string, unknown>,
      requestContext?: Record<string, unknown>
    ) => Promise<unknown>
  }
}>(fileURLToPath(new URL("../src/lib/server/deepwell/index.ts", import.meta.url)))

const makeRevisionEditEvent = (body: Record<string, unknown>, sessionToken?: string) => ({
  request: new Request("https://pentest.wikijump.localhost/test-page?/revisionEdit", {
    method: "POST",
    headers: {
      "Content-Type": "text/plain",
      "X-Wikijump-Site-Id": "6000402",
      "X-Wikijump-Site-Slug": "test-page"
    },
    body: JSON.stringify(body)
  }),
  locals: {
    requestContext: {
      siteId: 6000402,
      page: "test-page",
      ...(sessionToken !== undefined ? { sessionToken } : {})
    }
  },
  params: { slug: "test-page" },
  getClientAddress: () => "192.0.2.55"
})

test("pageRevisionEditAction preserves existing hidden fields and sends page_revision_edit RPC", async () => {
  const originalRequest = client.request.bind(client)
  const calls: { method: string; params: Record<string, unknown> }[] = []
  client.request = async (method: string, params: Record<string, unknown>) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return {
        user_id: 777
      }
    }
    if (method === "page_revision_get_by_id") {
      return {
        revision_id: 9001,
        hidden: ["wikitext"],
        comments: "original abusive comment"
      }
    }
    if (method === "page_revision_edit") {
      return {
        revision_id: 9001,
        hidden: params.hidden,
        comments: params.comments
      }
    }
    throw new Error(`unexpected RPC method: ${method}`)
  }

  try {
    const result = await pageRevisionEditAction(
      makeRevisionEditEvent(
        {
          siteId: 6000402,
          pageId: 42,
          revisionId: 9001,
          comments: "[removed by moderator]"
        },
        "session-token-777"
      )
    )

    assert.deepEqual(
      calls.map((call) => call.method),
      ["session_get", "page_revision_get_by_id", "page_revision_edit"]
    )
    assert.deepEqual(calls[2].params, {
      site_id: 6000402,
      page_id: 42,
      revision_id: 9001,
      user_id: 777,
      ip_address: "192.0.2.55",
      hidden: ["wikitext"],
      comments: "[removed by moderator]",
      details: {
        compiled_html: false,
        wikitext: false
      }
    })
    assert.deepEqual(result, {
      res: {
        revision_id: 9001,
        hidden: ["wikitext"],
        comments: "[removed by moderator]"
      }
    })
  } finally {
    client.request = originalRequest
  }
})

test("pageRevisionEditAction requires an authenticated session", async () => {
  const originalRequest = client.request.bind(client)
  let called = false
  client.request = async () => {
    called = true
    return null
  }

  try {
    const result = await pageRevisionEditAction(
      makeRevisionEditEvent({
        siteId: 6000402,
        pageId: 42,
        revisionId: 9001,
        comments: "[removed by moderator]"
      })
    )

    assert.equal(called, false)
    assert.equal(result.status, 401)
  } finally {
    client.request = originalRequest
  }
})

test("HistoryPane wires the revisionEdit moderation action and i18n keys", async () => {
  const [actionRegistry, pane, presentation] = await Promise.all([
    readFile(
      new URL("../src/lib/server/load/page/page-actions.ts", import.meta.url),
      "utf8"
    ),
    readFile(
      new URL(
        "../src/routes/(app)/[slug]/[...extra]/HistoryPane.svelte",
        import.meta.url
      ),
      "utf8"
    ),
    readFile(
      new URL("../src/lib/server/load/page/page-presentation.ts", import.meta.url),
      "utf8"
    )
  ])

  assert.match(actionRegistry, /revisionEdit: pageRevisionEditAction/u)
  assert.match(pane, /fetch\("\?\/revisionEdit"/u)
  assert.match(pane, /class="revision-comment-edit-form"/u)
  assert.match(pane, /wiki-page-revision-edit-comment/u)
  assert.match(presentation, /"wiki-page-revision-edit-comment": \{\}/u)
})
