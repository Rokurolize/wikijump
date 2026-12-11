import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const routedSiteId = 17
const sessionToken = "forum-enabled-session"

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let forumEnabledAction: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  ;({ forumEnabledAction } = await vite.ssrLoadModule("/src/lib/server/load/admin.ts"))
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const actionEvent = (submittedSiteId: SsrModuleExport, enabled: boolean) => {
  const data = new FormData()
  data.set("siteId", String(submittedSiteId))
  data.set("expectedSettingsRevision", "4")
  if (enabled) data.set("forumEnabled", "on")

  return {
    request: new Request(`https://wikijump.test/--/admin?/forumEnabled`, {
      method: "POST",
      body: data,
      headers: {
        "X-Wikijump-Site-Id": String(routedSiteId),
        "X-Wikijump-Site-Slug": "test"
      }
    }),
    cookies: { get: () => sessionToken },
    getClientAddress: () => "192.0.2.63"
  }
}

test("forum availability updates stay bound to the routed site", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "session_get") return { user_id: 41 }
    if (method === "site_update") return { settings_revision: 5 }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const denied = await forumEnabledAction(actionEvent(999, true))
  assert.equal(denied.status, 403)
  assert.deepEqual(calls, [])

  calls.length = 0
  const enabled = await forumEnabledAction(actionEvent(routedSiteId, true))
  assert.equal(enabled.forumEnabled, true)
  assert.equal(enabled.res.settings_revision, 5)

  calls.length = 0
  const disabled = await forumEnabledAction(actionEvent(routedSiteId, false))
  assert.equal(disabled.forumEnabled, false)
  assert.deepEqual(calls, [
    {
      method: "session_get",
      params: [sessionToken],
      context: undefined
    },
    {
      method: "site_update",
      params: {
        site: routedSiteId,
        expected_settings_revision: 4,
        user_id: 41,
        forum_enabled: false,
        ip_address: "192.0.2.63"
      },
      context: { sessionToken, siteId: routedSiteId }
    }
  ])
})
