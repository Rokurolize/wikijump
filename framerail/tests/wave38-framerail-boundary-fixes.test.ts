import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import {
  DEEPWELL_FORUM_DISABLED,
  DEEPWELL_NOT_AUTHENTICATED,
  DEEPWELL_PERMISSION_DENIED,
  DEEPWELL_RATE_LIMITED,
  DEEPWELL_SESSION_INVALID
} from "../src/lib/server/deepwell/public-error.ts"
import { failForActionError } from "../src/lib/server/load/action-error.ts"
import { resolvePageRedirect } from "../src/lib/server/page-redirect.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const routedSiteId = 29
const sessionToken = "wave38-boundary-session"

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let pagePreviewGetRoute: SsrModuleExport
let autocompleteGetRoute: SsrModuleExport
let adminBackupGetRoute: SsrModuleExport
let adminSettingsExportGetRoute: SsrModuleExport
let adminSettingsImportPostRoute: SsrModuleExport
let messageRecipientGetRoute: SsrModuleExport
let adminInvitationsActions: {
  create: SsrModuleExport
  cancel: SsrModuleExport
}

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  ;({ GET: pagePreviewGetRoute } = await vite.ssrLoadModule(
    "/src/routes/(app)/[slug]/preview/+server.ts"
  ))
  ;({ GET: autocompleteGetRoute } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/autocomplete/+server.ts"
  ))
  ;({ GET: adminBackupGetRoute } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/backup/+server.ts"
  ))
  ;({ GET: adminSettingsExportGetRoute } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/site-settings-export/+server.ts"
  ))
  ;({ POST: adminSettingsImportPostRoute } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/site-settings-import/+server.ts"
  ))
  ;({ GET: messageRecipientGetRoute } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/compose/recipient/+server.ts"
  ))
  ;({ actions: adminInvitationsActions } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/admin/invitations/+page.server.ts"
  ))
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const siteHeaders = {
  "X-Wikijump-Site-Id": String(routedSiteId),
  "X-Wikijump-Site-Slug": "test"
}

const rpcError = (code: number, message: string) =>
  Object.assign(new Error(message), { code })

test("resolvePageRedirect rejects backslash and control-char open redirects in wikidot_module", () => {
  for (const unsafeLocation of [
    "/\\evil.test/phish",
    "/\\/evil.test",
    "/\t/evil.test",
    "/target\r\nSet-Cookie: a=b",
    "/target\x00/x",
    "/target\x7f"
  ]) {
    assert.equal(
      resolvePageRedirect(
        { redirect_page: unsafeLocation, redirect_kind: "wikidot_module" },
        "source",
        undefined,
        "https://example.test/source"
      ),
      null,
      `expected ${JSON.stringify(unsafeLocation)} to fail closed`
    )
  }

  // Also reject control chars or backslashes smuggled through route suffix mapping.
  for (const unsafeExtra of ["\\evil.test", "ok\r\nInjected: 1", "bad\x00path"]) {
    assert.equal(
      resolvePageRedirect(
        { redirect_page: "/base/", redirect_kind: "wikidot_module" },
        "source",
        unsafeExtra,
        "https://example.test/source"
      ),
      null,
      `expected extra ${JSON.stringify(unsafeExtra)} to fail closed`
    )
  }
})

