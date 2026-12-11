import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"
import {
  compatibilityPrivateMessageDestination,
  parseCompatibilityMessageRecipientId,
  parseCompatibilityMessageRecipientUsername,
  parseCompatibilityNewMessageHash,
  parseCompatibilityNewMessagePrefill,
  parseCompatibilityNewMessageTarget,
  privateMessageComposeByUsernamePath
} from "../src/lib/wikidot/private-message-destination.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const parentData = {
  locales: ["en"],
  license_name: "CC BY-SA 4.0",
  license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
  user_session: null
}
const authenticatedParentData = {
  ...parentData,
  user_session: {
    user: {
      user_id: 41,
      name: "Sender Fixture",
      slug: "sender-fixture",
      locales: ["en"]
    }
  }
}
const locals = {
  requestContext: { sessionToken: "message-session", siteId: 17 }
}

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let accountRoute: SsrModuleExport
let recipientRoute: SsrModuleExport
let composeByUsernameRoute: SsrModuleExport
let render: typeof import("svelte/server").render
let accountPage: SsrModuleExport
let composeByUsernamePage: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  accountRoute = await vite.ssrLoadModule(
    "/src/routes/(app)/account/messages/+page.server.ts"
  )
  recipientRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/compose/recipient/+server.ts"
  )
  composeByUsernameRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/compose/to/[username]/+page.server.ts"
  )
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ default: accountPage } = await vite.ssrLoadModule(
    "/src/routes/(app)/account/messages/+page.svelte"
  ))
  ;({ default: composeByUsernamePage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/compose/to/[username]/+page.svelte"
  ))
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const translations = (params: SsrModuleExport) =>
  Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))

const endpointEvent = (userId: string, eventLocals: SsrModuleExport = locals) => ({
  url: new URL(`https://wikijump.test/-/messages/compose/recipient?userId=${userId}`),
  locals: eventLocals
})

test("compatibility private-message destinations use the server path plus numeric fragment route", () => {
  assert.equal(
    compatibilityPrivateMessageDestination(987658),
    "/account/messages#/new/987658"
  )
  assert.equal(parseCompatibilityNewMessageHash("#/new/987658"), 987658)
  assert.equal(parseCompatibilityMessageRecipientId("2147483647"), 2_147_483_647)

  for (const invalid of [
    "",
    "0",
    "042",
    "-1",
    "1.5",
    "not-a-user",
    "999999999999999999999999"
  ]) {
    assert.equal(parseCompatibilityMessageRecipientId(invalid), null, invalid)
  }
  for (const invalidHash of ["", "#/new", "#/inbox", "#/new/0", "#/new/042", "/new/42"]) {
    assert.equal(parseCompatibilityNewMessageHash(invalidHash), null, invalidHash)
  }
})

test("compatibility private-message destinations support optional subject and body prefill", () => {
  const destination = compatibilityPrivateMessageDestination(987658, {
    subject: "Welcome aboard",
    body: "Hello there!\nSee [[*user alice]]."
  })
  assert.equal(
    destination,
    "/account/messages#/new/987658?subject=Welcome+aboard&body=Hello+there%21%0ASee+%5B%5B*user+alice%5D%5D."
  )

  const hash = destination.slice("/account/messages".length)
  assert.equal(parseCompatibilityNewMessageHash(hash), 987658)
  assert.deepEqual(parseCompatibilityNewMessagePrefill(hash), {
    recipientId: 987658,
    subject: "Welcome aboard",
    body: "Hello there!\nSee [[*user alice]]."
  })
  assert.deepEqual(
    parseCompatibilityNewMessagePrefill(
      "#/new/987658",
      "?subject=From+Query&wikitext=Body+text"
    ),
    {
      recipientId: 987658,
      subject: "From Query",
      body: "Body text"
    }
  )
})

