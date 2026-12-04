import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const parentData = {
  locales: ["en"],
  license_name: "CC BY-SA 4.0",
  license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
  user_session: {
    user: {
      user_id: 41,
      name: "Sender Fixture",
      slug: "sender-fixture",
      locales: ["en"]
    }
  }
}

let previousWorkingDirectory: any
let vite: any
let client: any
let originalClientRequest: any
let inboxRoute: any
let recordRoute: any
let composeRoute: any
let draftRoute: any

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request
  inboxRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/+page.server.ts"
  )
  recordRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/[recordId]/+page.server.ts"
  )
  composeRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/compose/+page.server.ts"
  )
  draftRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/drafts/[draftId]/+page.server.ts"
  )
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const locals = {
  requestContext: { sessionToken: "message-session", siteId: 17 }
}

const actionEvent = (fields: Record<string, string>) => ({
  request: new Request("https://wikijump.test/-/messages/compose?/send", {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams(fields).toString()
  }),
  cookies: {
    get: (name: string) => (name === "wikijump_token" ? "message-session" : undefined)
  },
  getClientAddress: () => "192.0.2.80",
  locals
})

test("private message inbox requires authentication and loads only through the session context", async () => {
  client.request = async (method: string) => {
    if (method === "translate") return {}
    throw new Error(`Unexpected Deepwell method ${method}`)
  }
  await assert.rejects(
    inboxRoute.load({
      parent: async () => ({ ...parentData, user_session: null }),
      locals
    }),
    (error: any) => error?.status === 303 && error?.location === "/-/login"
  )

  const calls: any[] = []
  client.request = async (method: string, params: any, context: any) => {
    calls.push({ method, params, context })
    if (method === "translate") return { inbox: "Inbox" }
    if (method === "message_inbox_list") {
      return {
        messages: [],
        total: 0,
        offset: 0,
        limit: 100
      }
    }
    if (method === "site_block_list") return { blocks: [] }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }
  const data = await inboxRoute.load({ parent: async () => parentData, locals })
  assert.equal(data.folder, "inbox")
  assert.equal(data.list.total, 0)
  const inboxCall = calls.find(({ method }) => method === "message_inbox_list")
  assert.equal(inboxCall.context.sessionToken, "message-session")
})

test("a message record that the service rejects is rendered as unavailable", async () => {
  client.request = async (method: string) => {
    if (method === "translate") return {}
    if (method === "message_get") {
      const error: any = new Error("message record is unavailable")
      error.code = 12000
      throw error
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await recordRoute.load({
    parent: async () => parentData,
    locals,
    params: { recordId: "foreign-record" }
  })
  assert.equal(data.message, null)
})

test("compose send resolves recipient names, creates a draft as the session user, and sends it", async () => {
  const calls: any[] = []
  client.request = async (method: string, params: any) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "user_get") {
      if (params.user === "Recipient Fixture") return null
      assert.equal(params.user, "recipient-fixture")
      return {
        user_id: 42,
        user_type: "regular",
        name: "Recipient Fixture",
        slug: "recipient-fixture"
      }
    }
    if (method === "message_draft_create") {
      return {
        external_id: "draft-fixture",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      return {
        external_id: "record-fixture",
        sender_id: 41,
        subject: "Hello"
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    composeRoute.actions.send(
      actionEvent({
        recipients: "Recipient Fixture",
        subject: "Hello",
        wikitext: "A private message",
        replyTo: "",
        locale: "en",
        draftId: ""
      })
    ),
    (error: any) =>
      error?.status === 303 && error?.location === "/-/messages/record-fixture"
  )

  const create = calls.find(({ method }) => method === "message_draft_create")
  assert.equal(create.params.user_id, 41)
  assert.deepEqual(create.params.recipients, [42])
  assert.equal(create.params.reply_to, null)
  const send = calls.find(({ method }) => method === "message_draft_send")
  assert.deepEqual(send.params, {
    message_draft_id: "draft-fixture",
    ip_address: "192.0.2.80"
  })
})

test("compose rejects an imported Wikidot identity before creating a draft", async () => {
  const calls: any[] = []
  client.request = async (method: string, params: any) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "user_get") {
      return {
        user_id: 9001,
        user_type: "wikidot",
        name: "Imported Fixture",
        slug: "imported-fixture"
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await composeRoute.actions.send(
    actionEvent({
      recipients: "Imported Fixture",
      subject: "Hello",
      wikitext: "A private message",
      replyTo: "",
      locale: "en",
      draftId: ""
    })
  )
  assert.equal(result.status, 400)
  assert.equal(result.data.errorKey, "private-messages.error-recipient-imported")
  assert.equal(
    calls.some(({ method }) => method === "message_draft_create"),
    false
  )
})

test("a foreign draft is unavailable by direct URL and direct action", async () => {
  client.request = async (method: string) => {
    if (method === "translate") return {}
    if (method === "message_draft_get") {
      const error: any = new Error("message draft is unavailable")
      error.code = 2015
      throw error
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await draftRoute.load({
    parent: async () => parentData,
    locals,
    params: { draftId: "foreign-draft" }
  })
  assert.equal(data.draft, null)

  const calls: any[] = []
  client.request = async (method: string, params: any) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 43, session_token: "message-session" }
    }
    if (method === "message_draft_delete") {
      const error: any = new Error("message draft is unavailable")
      error.code = 2015
      throw error
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await draftRoute.actions.delete(
    actionEvent({ draftId: "foreign-draft" })
  )
  assert.equal(result.status, 404)
  assert.equal(result.data.errorKey, "private-messages.missing")
  assert.equal(
    calls.some(({ method }) => method === "message_draft_send"),
    false
  )
})

test("saving an owned draft edits the existing draft before sending", async () => {
  const calls: any[] = []
  client.request = async (method: string, params: any) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "user_get") {
      return {
        user_id: 42,
        user_type: "regular",
        name: "Recipient Fixture",
        slug: "recipient-fixture"
      }
    }
    if (method === "message_draft_edit") {
      return {
        external_id: params.message_draft_id,
        user_id: 41,
        subject: params.subject,
        reply_to: null,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      return { external_id: "record-from-edit", sender_id: 41, subject: params.subject }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    draftRoute.actions.send(
      actionEvent({
        draftId: "owned-draft",
        recipients: "recipient-fixture",
        subject: "Edited",
        wikitext: "Edited body",
        locale: "en",
        replyTo: ""
      })
    ),
    (error: any) =>
      error?.status === 303 && error?.location === "/-/messages/record-from-edit"
  )

  assert.equal(
    calls.some(({ method }) => method === "message_draft_create"),
    false
  )
  const edit = calls.find(({ method }) => method === "message_draft_edit")
  assert.equal(edit.params.message_draft_id, "owned-draft")
  assert.deepEqual(edit.params.recipients, [42])
})