test("/[slug]/preview maps Deepwell permission, auth, rate-limit, and not-found codes accurately", async () => {
  const cases = [
    {
      code: DEEPWELL_PERMISSION_DENIED,
      message: "permission denied",
      expectedStatus: 403
    },
    {
      code: DEEPWELL_NOT_AUTHENTICATED,
      message: "not authenticated",
      expectedStatus: 401
    },
    {
      code: DEEPWELL_SESSION_INVALID,
      message: "session invalid",
      expectedStatus: 401
    },
    {
      code: DEEPWELL_RATE_LIMITED,
      message: "rate limited",
      expectedStatus: 429
    },
    {
      code: 2005,
      message: "page not found",
      expectedStatus: 404
    }
  ]

  for (const testCase of cases) {
    client.request = async () => {
      throw rpcError(testCase.code, testCase.message)
    }

    const response = (await pagePreviewGetRoute({
      params: { slug: "scp-173" },
      request: new Request("https://wikijump.test/scp-173/preview", {
        headers: siteHeaders
      }),
      cookies: { get: () => sessionToken }
    })) as Response

    assert.equal(
      response.status,
      testCase.expectedStatus,
      `expected HTTP ${testCase.expectedStatus} for Deepwell code ${testCase.code}`
    )
    assert.equal(response.headers.get("cache-control"), "no-store")
  }

  // Successful response varies by Cookie so caches never mix authenticated and anonymous previews.
  client.request = async () => ({
    preview_html: "<p>Preview</p>",
    has_explicit_preview: true
  })
  const okResponse = (await pagePreviewGetRoute({
    params: { slug: "scp-173" },
    request: new Request("https://wikijump.test/scp-173/preview", {
      headers: siteHeaders
    }),
    cookies: { get: () => sessionToken }
  })) as Response
  assert.equal(okResponse.status, 200)
  assert.equal(okResponse.headers.get("vary"), "Cookie")
})

test("/-/autocomplete maps Deepwell RPC errors and sets cache-control: no-store", async () => {
  const cases = [
    {
      code: DEEPWELL_NOT_AUTHENTICATED,
      message: "not authenticated",
      expectedStatus: 401,
      expectedError: "not_authenticated"
    },
    {
      code: DEEPWELL_SESSION_INVALID,
      message: "session invalid",
      expectedStatus: 401,
      expectedError: "not_authenticated"
    },
    {
      code: DEEPWELL_PERMISSION_DENIED,
      message: "permission denied",
      expectedStatus: 403,
      expectedError: "permission_denied"
    },
    {
      code: DEEPWELL_RATE_LIMITED,
      message: "rate limited",
      expectedStatus: 429,
      expectedError: "rate_limited"
    }
  ]

  for (const testCase of cases) {
    client.request = async () => {
      throw rpcError(testCase.code, testCase.message)
    }

    const url = new URL("https://wikijump.test/-/autocomplete?kind=members&q=alice")
    const response = (await autocompleteGetRoute({
      url,
      request: new Request(url, { headers: siteHeaders }),
      cookies: { get: () => sessionToken }
    })) as Response

    assert.equal(response.status, testCase.expectedStatus)
    assert.equal(response.headers.get("cache-control"), "no-store")
    const body = (await response.json()) as { error: string }
    assert.equal(body.error, testCase.expectedError)
  }

  client.request = async () => ({
    query: "alice",
    kind: "members",
    suggestions: [{ value: "alice", label: "Alice", kind: "members" }]
  })
  const okUrl = new URL("https://wikijump.test/-/autocomplete?kind=members&q=alice")
  const okResponse = (await autocompleteGetRoute({
    url: okUrl,
    request: new Request(okUrl, { headers: siteHeaders }),
    cookies: { get: () => sessionToken }
  })) as Response
  assert.equal(okResponse.status, 200)
  assert.equal(okResponse.headers.get("cache-control"), "no-store")
})

test("admin backup and settings transfer endpoints map InvalidSessionToken (401) and RateLimited (429)", async () => {
  const errorCases = [
    { code: DEEPWELL_SESSION_INVALID, message: "session invalid", expectedStatus: 401 },
    { code: DEEPWELL_RATE_LIMITED, message: "rate limited", expectedStatus: 429 }
  ]

  for (const testCase of errorCases) {
    client.request = async () => {
      throw rpcError(testCase.code, testCase.message)
    }

    const backupRes = (await adminBackupGetRoute({
      request: new Request("https://wikijump.test/-/admin/backup", {
        headers: siteHeaders
      }),
      locals: { requestContext: { sessionToken, siteId: routedSiteId } }
    })) as Response
    assert.equal(backupRes.status, testCase.expectedStatus)
    assert.equal(backupRes.headers.get("cache-control"), "no-store")

    const exportUrl = new URL("https://wikijump.test/-/admin/site-settings-export")
    const exportRes = (await adminSettingsExportGetRoute({
      url: exportUrl,
      request: new Request(exportUrl, { headers: siteHeaders }),
      locals: { requestContext: { sessionToken, siteId: routedSiteId } },
      getClientAddress: () => "192.0.2.55"
    })) as Response
    assert.equal(exportRes.status, testCase.expectedStatus)
    assert.equal(exportRes.headers.get("cache-control"), "no-store")

    const formData = new FormData()
    formData.set(
      "document",
      new File(["[general]\n"], "settings.toml", { type: "application/toml" })
    )
    const importRes = (await adminSettingsImportPostRoute({
      request: new Request("https://wikijump.test/-/admin/site-settings-import", {
        method: "POST",
        headers: siteHeaders,
        body: formData
      }),
      locals: { requestContext: { sessionToken, siteId: routedSiteId } },
      getClientAddress: () => "192.0.2.55"
    })) as Response
    assert.equal(importRes.status, testCase.expectedStatus)
    assert.equal(importRes.headers.get("cache-control"), "no-store")
  }
})