test("the compatibility account document is available to anonymous viewers without a server redirect", async () => {
  client.request = async (method, params) => {
    if (method === "translate") return translations(params)
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await accountRoute.load({ parent: async () => parentData })
  assert.equal(data.user_session, null)
  assert.equal(
    data.internationalization["private-messages.compose"],
    "private-messages.compose"
  )

  const body = render(accountPage, { props: { data, form: null } }).body
  assert.match(
    body,
    /To access account preferences and settings you should have a valid Wikidot\s+account\./u
  )
  assert.match(body, /data-action="account-messages-sign-in"/u)
  assert.match(body, /href="\/-\/login"/u)
})

test("the authenticated compatibility document leaves fragment resolution to the client", async () => {
  client.request = async (method, params) => {
    if (method === "translate") return translations(params)
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await accountRoute.load({ parent: async () => authenticatedParentData })
  assert.equal(typeof data.composeKey, "string")
  assert.notEqual(data.composeKey.length, 0)
  const body = render(accountPage, { props: { data, form: null } }).body
  assert.match(body, /private-messages\.compose/u)
  assert.equal(body.includes("private-message-recipients"), false)
})

test("the recipient endpoint resolves a numeric compatibility recipient through user lookup", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "user_get") {
      assert.equal(params.user, 987658)
      return {
        user_id: 987658,
        user_type: "regular",
        name: "Profile Action Probe",
        slug: "profile-action-probe",
        deleted_at: null,
        is_deleted: false
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const response = await recipientRoute.GET(endpointEvent("987658"))
  assert.equal(response.status, 200)
  assert.deepEqual(await response.json(), { recipient: "profile-action-probe" })
  assert.equal(calls.length, 1)
  assert.equal(calls[0].context.sessionToken, "message-session")
})

test("the recipient endpoint rejects anonymous malformed missing sentinel and deleted recipients", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    if (method === "user_get") {
      if (params.user === 999999999) return null
      if (params.user === 9002) {
        return {
          user_id: 9002,
          user_type: "wikidot",
          is_deleted: true,
          name: "Deleted Imported",
          slug: "deleted-imported"
        }
      }
      if (params.user === 2_147_483_647) {
        return {
          user_id: 6_285_572,
          user_type: "regular",
          name: "2147483647",
          slug: "2147483647"
        }
      }
      return null
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const anonymous = await recipientRoute.GET(
    endpointEvent("987658", { requestContext: { siteId: 17 } })
  )
  assert.equal(anonymous.status, 401)

  for (const malformed of ["0", "042", "not-a-user"]) {
    const response = await recipientRoute.GET(endpointEvent(malformed))
    assert.equal(response.status, 400, malformed)
  }

  for (const missing of ["999999999", "2147483647", "2147483646", "9002"]) {
    const response = await recipientRoute.GET(endpointEvent(missing))
    assert.equal(response.status, 404, missing)
  }

  assert.equal(
    calls.some(
      ({ params }) => params.user === 2_147_483_647 || params.user === 2_147_483_646
    ),
    false,
    "sentinel inputs must fail before lookup so numeric usernames are not confused with IDs"
  )
  assert.equal(
    calls.some(({ params }) => params.user === 999999999),
    true
  )
  assert.equal(
    calls.some(({ params }) => params.user === 9002),
    true
  )
})

test("username private-message helpers parse username targets and build compose paths", () => {
  assert.equal(
    privateMessageComposeByUsernamePath("Dr. Clef"),
    "/-/messages/compose/to/Dr.%20Clef"
  )
  assert.equal(
    parseCompatibilityMessageRecipientUsername("alice-example"),
    "alice-example"
  )
  assert.equal(parseCompatibilityMessageRecipientUsername("Dr.%20Clef"), "Dr. Clef")
  assert.equal(parseCompatibilityMessageRecipientUsername(""), null)
  assert.equal(parseCompatibilityMessageRecipientUsername("bad/path"), null)

  assert.deepEqual(parseCompatibilityNewMessageTarget("#/new/987658"), {
    kind: "userId",
    userId: 987658
  })
  assert.deepEqual(parseCompatibilityNewMessageTarget("#/new/alice-example"), {
    kind: "username",
    username: "alice-example"
  })
  assert.equal(parseCompatibilityNewMessageTarget("#/new/0"), null)
})

test("the recipient endpoint and username compose route resolve a recipient by username", async () => {
  client.request = async (method, params) => {
    if (method === "translate") return translations(params)
    if (method === "user_get") {
      if (params.user === "alice-example" || params.user === "Alice Example") {
        return {
          user_id: 77,
          user_type: "regular",
          name: "Alice Example",
          slug: "alice-example",
          deleted_at: null,
          is_deleted: false
        }
      }
      return null
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const endpointRes = await recipientRoute.GET({
    url: new URL(
      "https://wikijump.test/-/messages/compose/recipient?username=Alice%20Example"
    ),
    locals
  })
  assert.equal(endpointRes.status, 200)
  assert.deepEqual(await endpointRes.json(), { recipient: "alice-example" })

  const foundData = await composeByUsernameRoute.load({
    parent: async () => authenticatedParentData,
    locals,
    params: { username: "Alice Example" }
  })
  assert.equal(foundData.compose?.recipient, "alice-example")
  assert.equal(foundData.missingRecipient, null)
  const foundBody = render(composeByUsernamePage, {
    props: { data: foundData, form: null }
  }).body
  assert.match(foundBody, /value="alice-example"/u)

  const missingData = await composeByUsernameRoute.load({
    parent: async () => authenticatedParentData,
    locals,
    params: { username: "ghost-user" }
  })
  assert.equal(missingData.compose, null)
  assert.equal(missingData.missingRecipient, "ghost-user")
  const missingBody = render(composeByUsernamePage, {
    props: { data: missingData, form: null }
  }).body
  assert.match(missingBody, /private-messages\.error-recipient-missing/u)
})
