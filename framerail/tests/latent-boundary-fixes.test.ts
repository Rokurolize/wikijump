import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import {
  DEEPWELL_FORUM_DISABLED,
  DEEPWELL_NOT_AUTHENTICATED,
  DEEPWELL_PERMISSION_DENIED
} from "../src/lib/server/deepwell/public-error.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const routedSiteId = 17
const sessionToken = "latent-boundary-session"

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let userLocaleSwitchAction: SsrModuleExport
let forumPostSourceGetRoute: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  ;({ userLocaleSwitchAction } = await vite.ssrLoadModule(
    "/src/lib/server/load/user-settings.ts"
  ))
  ;({ GET: forumPostSourceGetRoute } = await vite.ssrLoadModule(
    "/src/routes/api/v1/forum/posts/[id]/source/+server.ts"
  ))
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const makeLocaleSwitchEvent = (returnTo: string) => {
  const data = new FormData()
  data.set("locale", "en")
  data.set("returnTo", returnTo)

  return {
    request: new Request("https://wikijump.test/-/settings?/localeSwitch", {
      method: "POST",
      body: data,
      headers: {
        "X-Wikijump-Site-Id": String(routedSiteId),
        "X-Wikijump-Site-Slug": "test"
      }
    }),
    cookies: { get: () => sessionToken },
    getClientAddress: () => "192.0.2.77",
    locals: { requestContext: { sessionToken, siteId: routedSiteId } }
  }
}

test("userLocaleSwitchAction rejects backslash and control-char open redirects in returnTo", async () => {
  client.request = async (method) => {
    if (method === "session_get") return { user_id: 41 }
    if (method === "user_get") return { user_id: 41, locales: ["ja"] }
    if (method === "user_edit") return { ok: true }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  for (const unsafeTarget of [
    "/\\evil.com",
    "/\\evil.com/phish",
    "//evil.com",
    "/\t/evil.com",
    "/foo\r\nSet-Cookie: a=b",
    "https://evil.com"
  ]) {
    let caught: unknown
    try {
      await userLocaleSwitchAction(makeLocaleSwitchEvent(unsafeTarget))
    } catch (error) {
      caught = error
    }
    assert.ok(
      caught && typeof caught === "object" && "status" in caught && "location" in caught,
      `expected redirect for ${JSON.stringify(unsafeTarget)}`
    )
    assert.equal((caught as { status: number }).status, 303)
    assert.equal(
      (caught as { location: string }).location,
      "/",
      `unsafe returnTo ${JSON.stringify(unsafeTarget)} must fall back to "/"`
    )
  }

  let validRedirect: unknown
  try {
    await userLocaleSwitchAction(makeLocaleSwitchEvent("/-/settings?tab=locale#top"))
  } catch (error) {
    validRedirect = error
  }
  assert.equal(
    (validRedirect as { location: string }).location,
    "/-/settings?tab=locale#top"
  )
})

test("api/v1/forum/posts/[id]/source maps Deepwell auth and forum-disabled errors instead of throwing 500", async () => {
  const cases = [
    {
      code: DEEPWELL_FORUM_DISABLED,
      message: "this site's forums are disabled",
      expectedStatus: 403,
      expectedError: "forum_disabled"
    },
    {
      code: DEEPWELL_PERMISSION_DENIED,
      message: "permission denied",
      expectedStatus: 403,
      expectedError: "permission_denied"
    },
    {
      code: DEEPWELL_NOT_AUTHENTICATED,
      message: "not authenticated",
      expectedStatus: 401,
      expectedError: "not_authenticated"
    }
  ]

  for (const testCase of cases) {
    client.request = async () => {
      throw Object.assign(new Error(testCase.message), { code: testCase.code })
    }

    const response = (await forumPostSourceGetRoute({
      params: { id: "42" },
      locals: { requestContext: { sessionToken, siteId: routedSiteId } }
    })) as Response

    assert.equal(response.status, testCase.expectedStatus)
    assert.equal(response.headers.get("cache-control"), "no-store")
    const body = (await response.json()) as { error: string }
    assert.equal(body.error, testCase.expectedError)
  }
})
