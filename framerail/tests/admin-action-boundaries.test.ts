import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { DEEPWELL_PERMISSION_DENIED } from "../src/lib/server/deepwell/public-error.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const routedSiteId = 17
const sessionToken = "admin-boundaries-session"

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let discussionAction: SsrModuleExport
let forumEnabledAction: SsrModuleExport
let forumNestingAction: SsrModuleExport
let moderationReviewResolveAction: SsrModuleExport
let ratingAction: SsrModuleExport
let registrationPasscodeIssueAction: SsrModuleExport
let siteIconsAction: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  ;({
    discussionAction,
    forumEnabledAction,
    forumNestingAction,
    moderationReviewResolveAction,
    ratingAction,
    registrationPasscodeIssueAction,
    siteIconsAction
  } = await vite.ssrLoadModule("/src/lib/server/load/admin.ts"))
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const makeEvent = (action: string, fields: Record<string, string>) => {
  const data = new FormData()
  for (const [name, value] of Object.entries(fields)) {
    data.set(name, value)
  }

  return {
    request: new Request(`https://wikijump.test/--/admin?/${action}`, {
      method: "POST",
      body: data,
      headers: {
        "X-Wikijump-Site-Id": String(routedSiteId),
        "X-Wikijump-Site-Slug": "test"
      }
    }),
    cookies: { get: () => sessionToken },
    getClientAddress: () => "192.0.2.77"
  }
}

test("missing or empty expectedSettingsRevision is rejected with 400 instead of coercing to 0", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "session_get") return { user_id: 41 }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const missingResult = await forumEnabledAction(
    makeEvent("forumEnabled", { siteId: String(routedSiteId), forumEnabled: "on" })
  )
  assert.equal(missingResult.status, 400)

  const emptyResult = await forumEnabledAction(
    makeEvent("forumEnabled", {
      siteId: String(routedSiteId),
      expectedSettingsRevision: "   ",
      forumEnabled: "on"
    })
  )
  assert.equal(emptyResult.status, 400)
  assert.equal(
    calls.some((call) => (call as { method?: string }).method === "site_update"),
    false
  )
})

test("admin superforms actions map Deepwell permission errors to 403 instead of 500", async () => {
  client.request = async (method) => {
    if (method === "session_get") return { user_id: 41 }
    throw Object.assign(new Error("Permission denied."), {
      code: DEEPWELL_PERMISSION_DENIED
    })
  }

  const nestingRes = await forumNestingAction(
    makeEvent("forumNesting", {
      siteId: String(routedSiteId),
      expectedSettingsRevision: "4",
      maxNestLevel: "3"
    })
  )
  assert.equal(nestingRes.status, 403)

  const iconsRes = await siteIconsAction(
    makeEvent("siteIcons", {
      siteId: String(routedSiteId),
      expectedSettingsRevision: "4",
      faviconSource: ""
    })
  )
  assert.equal(iconsRes.status, 403)

  const discussionRes = await discussionAction(
    makeEvent("discussion", {
      siteId: String(routedSiteId),
      categoryId: "5",
      expectedSettingsRevision: "4",
      state: "enable"
    })
  )
  assert.equal(discussionRes.status, 403)

  const ratingRes = await ratingAction(
    makeEvent("rating", {
      siteId: String(routedSiteId),
      categoryId: "5",
      expectedSettingsRevision: "4",
      inherit: "false",
      enabled: "true",
      permission: "members",
      visibility: "visible",
      ratingType: "plus_minus"
    })
  )
  assert.equal(ratingRes.status, 403)
})

test("moderationReviewResolveAction rejects missing, zero, or negative reviewItemId with 400", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const missingRes = await moderationReviewResolveAction(
    makeEvent("moderationReviewResolve", { outcome: "no_action" })
  )
  assert.equal(missingRes.status, 400)

  const zeroRes = await moderationReviewResolveAction(
    makeEvent("moderationReviewResolve", { reviewItemId: "0", outcome: "no_action" })
  )
  assert.equal(zeroRes.status, 400)

  const negRes = await moderationReviewResolveAction(
    makeEvent("moderationReviewResolve", { reviewItemId: "-3", outcome: "no_action" })
  )
  assert.equal(negRes.status, 400)
  assert.deepEqual(calls, [])
})

test("registrationPasscodeIssueAction rejects invalid maxUses instead of issuing an unlimited passcode", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const typoRes = await registrationPasscodeIssueAction(
    makeEvent("registrationPasscodeIssue", { label: "Wave", maxUses: "1o" })
  )
  assert.equal(typoRes.status, 400)

  const zeroRes = await registrationPasscodeIssueAction(
    makeEvent("registrationPasscodeIssue", { label: "Wave", maxUses: "0" })
  )
  assert.equal(zeroRes.status, 400)

  const negRes = await registrationPasscodeIssueAction(
    makeEvent("registrationPasscodeIssue", { label: "Wave", maxUses: "-5" })
  )
  assert.equal(negRes.status, 400)

  const floatRes = await registrationPasscodeIssueAction(
    makeEvent("registrationPasscodeIssue", { label: "Wave", maxUses: "2.5" })
  )
  assert.equal(floatRes.status, 400)
  assert.deepEqual(calls, [])
})