test("/-/messages/compose/recipient maps Deepwell auth, permission, and rate-limit errors", async () => {
  const cases = [
    { code: DEEPWELL_SESSION_INVALID, message: "session invalid", expectedStatus: 401 },
    {
      code: DEEPWELL_NOT_AUTHENTICATED,
      message: "not authenticated",
      expectedStatus: 401
    },
    {
      code: DEEPWELL_PERMISSION_DENIED,
      message: "permission denied",
      expectedStatus: 403
    },
    { code: DEEPWELL_RATE_LIMITED, message: "rate limited", expectedStatus: 429 }
  ]

  for (const testCase of cases) {
    client.request = async () => {
      throw rpcError(testCase.code, testCase.message)
    }

    const response = (await messageRecipientGetRoute({
      url: new URL("https://wikijump.test/-/messages/compose/recipient?userId=42"),
      locals: { requestContext: { sessionToken, siteId: routedSiteId } }
    })) as Response

    assert.equal(response.status, testCase.expectedStatus)
    assert.equal(response.headers.get("cache-control"), "no-store")
  }
})

test("failForActionError maps RateLimited (429) and ForumDisabled (403), and admin invitations validates IDs & auth errors", async () => {
  const rateLimited = failForActionError({
    message: "Too many requests",
    code: DEEPWELL_RATE_LIMITED
  })
  assert.equal(rateLimited.status, 429)

  const forumDisabled = failForActionError({
    message: "Forums disabled",
    code: DEEPWELL_FORUM_DISABLED
  })
  assert.equal(forumDisabled.status, 403)

  // Unsafe integer coercion in admin invitations cancel action must fail with 400.
  let rpcCalled = false
  client.request = async () => {
    rpcCalled = true
    return true
  }
  for (const badId of ["9007199254740993", "1e2", "1.0", "+5"]) {
    const form = new FormData()
    form.set("invitation_id", badId)
    const result = (await adminInvitationsActions.cancel({
      request: new Request("https://wikijump.test/-/admin/invitations?/cancel", {
        method: "POST",
        headers: siteHeaders,
        body: form
      }),
      cookies: { get: () => sessionToken },
      locals: { requestContext: { sessionToken, siteId: routedSiteId } }
    })) as { status: number }
    assert.equal(result.status, 400, `expected 400 for unsafe invitation_id ${badId}`)
  }
  assert.equal(rpcCalled, false, "unsafe invitation IDs must not reach Deepwell")

  // InvalidSessionToken and RateLimited in admin invitations must map to 401 and 429.
  for (const testCase of [
    { code: DEEPWELL_SESSION_INVALID, expectedStatus: 401 },
    { code: DEEPWELL_RATE_LIMITED, expectedStatus: 429 }
  ]) {
    client.request = async () => {
      throw rpcError(testCase.code, "rpc failure")
    }
    const form = new FormData()
    form.set("email", "invitee@example.test")
    const result = (await adminInvitationsActions.create({
      request: new Request("https://wikijump.test/-/admin/invitations?/create", {
        method: "POST",
        headers: siteHeaders,
        body: form
      }),
      cookies: { get: () => sessionToken },
      locals: { requestContext: { sessionToken, siteId: routedSiteId } }
    })) as { status: number }
    assert.equal(result.status, testCase.expectedStatus)
  }
})
