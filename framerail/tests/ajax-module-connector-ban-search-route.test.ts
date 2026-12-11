import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let route: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  route = await vite.ssrLoadModule(
    "/src/routes/(app)/ajax-module-connector.php/+server.ts"
  )
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const request = () =>
  new Request("https://scp-wiki.wikijump.localhost/ajax-module-connector.php", {
    method: "POST",
    headers: {
      "content-type": "application/x-www-form-urlencoded",
      "X-Wikijump-Site-Id": "6000005",
      "X-Wikijump-Site-Slug": "scp-wiki"
    },
    body: new URLSearchParams({
      moduleName: "moderation/BanSearchModule",
      user: "target-user"
    })
  })

test("BanSearch route returns sign-in without a Deepwell lookup for anonymous viewers", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const response = await route.POST({
    request: request(),
    cookies: { get: () => undefined },
    getClientAddress: () => "192.0.2.1"
  })

  assert.equal(response.status, 200)
  assert.deepEqual(await response.json(), {
    status: "ok",
    outcome: "sign_in",
    public_reason: null
  })
  assert.equal(response.headers.get("cache-control"), "no-store")
  assert.deepEqual(calls, [])
})

test("BanSearch route forwards one authenticated lookup with the client IP", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "wikidot_ban_search_module") {
      return { status: "ok", outcome: "banned", public_reason: "public copy" }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const response = await route.POST({
    request: request(),
    cookies: {
      get: (name: string) => (name === "wikijump_token" ? "session-token" : undefined)
    },
    getClientAddress: () => "192.0.2.1"
  })

  assert.equal(response.status, 200)
  assert.deepEqual(await response.json(), {
    status: "ok",
    outcome: "banned",
    public_reason: "public copy"
  })
  assert.equal(response.headers.get("cache-control"), "no-store")
  assert.equal(calls.length, 1)
  assert.equal(calls[0].method, "wikidot_ban_search_module")
  assert.deepEqual(calls[0].params, {
    site_id: 6000005,
    user: "target-user",
    ip_address: "192.0.2.1"
  })
  assert.equal(calls[0].context.sessionToken, "session-token")
  assert.equal(calls[0].context.siteId, 6000005)
})

test("BanSearch route maps an unauthenticated Deepwell rejection to sign-in", async () => {
  client.request = async () => {
    const error = new Error("not authenticated") as Error & { code: number }
    error.code = 3007
    throw error
  }

  const response = await route.POST({
    request: request(),
    cookies: {
      get: (name: string) => (name === "wikijump_token" ? "expired-token" : undefined)
    },
    getClientAddress: () => "192.0.2.1"
  })

  assert.equal(response.status, 200)
  assert.deepEqual(await response.json(), {
    status: "ok",
    outcome: "sign_in",
    public_reason: null
  })
})
