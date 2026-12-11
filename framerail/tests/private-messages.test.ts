import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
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

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let inboxRoute: SsrModuleExport
let recordRoute: SsrModuleExport
let composeRoute: SsrModuleExport
let draftRoute: SsrModuleExport
let sentRoute: SsrModuleExport
let render: typeof import("svelte/server").render
let recordPage: SsrModuleExport
let messageListComponent: SsrModuleExport
let composeFormComponent: SsrModuleExport
let messagesModule: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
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
  sentRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/sent/+page.server.ts"
  )
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ default: recordPage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/[recordId]/+page.svelte"
  ))
  ;({ default: messageListComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/MessageList.svelte"
  ))
  ;({ default: composeFormComponent } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/ComposeForm.svelte"
  ))
  messagesModule = await vite.ssrLoadModule("/src/lib/server/load/messages.ts")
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
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === "/-/login"
  )

  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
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
  const data = await inboxRoute.load({
    parent: async () => parentData,
    locals,
    url: new URL("https://wikijump.test/-/messages")
  })
  assert.equal(data.folder, "inbox")
  assert.equal(data.list.total, 0)
  const inboxCall = calls.find(({ method }) => method === "message_inbox_list")
  assert.equal(inboxCall.context.sessionToken, "message-session")
})

