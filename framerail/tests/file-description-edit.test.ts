import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { test } from "node:test"

import { buildPageFileSetDescriptionPayload } from "../src/lib/server/deepwell/page-file-mutation-payloads.ts"
import { pageActionEvent, startPageActionHarness } from "./page-action-test-harness.ts"

const CLIENT_IP = "192.0.2.42"
const SITE_ID = 17
const TRUSTED_CONTEXT = { siteId: SITE_ID, page: "main" }
const ALL_LOCALES = ["en", "ja", "zh_Hans", "ko", "vi", "pl"] as const

test("buildPageFileSetDescriptionPayload serializes description and null clearing", () => {
  assert.deepEqual(
    buildPageFileSetDescriptionPayload({
      siteId: 17,
      pageId: 42,
      userId: 9,
      fileId: 5,
      description: "Attribution note",
      ipAddress: CLIENT_IP
    }),
    {
      site_id: 17,
      page_id: 42,
      user_id: 9,
      file_id: 5,
      description: "Attribution note",
      ip_address: CLIENT_IP
    }
  )

  assert.equal(
    buildPageFileSetDescriptionPayload({
      siteId: 17,
      pageId: 42,
      userId: 9,
      fileId: 5,
      description: null,
      ipAddress: CLIENT_IP
    }).description,
    null
  )
})

test("fileSetDescription action requires a session and forwards payload to Deepwell", async () => {
  const harness = await startPageActionHarness()
  const { client, actions } = harness
  try {
    const calls: Array<{ method: string; params: Record<string, unknown> }> = []
    client.request = async (method: string, params: Record<string, unknown>) => {
      calls.push({ method, params })
      if (method === "session_get") return { user_id: 9 }
      if (method === "file_set_description") {
        return {
          file_id: params.file_id,
          description: params.description
        }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const unauthenticated = await actions.fileSetDescription(
      pageActionEvent({
        action: "fileSetDescription",
        body: {
          siteId: SITE_ID,
          pageId: 42,
          fileId: 5,
          description: "Unauthorized edit"
        },
        siteId: SITE_ID,
        requestContext: { ...TRUSTED_CONTEXT },
        clientAddress: CLIENT_IP
      } as never)
    )
    assert.equal((unauthenticated as { status?: number }).status, 401)
    assert.equal(calls.filter((call) => call.method === "file_set_description").length, 0)

    const updated = await actions.fileSetDescription(
      pageActionEvent({
        action: "fileSetDescription",
        body: {
          siteId: SITE_ID,
          pageId: 42,
          fileId: 5,
          description: "CC BY-SA 3.0 image"
        },
        siteId: SITE_ID,
        sessionToken: "mod-session",
        requestContext: {
          ...TRUSTED_CONTEXT,
          sessionToken: "mod-session"
        },
        clientAddress: CLIENT_IP
      } as never)
    )
    assert.deepEqual(updated, {
      res: {
        file_id: 5,
        description: "CC BY-SA 3.0 image"
      }
    })

    const cleared = await actions.fileSetDescription(
      pageActionEvent({
        action: "fileSetDescription",
        body: {
          siteId: SITE_ID,
          pageId: 42,
          fileId: 5,
          description: null
        },
        siteId: SITE_ID,
        sessionToken: "mod-session",
        requestContext: {
          ...TRUSTED_CONTEXT,
          sessionToken: "mod-session"
        },
        clientAddress: CLIENT_IP
      } as never)
    )
    assert.deepEqual(cleared, {
      res: {
        file_id: 5,
        description: null
      }
    })

    const mutations = calls.filter((call) => call.method === "file_set_description")
    assert.deepEqual(mutations, [
      {
        method: "file_set_description",
        params: {
          site_id: SITE_ID,
          page_id: 42,
          user_id: 9,
          file_id: 5,
          description: "CC BY-SA 3.0 image",
          ip_address: CLIENT_IP
        }
      },
      {
        method: "file_set_description",
        params: {
          site_id: SITE_ID,
          page_id: 42,
          user_id: 9,
          file_id: 5,
          description: null,
          ip_address: CLIENT_IP
        }
      }
    ])
  } finally {
    harness.close()
  }
})

test("file description localization keys exist in all six Fluent locales and Framerail types", async () => {
  for (const locale of ALL_LOCALES) {
    const ftl = await readFile(
      new URL(`../../locales/fluent/wiki-page/${locale}.ftl`, import.meta.url),
      "utf8"
    )
    for (const marker of [
      ".edit-description =",
      ".description =",
      ".no-description =",
      "wiki-page-file-description =",
      ".label =",
      ".placeholder =",
      ".toast ="
    ]) {
      assert.ok(ftl.includes(marker), `${locale}.ftl missing ${marker}`)
    }
  }

  const presentation = await readFile(
    new URL("../src/lib/server/load/page/page-presentation.ts", import.meta.url),
    "utf8"
  )
  const types = await readFile(new URL("../src/types/index.ts", import.meta.url), "utf8")

  for (const key of [
    "wiki-page-file-list.edit-description",
    "wiki-page-file-info.description",
    "wiki-page-file-info.no-description",
    "wiki-page-file-description",
    "wiki-page-file-description.label",
    "wiki-page-file-description.placeholder",
    "wiki-page-file-description.toast"
  ]) {
    assert.ok(
      presentation.includes(`"${key}": {}`),
      `page-presentation.ts missing ${key}`
    )
    assert.ok(types.includes(`"${key}": string`), `types/index.ts missing ${key}`)
  }
})

test("file UI components wire description display and moderator description editor", async () => {
  const [modal, list, pane] = await Promise.all([
    readFile(
      new URL(
        "../src/routes/(app)/[slug]/[...extra]/WikidotFileInfoModal.svelte",
        import.meta.url
      ),
      "utf8"
    ),
    readFile(
      new URL("../src/routes/(app)/[slug]/[...extra]/FileList.svelte", import.meta.url),
      "utf8"
    ),
    readFile(
      new URL("../src/routes/(app)/[slug]/[...extra]/FilePane.svelte", import.meta.url),
      "utf8"
    )
  ])

  assert.ok(modal.includes("data-file-description"))
  assert.ok(modal.includes("wiki-page-file-info.description"))
  assert.ok(list.includes("openFileDescription"))
  assert.ok(list.includes("wiki-page-file-list.edit-description"))
  assert.ok(pane.includes('action="?/fileSetDescription"'))
  assert.ok(pane.includes('id="file-description-edit"'))
})