test("a message record that the service rejects is rendered as unavailable", async () => {
  client.request = async (method: string) => {
    if (method === "translate") return {}
    if (method === "message_get") {
      const error: SsrModuleExport = new Error("message record is unavailable")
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
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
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
    (error: SsrModuleExport) =>
      error?.status === 303 && error?.location === "/-/messages/record-fixture"
  )

  const create = calls.find(({ method }) => method === "message_draft_create")
  assert.equal(create.params.user_id, 41)
  assert.deepEqual(create.params.recipients, [42])
  assert.equal(create.params.reply_to, null)
  const send = calls.find(({ method }) => method === "message_draft_send")
  assert.deepEqual(send.params, {
    message_draft_id: "draft-fixture",
    ip_address: "192.0.2.80",
    compose_key: null
  })
})

test("compose cancel is a plain navigation link whose target depends on draft state", () => {
  const renderForm = (draftId: string) =>
    render(composeFormComponent, {
      props: {
        data: {
          locales: ["en"],
          internationalization: {
            cancel: "Cancel",
            save: "Save",
            send: "Send",
            "private-messages.recipients": "Recipients",
            "private-messages.recipients-help": "Separate recipients with commas",
            "private-messages.subject": "Subject",
            "private-messages.body": "Body"
          }
        },
        form: null,
        draftId,
        composeKey: "compose-cancel-fixture",
        recipient: "recipient-fixture",
        subject: "Hello",
        wikitext: "A private message",
        replyTo: ""
      }
    }).body

  const newCompose = renderForm("")
  assert.match(
    newCompose,
    /<a class="private-message-cancel" href="\/-\/messages">\s*Cancel\s*<\/a>/u
  )
  assert.match(newCompose, /name="composeKey" value="compose-cancel-fixture"/u)
  assert.equal(newCompose.includes('formaction="?/cancel"'), false)
  assert.equal(newCompose.includes("onclick"), false)

  const existingDraft = renderForm("owned-draft")
  assert.match(
    existingDraft,
    /<a class="private-message-cancel" href="\/-\/messages\/drafts">\s*Cancel\s*<\/a>/u
  )
  assert.equal(existingDraft.includes('formaction="?/cancel"'), false)
  assert.equal(existingDraft.includes("onclick"), false)
})

test("save and send use post-redirect-get navigation after successful writes", async () => {
  client.request = async (method, params) => {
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
    if (method === "message_draft_create") {
      return {
        external_id: "draft-prg-fixture",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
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
      return {
        external_id: "record-prg-fixture",
        sender_id: 41,
        subject: "Hello"
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    composeRoute.actions.save(
      actionEvent({
        recipients: "recipient-fixture",
        subject: "Hello",
        wikitext: "A private message",
        replyTo: "",
        locale: "en",
        draftId: "",
        composeKey: "prg-save-compose-key"
      })
    ),
    (error: SsrModuleExport) =>
      error?.status === 303 && error?.location === "/-/messages/drafts/draft-prg-fixture"
  )

  await assert.rejects(
    draftRoute.actions.send(
      actionEvent({
        recipients: "recipient-fixture",
        subject: "Hello",
        wikitext: "A private message",
        replyTo: "",
        locale: "en",
        draftId: "draft-prg-fixture",
        composeKey: ""
      })
    ),
    (error: SsrModuleExport) =>
      error?.status === 303 && error?.location === "/-/messages/record-prg-fixture"
  )
})

test("repeated submits serialize send completion before a concurrent edit can lose", async () => {
  const draftId = "draft-double-submit-fixture"
  const recordId = "record-double-submit-fixture"
  const createCalls: SsrModuleExport[] = []
  const editCalls: SsrModuleExport[] = []
  const sendCalls: SsrModuleExport[] = []
  const deferred = () => {
    let resolve!: () => void
    const promise = new Promise<void>((resolvePromise) => {
      resolve = resolvePromise
    })
    return { promise, resolve }
  }
  const sendStarted = deferred()
  const releaseSend = deferred()
  const sendCommitted = deferred()
  let draftExists = false

  client.request = async (method, params) => {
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
    if (method === "message_draft_create") {
      createCalls.push(params)
      draftExists = true
      return {
        external_id: draftId,
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_edit") {
      editCalls.push(params)
      await sendCommitted.promise
      if (!draftExists) {
        const error = new Error("message draft is unavailable") as Error & {
          code: number
        }
        error.code = 2015
        throw error
      }
      return {
        external_id: params.message_draft_id,
        user_id: 41,
        subject: params.subject,
        reply_to: null,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      sendCalls.push(params)
      sendStarted.resolve()
      await releaseSend.promise
      draftExists = false
      sendCommitted.resolve()
      await new Promise((resolve) => setTimeout(resolve, 0))
      return { external_id: recordId, sender_id: 41, subject: params.subject }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const fields = {
    recipients: "recipient-fixture",
    subject: "Hello",
    wikitext: "A private message",
    replyTo: "",
    locale: "en",
    draftId: "",
    composeKey: "double-submit-compose-key"
  }
  const first = composeRoute.actions.send(actionEvent(fields))
  await sendStarted.promise
  const second = composeRoute.actions.send(actionEvent(fields))
  await new Promise((resolve) => setTimeout(resolve, 20))
  releaseSend.resolve()
  const outcomes = await Promise.allSettled([first, second])

  assert.equal(createCalls.length, 1)
  assert.equal(editCalls.length, 0)
  assert.equal(sendCalls.length, 1)
  assert.deepEqual(
    [...new Set(sendCalls.map(({ message_draft_id }) => message_draft_id))],
    [draftId]
  )
  for (const outcome of outcomes) {
    assert.equal(outcome.status, "rejected")
    if (outcome.status === "rejected") {
      assert.equal(outcome.reason?.status, 303)
      assert.equal(outcome.reason?.location, `/-/messages/${recordId}`)
    }
  }

  await assert.rejects(
    composeRoute.actions.send(actionEvent(fields)),
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === `/-/messages/${recordId}`
  )
  assert.equal(createCalls.length, 1)
  assert.equal(editCalls.length, 0)
  assert.equal(sendCalls.length, 1)
})

test("restart replay with the same compose key converges on the durable sent record", async () => {
  const draftId = "draft-restart-replay-fixture"
  const recordId = "record-restart-replay-fixture"
  const createCalls: SsrModuleExport[] = []
  const sendCalls: SsrModuleExport[] = []
  let sent = false

  client.request = async (method, params) => {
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
    if (method === "message_draft_create") {
      createCalls.push(params)
      if (sent) {
        const error = Object.assign(new Error("Message draft was already sent"), {
          code: 2030,
          data: { extra: [{ record_id: recordId }] }
        })
        throw error
      }
      return {
        external_id: draftId,
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      sendCalls.push(params)
      if (sent) {
        return { external_id: recordId, sender_id: 41, subject: params.subject }
      }
      sent = true
      return { external_id: recordId, sender_id: 41, subject: "Hello" }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const fields = {
    recipients: "recipient-fixture",
    subject: "Hello",
    wikitext: "A private message",
    replyTo: "",
    locale: "en",
    draftId: "",
    composeKey: "restart-replay-compose-key"
  }

  await assert.rejects(
    composeRoute.actions.send(actionEvent(fields)),
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === `/-/messages/${recordId}`
  )

  // Simulate Framerail process restart: in-memory compose session state is lost,
  // but Deepwell durable state (record already sent for this compose key) remains.
  messagesModule.resetComposeDraftSessionsForTest()

  await assert.rejects(
    composeRoute.actions.send(actionEvent(fields)),
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === `/-/messages/${recordId}`
  )

  assert.equal(sendCalls.length, 1)
  assert.equal(createCalls.length, 2)
  assert.equal(createCalls[0].compose_key, "restart-replay-compose-key")
  assert.equal(createCalls[1].compose_key, "restart-replay-compose-key")
})

test("compose send surfaces a blocked recipient as a deterministic permission error", async () => {
  client.request = async (method, params) => {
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
    if (method === "message_draft_create") {
      return {
        external_id: "draft-blocked-recipient",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      const error = new Error("cannot send because there is a block") as Error & {
        code: number
      }
      error.code = 6100
      throw error
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await composeRoute.actions.send(
    actionEvent({
      recipients: "recipient-fixture",
      subject: "Hello",
      wikitext: "A private message",
      replyTo: "",
      locale: "en",
      draftId: ""
    })
  )

  assert.equal(result.status, 403)
  assert.equal(result.data.errorKey, "private-messages.error-recipient-blocked")
  assert.equal(result.data.message, undefined)
  assert.equal(result.data.recipients, "recipient-fixture")
  assert.equal(result.data.subject, "Hello")
  assert.equal(result.data.wikitext, "A private message")
})

test("compose send surfaces message rate limiting as a deterministic 429 form error", async () => {
  client.request = async (method, params) => {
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
    if (method === "message_draft_create") {
      return {
        external_id: "draft-rate-limited",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      const error = new Error("direct message send rate limit reached") as Error & {
        code: number
      }
      error.code = 1203
      throw error
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await composeRoute.actions.send(
    actionEvent({
      recipients: "recipient-fixture",
      subject: "Hello",
      wikitext: "A private message",
      replyTo: "",
      locale: "en",
      draftId: "",
      composeKey: "rate-limited-compose-key"
    })
  )

  assert.equal(result.status, 429)
  assert.equal(result.data.errorKey, "private-messages.error-send-rate-limited")
  assert.equal(result.data.message, undefined)
  assert.equal(result.data.recipients, "recipient-fixture")
  assert.equal(result.data.subject, "Hello")
  assert.equal(result.data.wikitext, "A private message")
  assert.equal(result.data.draftId, "draft-rate-limited")
  assert.equal(result.data.composeKey, "rate-limited-compose-key")
})

test("compose prefill send reaches recipient inbox and sender sent state exactly once", async () => {
  const recordId = "record-roundtrip"
  const draftId = "draft-roundtrip"
  const sender = {
    user_id: 41,
    user_name: "Sender Fixture",
    user_slug: "sender-fixture"
  }
  const recipient = {
    user_id: 42,
    user_name: "Recipient Fixture",
    user_slug: "recipient-fixture"
  }
  const recipientParentData = {
    ...parentData,
    user_session: {
      user: {
        user_id: recipient.user_id,
        name: recipient.user_name,
        slug: recipient.user_slug,
        locales: ["en"]
      }
    }
  }
  const recipientLocals = {
    requestContext: { sessionToken: "recipient-message-session", siteId: 17 }
  }
  const sessionUsers: Record<string, number> = {
    "message-session": sender.user_id,
    "recipient-message-session": recipient.user_id
  }
  const drafts = new Map<string, JSONRPCParams>()
  const mailboxRows = new Map<string, JSONRPCParams>()

  client.request = async (method, params, context) => {
    const actorUserId = context?.sessionToken
      ? sessionUsers[context.sessionToken]
      : undefined
    if (method === "translate") {
      return Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))
    }
    if (method === "session_get") {
      const user_id = sessionUsers[params[0]]
      if (!user_id) throw new Error("Unknown session fixture")
      return { user_id, session_token: params[0] }
    }
    if (method === "user_get") {
      if (params.user === recipient.user_name || params.user === recipient.user_slug) {
        return {
          user_id: recipient.user_id,
          user_type: "regular",
          name: recipient.user_name,
          slug: recipient.user_slug
        }
      }
      return null
    }
    if (method === "message_draft_create") {
      drafts.set(draftId, params)
      return {
        external_id: draftId,
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      const draft = drafts.get(params.message_draft_id)
      if (!draft) throw new Error("Unknown message draft fixture")
      const recipientView = { ...recipient, recipient_type: "regular" }
      const baseMessage = {
        record_id: recordId,
        sender,
        recipients: [recipientView],
        subject: draft.subject,
        created_at: "2026-01-02T00:00:00Z",
        drafted_at: "2026-01-02T00:00:00Z",
        flag_read: false,
        flag_inbox: false,
        flag_outbox: false,
        flag_self: false,
        flag_trash: false,
        flag_star: false,
        tags: [],
        reply_to: draft.reply_to,
        forwarded_from: null
      }
      mailboxRows.set(`${recordId}:${recipient.user_id}`, {
        ...baseMessage,
        owner: recipient.user_id,
        flag_inbox: true
      })
      mailboxRows.set(`${recordId}:${sender.user_id}`, {
        ...baseMessage,
        owner: sender.user_id,
        flag_outbox: true
      })
      return {
        external_id: recordId,
        sender_id: sender.user_id,
        subject: draft.subject
      }
    }
    if (method === "message_inbox_list") {
      const messages = [...mailboxRows.values()].filter(
        (message) => message.owner === actorUserId && message.flag_inbox
      )
      return { messages, total: messages.length, offset: 0, limit: 100 }
    }
    if (method === "message_sent_list") {
      const messages = [...mailboxRows.values()].filter(
        (message) => message.owner === actorUserId && message.flag_outbox
      )
      return { messages, total: messages.length, offset: 0, limit: 100 }
    }
    if (method === "message_get") {
      const message = mailboxRows.get(`${params.record_id}:${actorUserId}`)
      if (!message) throw new Error("Unknown message record fixture")
      if (message.flag_inbox && !message.flag_read) {
        message.flag_read = true
      }
      return {
        ...message,
        body_html: `<p>Round-trip <strong>body</strong></p>`
      }
    }
    if (method === "site_block_list") return { blocks: [] }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const compose = await composeRoute.load({
    parent: async () => parentData,
    locals,
    url: new URL("https://wikijump.test/-/messages/compose?to=recipient-fixture")
  })
  assert.equal(compose.compose.recipient, "recipient-fixture")
  assert.equal(typeof compose.compose.composeKey, "string")
  assert.notEqual(compose.compose.composeKey.length, 0)

  await assert.rejects(
    composeRoute.actions.send(
      actionEvent({
        recipients: "recipient-fixture",
        subject: "Round trip",
        wikitext: "Round-trip **body**",
        replyTo: "",
        locale: "en",
        draftId: ""
      })
    ),
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === `/-/messages/${recordId}`
  )

  const inbox = await inboxRoute.load({
    parent: async () => recipientParentData,
    locals: recipientLocals,
    url: new URL("https://wikijump.test/-/messages")
  })
  const inboxCopies = inbox.list.messages.filter(
    (message: SsrModuleExport) => message.record_id === recordId
  )
  assert.equal(inboxCopies.length, 1)
  assert.equal(inbox.list.total, 1)
  assert.equal(inboxCopies[0].flag_inbox, true)
  assert.equal(inboxCopies[0].flag_read, false)
  assert.equal(inboxCopies[0].flag_outbox, false)

  const recipientRead = await recordRoute.load({
    parent: async () => recipientParentData,
    locals: recipientLocals,
    params: { recordId }
  })
  assert.equal(recipientRead.message.record_id, recordId)
  assert.equal(recipientRead.message.flag_inbox, true)
  assert.equal(recipientRead.message.flag_read, true)
  assert.equal(recipientRead.message.body_html, "<p>Round-trip <strong>body</strong></p>")

  const sent = await sentRoute.load({
    parent: async () => parentData,
    locals,
    url: new URL("https://wikijump.test/-/messages/sent")
  })
  const sentCopies = sent.list.messages.filter(
    (message: SsrModuleExport) => message.record_id === recordId
  )
  assert.equal(sentCopies.length, 1)
  assert.equal(sent.list.total, 1)
  assert.equal(sentCopies[0].flag_outbox, true)
  assert.equal(sentCopies[0].flag_inbox, false)
  assert.equal(sentCopies[0].sender.user_id, sender.user_id)
  assert.deepEqual(
    sentCopies[0].recipients.map(
      (recipientView: SsrModuleExport) => recipientView.user_id
    ),
    [recipient.user_id]
  )
})

test("the read surface renders server-supplied compiled body html instead of raw wikitext", async () => {
  const recordId = "record-compiled-boundary"
  const rawWikitext = `<script>alert("message-xss")</script><img src=x onerror=alert(2)>`
  const compiledBodyHtml =
    "<p>&lt;script&gt;alert(&quot;message-xss&quot;)&lt;/script&gt;&lt;img src=x onerror=alert(2)&gt;</p>"
  const message = {
    record_id: recordId,
    sender: {
      user_id: 41,
      user_name: "Sender Fixture",
      user_slug: "sender-fixture"
    },
    recipients: [
      {
        user_id: 42,
        user_name: "Recipient Fixture",
        user_slug: "recipient-fixture",
        recipient_type: "regular"
      }
    ],
    subject: "Compiled boundary",
    created_at: "2026-01-02T00:00:00Z",
    drafted_at: "2026-01-02T00:00:00Z",
    flag_read: false,
    flag_inbox: true,
    flag_outbox: false,
    flag_self: false,
    flag_trash: false,
    flag_star: false,
    tags: [],
    reply_to: null,
    forwarded_from: null,
    wikitext: rawWikitext,
    body_html: compiledBodyHtml
  }

  client.request = async (method, params) => {
    if (method === "translate") {
      return Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))
    }
    if (method === "message_get") {
      assert.equal(params.record_id, recordId)
      return message
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await recordRoute.load({
    parent: async () => parentData,
    locals,
    params: { recordId }
  })
  assert.equal(data.message.wikitext, rawWikitext)
  assert.equal(data.message.body_html, compiledBodyHtml)

  const body = render(recordPage, { props: { data } }).body
  assert.ok(body.includes(compiledBodyHtml), body)
  assert.match(body, /<article class="private-message-body">/u)
  assert.doesNotMatch(body, /<script\b/iu)
  assert.doesNotMatch(body, /<img\b[^>]*\bonerror=/iu)
  assert.equal(body.includes(rawWikitext), false)
})

test("compose accepts a non-deleted imported Wikidot identity as a recipient", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "user_get") {
      return {
        user_id: 9001,
        user_type: "wikidot",
        is_deleted: false,
        name: "Imported Fixture",
        slug: "imported-fixture"
      }
    }
    if (method === "message_draft_create") {
      return {
        external_id: "draft-imported-recipient",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      return {
        external_id: "record-imported-recipient",
        sender_id: 41,
        subject: "Hello"
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    composeRoute.actions.send(
      actionEvent({
        recipients: "imported-fixture",
        subject: "Hello",
        wikitext: "A private message",
        replyTo: "",
        locale: "en",
        draftId: ""
      })
    ),
    (error: SsrModuleExport) =>
      error?.status === 303 && error?.location === "/-/messages/record-imported-recipient"
  )

  const create = calls.find(({ method }) => method === "message_draft_create")
  assert.deepEqual(create.params.recipients, [9001])
})

test("compose recipient lookup fails closed for missing sentinel and deleted identities", async () => {
  const users: Record<string, JSONRPCParams> = {
    "deleted-user": {
      user_id: 2_147_483_647,
      user_type: "wikidot",
      is_deleted: false,
      name: "deleted user",
      slug: "deleted-user"
    },
    anonymous: {
      user_id: 2_147_483_646,
      user_type: "wikidot",
      is_deleted: false,
      name: "anonymous",
      slug: "anonymous"
    },
    "deleted-local": {
      user_id: 42,
      user_type: "regular",
      deleted_at: "2026-01-02T00:00:00Z",
      name: "Deleted Local",
      slug: "deleted-local"
    },
    "deleted-imported": {
      user_id: 9002,
      user_type: "wikidot",
      is_deleted: true,
      name: "Deleted Imported",
      slug: "deleted-imported"
    }
  }
  const inputs = [
    "missing-fixture",
    "deleted-user",
    "anonymous",
    "deleted-local",
    "deleted-imported"
  ]
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "user_get") {
      return users[params.user] ?? null
    }
    if (method === "message_draft_create") {
      return {
        external_id: "draft-should-not-exist",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  for (const recipient of inputs) {
    const draftCreatesBefore = calls.filter(
      ({ method }) => method === "message_draft_create"
    ).length
    const result = await composeRoute.actions.send(
      actionEvent({
        recipients: recipient,
        subject: "Hello",
        wikitext: "A private message",
        replyTo: "",
        locale: "en",
        draftId: ""
      })
    )
    assert.equal(result.status, 400, recipient)
    assert.equal(
      result.data.errorKey,
      "private-messages.error-recipient-missing",
      recipient
    )
    assert.equal(
      calls.filter(({ method }) => method === "message_draft_create").length,
      draftCreatesBefore,
      recipient
    )
  }
})

test("compose does not confuse a numeric username with a sentinel user identity", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "user_get") {
      assert.equal(params.user, "2147483647")
      return {
        user_id: 6_285_572,
        user_type: "regular",
        name: "2147483647",
        slug: "2147483647"
      }
    }
    if (method === "message_draft_create") {
      return {
        external_id: "draft-numeric-username",
        user_id: params.user_id,
        subject: params.subject,
        reply_to: params.reply_to,
        forwarded_from: null
      }
    }
    if (method === "message_draft_send") {
      return {
        external_id: "record-numeric-username",
        sender_id: 41,
        subject: "Hello"
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    composeRoute.actions.send(
      actionEvent({
        recipients: "2147483647",
        subject: "Hello",
        wikitext: "A private message",
        replyTo: "",
        locale: "en",
        draftId: ""
      })
    ),
    (error: SsrModuleExport) =>
      error?.status === 303 && error?.location === "/-/messages/record-numeric-username"
  )

  const create = calls.find(({ method }) => method === "message_draft_create")
  assert.deepEqual(create.params.recipients, [6_285_572])
})

test("a foreign draft is unavailable by direct URL and direct action", async () => {
  client.request = async (method: string) => {
    if (method === "translate") return {}
    if (method === "message_draft_get") {
      const error: SsrModuleExport = new Error("message draft is unavailable")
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

  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push({ method, params })
    if (method === "session_get") {
      return { user_id: 43, session_token: "message-session" }
    }
    if (method === "message_draft_delete") {
      const error: SsrModuleExport = new Error("message draft is unavailable")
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
  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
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
    (error: SsrModuleExport) =>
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

test("inbox mark-read and mark-unread actions call the matching per-record methods", async () => {
  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "session_get") {
      return { user_id: 41, session_token: "message-session" }
    }
    if (method === "message_mark_read" || method === "message_mark_unread") {
      return null
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    inboxRoute.actions.markRead(actionEvent({ recordId: "record-read-state" })),
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === "/-/messages"
  )
  await assert.rejects(
    inboxRoute.actions.markUnread(actionEvent({ recordId: "record-read-state" })),
    (error: { status?: number; location?: string }) =>
      error?.status === 303 && error?.location === "/-/messages"
  )

  const markRead = calls.find(({ method }) => method === "message_mark_read")
  const markUnread = calls.find(({ method }) => method === "message_mark_unread")
  assert.deepEqual(markRead.params, { record_id: "record-read-state" })
  assert.deepEqual(markUnread.params, { record_id: "record-read-state" })
  assert.equal(markRead.context.sessionToken, "message-session")
  assert.equal(markUnread.context.sessionToken, "message-session")
})

test("inbox rows expose per-record read-state controls and sent rows do not", async () => {
  const sender = {
    user_id: 41,
    user_name: "Sender Fixture",
    user_slug: "sender-fixture"
  }
  const recipient = {
    user_id: 42,
    user_name: "Recipient Fixture",
    user_slug: "recipient-fixture",
    recipient_type: "regular"
  }
  const baseMessage = {
    sender,
    recipients: [recipient],
    created_at: "2026-01-02T00:00:00Z",
    drafted_at: "2026-01-02T00:00:00Z",
    flag_trash: false,
    flag_star: false,
    tags: [],
    reply_to: null,
    forwarded_from: null
  }
  const messages = [
    {
      ...baseMessage,
      record_id: "inbox-unread",
      subject: "Unread inbox row",
      flag_read: false,
      flag_inbox: true,
      flag_outbox: false,
      flag_self: false
    },
    {
      ...baseMessage,
      record_id: "inbox-read",
      subject: "Read inbox row",
      flag_read: true,
      flag_inbox: true,
      flag_outbox: false,
      flag_self: false
    },
    {
      ...baseMessage,
      record_id: "sent-row",
      subject: "Sent row",
      flag_read: false,
      flag_inbox: false,
      flag_outbox: true,
      flag_self: false
    },
    {
      ...baseMessage,
      record_id: "self-sent-row",
      subject: "Self sent row",
      flag_read: false,
      flag_inbox: true,
      flag_outbox: true,
      flag_self: true
    }
  ]
  const body = render(messageListComponent, {
    props: {
      messages,
      emptyLabel: "",
      data: {
        internationalization: {
          "private-messages.read": "Read",
          "private-messages.unread": "Unread",
          "private-messages.mark-read": "Mark as read",
          "private-messages.mark-unread": "Mark as unread"
        }
      },
      pagination: { page: 1, perPage: 50, offset: 0 },
      total: messages.length,
      baseHref: "/-/messages",
      showReadState: true
    }
  }).body

  assert.equal((body.match(/action="\?\/markRead"/gu) ?? []).length, 2, body)
  assert.equal((body.match(/action="\?\/markUnread"/gu) ?? []).length, 1, body)
  assert.ok(body.includes('value="inbox-unread"'), body)
  assert.ok(body.includes('value="inbox-read"'), body)
  assert.ok(!body.includes('value="sent-row"'), body)

  const sentBody = render(messageListComponent, {
    props: {
      messages,
      emptyLabel: "",
      data: {
        internationalization: {
          "private-messages.read": "Read",
          "private-messages.unread": "Unread",
          "private-messages.mark-read": "Mark as read",
          "private-messages.mark-unread": "Mark as unread"
        }
      },
      pagination: { page: 1, perPage: 50, offset: 0 },
      total: messages.length,
      baseHref: "/-/messages/sent"
    }
  }).body
  assert.equal((sentBody.match(/action="\?\/markRead"/gu) ?? []).length, 0, sentBody)
  assert.equal((sentBody.match(/action="\?\/markUnread"/gu) ?? []).length, 0, sentBody)
  assert.ok(!sentBody.includes("private-message-unread"), sentBody)
})

test("compose route prefills recipient, subject, and body from URL query parameters", async () => {
  client.request = async (method: string) => {
    if (method === "translate") return {}
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await composeRoute.load({
    parent: async () => parentData,
    locals,
    url: new URL(
      "https://wikijump.test/-/messages/compose?to=alice&subject=Staff+Update&body=Line+1%0ALine+2"
    )
  })
  assert.equal(data.compose?.recipient, "alice")
  assert.equal(data.compose?.subject, "Staff Update")
  assert.equal(data.compose?.wikitext, "Line 1\nLine 2")

  const wikitextAliasData = await composeRoute.load({
    parent: async () => parentData,
    locals,
    url: new URL(
      "https://wikijump.test/-/messages/compose?to=bob&wikitext=Alt+body+param"
    )
  })
  assert.equal(wikitextAliasData.compose?.recipient, "bob")
  assert.equal(wikitextAliasData.compose?.subject, "")
  assert.equal(wikitextAliasData.compose?.wikitext, "Alt body param")
})
