import assert from "node:assert/strict"
import { createHash } from "node:crypto"
import { after, afterEach, beforeEach, describe, test } from "node:test"

import type { RequestEvent } from "@sveltejs/kit"
import type { JSONRPCParams } from "json-rpc-2.0"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type RequestHandler = (
  params: JSONRPCParams | undefined,
  context: unknown
) => unknown | Promise<unknown>

type RecordedCall = {
  method: string
  params: JSONRPCParams | undefined
  context: unknown
}

type ActionResult = {
  status?: number
  data?: Record<string, unknown>
}

const hooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const messagesLoad = await import("../src/lib/server/load/messages.ts")
const messageClient = await import("../src/lib/server/deepwell/message.ts")
const { clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts")

const originalClientRequest = client.request.bind(client)
let recordedCalls: RecordedCall[] = []

const installRpc = (handlers: Record<string, RequestHandler>) => {
  recordedCalls = []
  client.request = async (method, params, context) => {
    recordedCalls.push({ method, params, context })
    const handler = handlers[method]
    if (!handler) throw new Error(`Unexpected Deepwell method ${method}`)
    return await handler(params, context)
  }
}

const translateHandler: RequestHandler = (params) => {
  const messages =
    (params as unknown as { messages?: Record<string, unknown> } | undefined)?.messages ??
    {}
  return Object.fromEntries(Object.keys(messages).map((key) => [key, `t:${key}`]))
}

const rpcError = (message: string, code: number, data?: unknown) =>
  Object.assign(new Error(message), data === undefined ? { code } : { code, data })

const actionFailure = (value: unknown) => value as ActionResult

const assertRedirect = async (promise: Promise<unknown>, location: string) => {
  await assert.rejects(promise, (error: unknown) => {
    const candidate = error as { status?: number; location?: string }
    return candidate?.status === 303 && candidate?.location === location
  })
}

const requestRecord = (params: JSONRPCParams | undefined) =>
  params as unknown as Record<string, unknown>

const parentData = {
  locales: ["en"],
  site: { site_id: 17, slug: "scp-wiki", name: "SCP Wiki" },
  user_session: {
    user: {
      user_id: 41,
      name: "Sender Fixture",
      slug: "sender-fixture",
      locales: ["en"]
    }
  }
}

const makeParent =
  (overrides: Record<string, unknown> = {}) =>
  async () =>
    ({ ...parentData, ...overrides }) as never

const locals = {
  requestContext: { sessionToken: "message-session", siteId: 17 }
} as unknown as App.Locals

const actionEvent = (
  fields: Record<string, string>,
  options: {
    token?: string | null
    locals?: App.Locals
    ip?: string
    url?: string
  } = {}
): RequestEvent => {
  const body = new URLSearchParams()
  for (const [key, value] of Object.entries(fields)) body.set(key, value)
  const token = options.token === undefined ? "message-session" : options.token
  return {
    request: new Request(options.url ?? "https://wikijump.test/-/messages", {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: body.toString()
    }),
    cookies: {
      get: (name: string) =>
        name === "wikijump_token" ? (token ?? undefined) : undefined
    },
    getClientAddress: () => options.ip ?? "192.0.2.80",
    locals: options.locals ?? locals
  } as unknown as RequestEvent
}

const validFields = (overrides: Record<string, string> = {}) => ({
  recipients: "recipient-fixture",
  subject: "Subject",
  wikitext: "Body",
  replyTo: "",
  locale: "en",
  draftId: "",
  composeKey: "",
  ...overrides
})

const sampleMessage = {
  record_id: "rec-1",
  sender: { user_id: 42, user_name: "Alice", user_slug: "alice" },
  recipients: [
    {
      user_id: 41,
      user_name: "Fixture User",
      user_slug: "fixture-user",
      recipient_type: "regular"
    }
  ],
  subject: "Hello",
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
  forwarded_from: null
}

const sampleDraft = {
  external_id: "draft-1",
  user_id: 41,
  subject: "Subject",
  reply_to: null,
  forwarded_from: null
}

describe("framerail private message loaders and Deepwell message client", () => {
  beforeEach(() => {
    recordedCalls = []
    clearTranslationCache()
    messagesLoad.resetComposeDraftSessionsForTest()
  })

  afterEach(() => {
    client.request = originalClientRequest
    clearTranslationCache()
    messagesLoad.resetComposeDraftSessionsForTest()
  })

  after(() => {
    hooks.deregister()
  })

  describe("Deepwell message client adapters", () => {
    test("forwards list, record, read-state, notification, delete, and lookup RPCs", async () => {
      const responses: Record<string, unknown> = {
        message_inbox_list: { messages: [], total: 0, offset: 0, limit: 50 },
        message_sent_list: { messages: [], total: 0, offset: 0, limit: 50 },
        message_draft_list: { drafts: [], total: 0, offset: 0, limit: 50 },
        message_get: { ...sampleMessage, body_html: "<p>Hello</p>" },
        message_draft_get: {
          message_draft_id: "draft-1",
          created_at: "2026-01-01T00:00:00Z",
          updated_at: null,
          recipients: [],
          subject: "Draft",
          wikitext: "Body",
          reply_to: null,
          forwarded_from: null
        },
        message_mark_read: null,
        message_mark_unread: null,
        message_notification_summary: {
          unread_count: 2,
          recent_unread: []
        },
        message_draft_delete: null,
        message_recipient_resolve: {
          user_id: 42,
          name: "Alice",
          slug: "alice",
          resolved_via_previous_name: false
        }
      }
      installRpc(
        Object.fromEntries(
          Object.entries(responses).map(([method, response]) => [
            method,
            async () => response
          ])
        )
      )
      const context = locals.requestContext
      const parameters = { offset: 25, limit: 100 }

      assert.strictEqual(
        await messageClient.messageInboxList(context, parameters),
        responses.message_inbox_list
      )
      assert.strictEqual(
        await messageClient.messageSentList(context, parameters),
        responses.message_sent_list
      )
      assert.strictEqual(
        await messageClient.messageDraftList(context, parameters),
        responses.message_draft_list
      )
      assert.strictEqual(
        await messageClient.messageGet("rec-1", context),
        responses.message_get
      )
      assert.strictEqual(
        await messageClient.messageDraftGet("draft-1", context),
        responses.message_draft_get
      )
      assert.equal(await messageClient.messageMarkRead("rec-1", context), null)
      assert.equal(await messageClient.messageMarkUnread("rec-1", context), null)
      assert.strictEqual(
        await messageClient.messageNotificationSummary(context),
        responses.message_notification_summary
      )
      assert.strictEqual(
        await messageClient.messageNotificationSummary(context, 7),
        responses.message_notification_summary
      )
      assert.equal(await messageClient.messageDraftDelete("draft-1", context), null)
      assert.strictEqual(
        await messageClient.messageRecipientResolve("Alice", context),
        responses.message_recipient_resolve
      )

      assert.deepEqual(recordedCalls, [
        { method: "message_inbox_list", params: parameters, context },
        { method: "message_sent_list", params: parameters, context },
        { method: "message_draft_list", params: parameters, context },
        { method: "message_get", params: { record_id: "rec-1" }, context },
        {
          method: "message_draft_get",
          params: { message_draft_id: "draft-1" },
          context
        },
        { method: "message_mark_read", params: { record_id: "rec-1" }, context },
        {
          method: "message_mark_unread",
          params: { record_id: "rec-1" },
          context
        },
        { method: "message_notification_summary", params: {}, context },
        { method: "message_notification_summary", params: { limit: 7 }, context },
        {
          method: "message_draft_delete",
          params: { message_draft_id: "draft-1" },
          context
        },
        { method: "message_recipient_resolve", params: { username: "Alice" }, context }
      ])
    })

    test("forwards draft create, edit, and send payloads with optional fields normalized", async () => {
      const responses: Record<string, unknown> = {
        message_draft_create: sampleDraft,
        message_draft_edit: sampleDraft,
        message_draft_send: {
          external_id: "record-1",
          sender_id: 41,
          subject: "Subject",
          content_flags: []
        }
      }
      installRpc(
        Object.fromEntries(
          Object.entries(responses).map(([method, response]) => [
            method,
            async () => response
          ])
        )
      )
      const context = locals.requestContext

      assert.strictEqual(
        await messageClient.messageDraftCreate(
          {
            userId: 41,
            recipients: [42, 43],
            locale: "ja",
            subject: "Subject",
            wikitext: "Body",
            replyTo: "rec-reply",
            composeKey: "compose-key"
          },
          context
        ),
        responses.message_draft_create
      )
      assert.strictEqual(
        await messageClient.messageDraftCreate(
          {
            userId: 41,
            recipients: [42],
            locale: "en",
            subject: "Subject",
            wikitext: "Body"
          },
          context
        ),
        responses.message_draft_create
      )
      assert.strictEqual(
        await messageClient.messageDraftEdit(
          {
            draftId: "draft-1",
            recipients: [42],
            locale: "en",
            subject: "Edited",
            wikitext: "Edited body"
          },
          context
        ),
        responses.message_draft_edit
      )
      assert.strictEqual(
        await messageClient.messageDraftSend(
          "draft-1",
          "192.0.2.80",
          context,
          "compose-key"
        ),
        responses.message_draft_send
      )
      assert.strictEqual(
        await messageClient.messageDraftSend("draft-1", "192.0.2.81", context, null),
        responses.message_draft_send
      )
      assert.strictEqual(
        await messageClient.messageDraftSend("draft-1", "192.0.2.82", context),
        responses.message_draft_send
      )

      assert.deepEqual(recordedCalls, [
        {
          method: "message_draft_create",
          params: {
            user_id: 41,
            recipients: [42, 43],
            carbon_copy: [],
            blind_carbon_copy: [],
            locale: "ja",
            subject: "Subject",
            wikitext: "Body",
            reply_to: "rec-reply",
            forwarded_from: null,
            compose_key: "compose-key"
          },
          context
        },
        {
          method: "message_draft_create",
          params: {
            user_id: 41,
            recipients: [42],
            carbon_copy: [],
            blind_carbon_copy: [],
            locale: "en",
            subject: "Subject",
            wikitext: "Body",
            reply_to: null,
            forwarded_from: null,
            compose_key: null
          },
          context
        },
        {
          method: "message_draft_edit",
          params: {
            message_draft_id: "draft-1",
            recipients: [42],
            carbon_copy: [],
            blind_carbon_copy: [],
            locale: "en",
            subject: "Edited",
            wikitext: "Edited body"
          },
          context
        },
        {
          method: "message_draft_send",
          params: {
            message_draft_id: "draft-1",
            ip_address: "192.0.2.80",
            compose_key: "compose-key"
          },
          context
        },
        {
          method: "message_draft_send",
          params: {
            message_draft_id: "draft-1",
            ip_address: "192.0.2.81",
            compose_key: null
          },
          context
        },
        {
          method: "message_draft_send",
          params: {
            message_draft_id: "draft-1",
            ip_address: "192.0.2.82",
            compose_key: null
          },
          context
        }
      ])
    })
  })

  describe("private message loaders", () => {
    test("requires an authenticated parent session and redirects without one", async () => {
      installRpc({})
      for (const userSession of [
        null,
        undefined,
        { user: {} },
        { user: { user_id: 0 } }
      ]) {
        await assertRedirect(
          messagesLoad.loadPrivateMessageBase(
            makeParent({ user_session: userSession }),
            locals
          ),
          "/-/login"
        )
      }
      assert.equal(recordedCalls.length, 0)
    })

    test("loads the authenticated base context and translations", async () => {
      installRpc({
        translate: (params) => {
          const messages = requestRecord(params).messages as Record<string, unknown>
          return { ...Object.fromEntries(Object.keys(messages).map((key) => [key, key])) }
        }
      })
      const parent = makeParent({ locales: ["ja"] })
      const result = await messagesLoad.loadPrivateMessageBase(parent, locals)
      assert.equal(result.parentData.site.slug, "scp-wiki")
      assert.equal(result.context, locals.requestContext)
      assert.equal(result.internationalization.inbox, "inbox")
      assert.equal(
        result.internationalization["site-blocks.heading"],
        "site-blocks.heading"
      )
      assert.equal(recordedCalls.length, 1)
      assert.equal(recordedCalls[0].method, "translate")
      assert.deepEqual(requestRecord(recordedCalls[0].params).locales, ["ja"])
    })

    test("loadAccountMessages returns account session data without requiring authentication", async () => {
      installRpc({ translate: translateHandler })
      const unauthenticated = await messagesLoad.loadAccountMessages(
        makeParent({ user_session: null, locales: ["ja"] })
      )
      assert.equal(unauthenticated.user_session, null)
      assert.match(
        unauthenticated.composeKey,
        /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/u
      )
      assert.equal(unauthenticated.internationalization.messages, "t:messages")

      const authenticated = await messagesLoad.loadAccountMessages(
        makeParent({ locales: ["ja"] })
      )
      assert.deepEqual(authenticated.user_session, parentData.user_session)
      assert.notEqual(authenticated.composeKey, unauthenticated.composeKey)
    })

    test("loadMessageList loads inbox, sent, and drafts with pagination and inbox site blocks", async () => {
      const siteBlocks = {
        blocks: [
          {
            relation_id: 1,
            created_at: "2026-01-01T00:00:00Z",
            site: { site_id: 3, name: "Other", slug: "other" }
          }
        ]
      }
      installRpc({
        translate: (params) => ({
          ...(translateHandler(params, undefined) as Record<string, unknown>),
          inbox: "Inbox"
        }),
        message_inbox_list: (params) => ({
          messages: [sampleMessage],
          total: 1,
          offset: requestRecord(params).offset,
          limit: requestRecord(params).limit
        }),
        message_sent_list: (params) => ({
          messages: [sampleMessage],
          total: 1,
          offset: requestRecord(params).offset,
          limit: requestRecord(params).limit
        }),
        message_draft_list: (params) => ({
          drafts: [],
          total: 0,
          offset: requestRecord(params).offset,
          limit: requestRecord(params).limit
        }),
        site_block_list: () => siteBlocks
      })

      const url = new URL("https://wikijump.test/-/messages?page=3&perPage=100")
      const inbox = await messagesLoad.loadMessageList(makeParent(), locals, "inbox", url)
      assert.equal(inbox.folder, "inbox")
      assert.equal(inbox.pagination.page, 3)
      assert.equal(inbox.pagination.perPage, 100)
      assert.equal(inbox.pagination.offset, 200)
      assert.equal(inbox.list.total, 1)
      assert.deepEqual(inbox.siteBlocks, siteBlocks)
      assert.equal(inbox.internationalization.inbox, "Inbox")
      assert.deepEqual(
        recordedCalls.find((call) => call.method === "message_inbox_list")?.params,
        { offset: 200, limit: 100 }
      )
      assert.deepEqual(
        recordedCalls.find((call) => call.method === "site_block_list")?.params,
        {}
      )
      assert.equal(
        recordedCalls.find((call) => call.method === "site_block_list")?.context,
        locals.requestContext
      )

      recordedCalls = []
      const sent = await messagesLoad.loadMessageList(makeParent(), locals, "sent", url)
      assert.equal(sent.folder, "sent")
      assert.deepEqual(sent.siteBlocks, { blocks: [] })
      assert.equal(sent.list.total, 1)
      assert.deepEqual(
        recordedCalls.find((call) => call.method === "message_sent_list")?.params,
        { offset: 200, limit: 100 }
      )
      assert.equal(
        recordedCalls.some((call) => call.method === "site_block_list"),
        false
      )

      recordedCalls = []
      const drafts = await messagesLoad.loadMessageList(
        makeParent(),
        locals,
        "drafts",
        url
      )
      assert.equal(drafts.folder, "drafts")
      assert.deepEqual(drafts.siteBlocks, { blocks: [] })
      assert.equal(drafts.list.total, 0)
      assert.deepEqual(
        recordedCalls.find((call) => call.method === "message_draft_list")?.params,
        { offset: 200, limit: 100 }
      )
      assert.equal(
        recordedCalls.some((call) => call.method === "site_block_list"),
        false
      )
    })

    test("loadMessageRecord distinguishes present, deleted, and unavailable records", async () => {
      installRpc({
        translate: translateHandler,
        message_get: () => ({ ...sampleMessage, body_html: "<p>Hello</p>" })
      })
      const present = await messagesLoad.loadMessageRecord(makeParent(), locals, "rec-1")
      assert.equal(present.deleted, false)
      assert.equal(present.message?.record_id, "rec-1")
      assert.equal(present.internationalization.messages, "t:messages")
      assert.deepEqual(
        recordedCalls.find((call) => call.method === "message_get")?.params,
        {
          record_id: "rec-1"
        }
      )
      assert.equal(
        recordedCalls.find((call) => call.method === "message_get")?.context,
        locals.requestContext
      )

      installRpc({
        translate: translateHandler,
        message_get: () => {
          throw rpcError("deleted", 2033)
        }
      })
      const deleted = await messagesLoad.loadMessageRecord(
        makeParent(),
        locals,
        "rec-del"
      )
      assert.equal(deleted.message, null)
      assert.equal(deleted.deleted, true)

      installRpc({
        translate: translateHandler,
        message_get: () => {
          throw rpcError("unavailable", 2014)
        }
      })
      const unavailable = await messagesLoad.loadMessageRecord(
        makeParent(),
        locals,
        "rec-other"
      )
      assert.equal(unavailable.message, null)
      assert.equal(unavailable.deleted, false)
    })

    test("loadComposeMessage handles query prefill, wikitext alias, and missing reply original", async () => {
      installRpc({ translate: translateHandler })
      const plain = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose")
      )
      assert.equal(plain.compose?.recipient, "")
      assert.equal(plain.compose?.subject, "")
      assert.equal(plain.compose?.wikitext, "")
      assert.equal(plain.compose?.replyTo, null)
      assert.equal(plain.missingReplyTo, null)
      assert.match(
        plain.compose?.composeKey ?? "",
        /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/u
      )

      const prefilled = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL(
          "https://wikijump.test/-/messages/compose?to=alice&subject=Staff+Update&body=Line+1"
        )
      )
      assert.equal(prefilled.compose?.recipient, "alice")
      assert.equal(prefilled.compose?.subject, "Staff Update")
      assert.equal(prefilled.compose?.wikitext, "Line 1")

      const wikitextAlias = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?to=bob&wikitext=Alt+body+param")
      )
      assert.equal(wikitextAlias.compose?.recipient, "bob")
      assert.equal(wikitextAlias.compose?.subject, "")
      assert.equal(wikitextAlias.compose?.wikitext, "Alt body param")

      installRpc({
        translate: translateHandler,
        message_get: () => {
          throw new Error("missing original")
        }
      })
      const missingReply = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-missing")
      )
      assert.equal(missingReply.compose, null)
      assert.equal(missingReply.missingReplyTo, "rec-missing")
      assert.equal(missingReply.internationalization.messages, "t:messages")
    })

    test("loadComposeMessage derives reply recipient and subject from the original", async () => {
      const otherSender = {
        ...sampleMessage,
        body_html: "<p>Hello</p>",
        sender: { user_id: 42, user_name: "Alice", user_slug: "alice" },
        subject: "Hello"
      }
      installRpc({
        translate: translateHandler,
        message_get: () => otherSender
      })
      const reply = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-1")
      )
      assert.equal(reply.compose?.recipient, "alice")
      assert.equal(reply.compose?.subject, "Re: Hello")
      assert.equal(reply.compose?.wikitext, "")
      assert.equal(reply.compose?.replyTo, "rec-1")

      const selfReplyOriginal = {
        ...sampleMessage,
        body_html: "<p>Hello</p>",
        sender: { user_id: 41, user_name: "Fixture User", user_slug: "fixture-user" },
        recipients: [
          {
            user_id: 3,
            user_name: "No Slug",
            user_slug: null,
            recipient_type: "regular"
          },
          {
            user_id: 4,
            user_name: "CC User",
            user_slug: "cc-user",
            recipient_type: "cc"
          },
          {
            user_id: 5,
            user_name: "Bob",
            user_slug: "bob",
            recipient_type: "regular"
          }
        ],
        subject: "Re: Existing"
      }
      installRpc({
        translate: translateHandler,
        message_get: () => selfReplyOriginal
      })
      const selfReply = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-1")
      )
      assert.equal(selfReply.compose?.recipient, "bob")
      assert.equal(selfReply.compose?.subject, "Re: Existing")

      const customSubject = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-1&subject=Custom")
      )
      assert.equal(customSubject.compose?.subject, "Custom")

      const noSlugOriginal = {
        ...sampleMessage,
        body_html: "<p>Hello</p>",
        sender: { user_id: 42, user_name: "Alice", user_slug: null },
        recipients: [
          {
            user_id: 4,
            user_name: "CC User",
            user_slug: "cc-user",
            recipient_type: "bcc"
          },
          { user_id: 5, user_name: "Bob", user_slug: "bob", recipient_type: "regular" }
        ],
        subject: "Fresh"
      }
      installRpc({
        translate: translateHandler,
        message_get: () => noSlugOriginal
      })
      const noSlugReply = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-2")
      )
      assert.equal(noSlugReply.compose?.recipient, "bob")
      assert.equal(noSlugReply.compose?.subject, "Re: Fresh")

      const fallbackOriginal = {
        ...sampleMessage,
        body_html: "<p>Hello</p>",
        sender: { user_id: 41, user_name: "Fixture User", user_slug: "fixture-user" },
        recipients: [
          { user_id: 4, user_name: "CC User", user_slug: "cc-user", recipient_type: "cc" }
        ],
        subject: "Fresh"
      }
      installRpc({
        translate: translateHandler,
        message_get: () => fallbackOriginal
      })
      const fallbackReply = await messagesLoad.loadComposeMessage(
        makeParent(),
        locals,
        new URL(
          "https://wikijump.test/-/messages/compose?replyTo=rec-3&to=frank&subject=Custom"
        )
      )
      assert.equal(fallbackReply.compose?.recipient, "frank")
      assert.equal(fallbackReply.compose?.subject, "Custom")
    })

    test("loadMessageDraft returns the draft or null when unavailable", async () => {
      const draftView = {
        message_draft_id: "draft-1",
        created_at: "2026-01-01T00:00:00Z",
        updated_at: null,
        recipients: [],
        subject: "Draft",
        wikitext: "Body",
        reply_to: null,
        forwarded_from: null
      }
      installRpc({
        translate: translateHandler,
        message_draft_get: () => draftView
      })
      const present = await messagesLoad.loadMessageDraft(makeParent(), locals, "draft-1")
      assert.equal(present.draft?.message_draft_id, "draft-1")
      assert.equal(present.internationalization.messages, "t:messages")
      assert.equal(
        recordedCalls.find((call) => call.method === "message_draft_get")?.context,
        locals.requestContext
      )

      installRpc({
        translate: translateHandler,
        message_draft_get: () => {
          throw rpcError("missing", 2015)
        }
      })
      const missing = await messagesLoad.loadMessageDraft(makeParent(), locals, "missing")
      assert.equal(missing.draft, null)
    })

    test("loadComposeMessageByUsername resolves slug, name fallback, and missing recipients", async () => {
      installRpc({
        translate: translateHandler,
        user_get: (params) => {
          const user = requestRecord(params).user
          if (user === "slug-user") {
            return {
              user_id: 42,
              user_type: "regular",
              name: "Slug User",
              slug: "slug-user",
              deleted_at: null,
              is_deleted: false
            }
          }
          if (user === "name user") {
            return {
              user_id: 43,
              user_type: "regular",
              name: "Name User",
              slug: null,
              deleted_at: null,
              is_deleted: false
            }
          }
          if (user === "nameless-user") {
            return {
              user_id: 44,
              user_type: "regular",
              name: null,
              slug: null,
              deleted_at: null,
              is_deleted: false
            }
          }
          if (user === "normalize me" || user === "normalize-me") {
            return {
              user_id: 45,
              user_type: "regular",
              name: "Normalize Me",
              slug: "normalize-me",
              deleted_at: null,
              is_deleted: false
            }
          }
          return null
        }
      })

      const bySlug = await messagesLoad.loadComposeMessageByUsername(
        makeParent(),
        locals,
        "slug-user"
      )
      assert.equal(bySlug.compose?.recipient, "slug-user")
      assert.equal(bySlug.compose?.subject, "")
      assert.equal(bySlug.compose?.wikitext, "")
      assert.equal(bySlug.compose?.replyTo, null)
      assert.equal(bySlug.missingRecipient, null)
      assert.equal(bySlug.internationalization.messages, "t:messages")

      const byName = await messagesLoad.loadComposeMessageByUsername(
        makeParent(),
        locals,
        "name user"
      )
      assert.equal(byName.compose?.recipient, "Name User")

      const nameless = await messagesLoad.loadComposeMessageByUsername(
        makeParent(),
        locals,
        "nameless-user"
      )
      assert.equal(nameless.compose, null)
      assert.equal(nameless.missingRecipient, "nameless-user")

      const missing = await messagesLoad.loadComposeMessageByUsername(
        makeParent(),
        locals,
        "ghost"
      )
      assert.equal(missing.compose, null)
      assert.equal(missing.missingRecipient, "ghost")

      const normalized = await messagesLoad.loadComposeMessageByUsername(
        makeParent(),
        locals,
        "normalize___me"
      )
      assert.equal(normalized.compose?.recipient, "normalize-me")

      await assertRedirect(
        messagesLoad.loadComposeMessageByUsername(
          makeParent({ user_session: null }),
          locals,
          "slug-user"
        ),
        "/-/login"
      )
    })
  })

  describe("recipient resolution", () => {
    test("resolvePrivateMessageRecipientById rejects unsafe ids without RPC calls", async () => {
      installRpc({
        user_get: () => {
          throw new Error("user_get must not be called for invalid ids")
        }
      })
      for (const recipientId of [
        Number.NaN,
        Number.POSITIVE_INFINITY,
        1.5,
        Number.MAX_SAFE_INTEGER + 1,
        0,
        -1,
        2_147_483_647,
        2_147_483_646
      ]) {
        assert.equal(
          await messagesLoad.resolvePrivateMessageRecipientById(recipientId, locals),
          null,
          String(recipientId)
        )
      }
      assert.equal(recordedCalls.length, 0)
    })

    test("resolvePrivateMessageRecipientById returns only available safe users", async () => {
      const validUser = {
        user_id: 42,
        user_type: "regular",
        name: "Alice",
        slug: "alice",
        deleted_at: null,
        is_deleted: false
      }
      const minimalUser = {
        user_id: 46,
        user_type: "regular",
        name: "Minimal",
        slug: "minimal"
      }
      installRpc({
        user_get: (params) => {
          const user = requestRecord(params).user
          if (user === 42) return validUser
          if (user === 43) {
            return { ...validUser, user_id: 43, deleted_at: "2026-01-01T00:00:00Z" }
          }
          if (user === 44) return { ...validUser, user_id: 44, is_deleted: true }
          if (user === 45) return { ...validUser, user_id: 2_147_483_647 }
          if (user === 46) return minimalUser
          return null
        }
      })

      assert.strictEqual(
        await messagesLoad.resolvePrivateMessageRecipientById(42, locals),
        validUser
      )
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientById(43, locals),
        null
      )
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientById(44, locals),
        null
      )
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientById(45, locals),
        null
      )
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientById(47, locals),
        null
      )
      assert.strictEqual(
        await messagesLoad.resolvePrivateMessageRecipientById(46, locals),
        minimalUser
      )
      assert.deepEqual(
        recordedCalls.map((call) => requestRecord(call.params)),
        [
          { user: 42 },
          { user: 43 },
          { user: 44 },
          { user: 45 },
          { user: 47 },
          { user: 46 }
        ]
      )
      assert.equal(recordedCalls[0].context, locals.requestContext)
    })

    test("resolvePrivateMessageRecipientByUsername normalizes names and reports availability", async () => {
      installRpc({ user_get: () => null })
      for (const invalid of ["", "   ", "a".repeat(129)]) {
        assert.equal(
          await messagesLoad.resolvePrivateMessageRecipientByUsername(invalid, locals),
          null,
          JSON.stringify(invalid)
        )
      }
      assert.equal(recordedCalls.length, 0)

      const alice = {
        user_id: 42,
        user_type: "regular",
        name: "Alice",
        slug: "alice",
        deleted_at: null,
        is_deleted: false
      }
      const normalizedUser = {
        user_id: 43,
        user_type: "regular",
        name: "Alice Test User",
        slug: "alice-test-user",
        deleted_at: null,
        is_deleted: false
      }
      const handled = new Map<string, unknown>([
        ["alice", alice],
        ["Ａlice:__Test!!--User-", null],
        ["alice-test-user", normalizedUser],
        [
          "deleted",
          {
            user_id: 44,
            user_type: "regular",
            name: "Deleted",
            slug: "deleted",
            deleted_at: "2026-01-01T00:00:00Z",
            is_deleted: false
          }
        ],
        [
          "imported",
          {
            user_id: 45,
            user_type: "wikidot",
            name: "Imported",
            slug: "imported",
            deleted_at: null,
            is_deleted: true
          }
        ],
        [
          "sentinel",
          {
            user_id: 2_147_483_647,
            user_type: "wikidot",
            name: "Sentinel",
            slug: "sentinel",
            deleted_at: null,
            is_deleted: false
          }
        ],
        ["a".repeat(128), alice]
      ])
      installRpc({
        user_get: (params) => handled.get(requestRecord(params).user as string) ?? null
      })

      assert.strictEqual(
        await messagesLoad.resolvePrivateMessageRecipientByUsername("alice", locals),
        alice
      )
      assert.deepEqual(recordedCalls.at(-1)?.params, { user: "alice" })

      recordedCalls = []
      assert.strictEqual(
        await messagesLoad.resolvePrivateMessageRecipientByUsername(
          "  Ａlice:__Test!!--User-  ",
          locals
        ),
        normalizedUser
      )
      assert.deepEqual(
        recordedCalls.map((call) => requestRecord(call.params)),
        [{ user: "Ａlice:__Test!!--User-" }, { user: "alice-test-user" }]
      )

      recordedCalls = []
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientByUsername("ghost", locals),
        null
      )
      assert.deepEqual(
        recordedCalls.map((call) => requestRecord(call.params)),
        [{ user: "ghost" }]
      )

      recordedCalls = []
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientByUsername("!!!", locals),
        null
      )
      assert.deepEqual(
        recordedCalls.map((call) => requestRecord(call.params)),
        [{ user: "!!!" }]
      )

      recordedCalls = []
      assert.equal(
        await messagesLoad.resolvePrivateMessageRecipientByUsername(
          "UnknownName",
          locals
        ),
        null
      )
      assert.deepEqual(
        recordedCalls.map((call) => requestRecord(call.params)),
        [{ user: "UnknownName" }, { user: "unknownname" }]
      )

      for (const unavailable of ["deleted", "imported", "sentinel"]) {
        assert.equal(
          await messagesLoad.resolvePrivateMessageRecipientByUsername(
            unavailable,
            locals
          ),
          null,
          unavailable
        )
      }

      assert.strictEqual(
        await messagesLoad.resolvePrivateMessageRecipientByUsername(
          "a".repeat(128),
          locals
        ),
        alice
      )
      assert.equal(recordedCalls.at(-1)?.context, locals.requestContext)
    })
  })

  describe("private message actions", () => {
    test("save draft validates trimmed form fields before authentication", async () => {
      installRpc({})

      const empty = actionFailure(
        await messagesLoad.messageSaveDraftAction(actionEvent({}, { token: null }))
      )
      assert.equal(empty.status, 400)
      assert.equal(empty.data?.errorKey, "private-messages.error-recipients")
      assert.equal(empty.data?.draftId, "")
      assert.equal(empty.data?.composeKey, "")
      assert.equal(empty.data?.recipients, "")
      assert.equal(empty.data?.subject, "")
      assert.equal(empty.data?.wikitext, "")
      assert.equal(recordedCalls.length, 0)

      const missingSubject = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(
            { recipients: "recipient-fixture", subject: "   ", wikitext: "Body" },
            { token: null }
          )
        )
      )
      assert.equal(missingSubject.status, 400)
      assert.equal(missingSubject.data?.errorKey, "private-messages.error-subject")
      assert.equal(missingSubject.data?.subject, "")
      assert.equal(missingSubject.data?.wikitext, "Body")

      const missingBody = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(
            {
              recipients: " recipient-fixture ",
              subject: " Subject ",
              wikitext: "   "
            },
            { token: null }
          )
        )
      )
      assert.equal(missingBody.status, 400)
      assert.equal(missingBody.data?.errorKey, "private-messages.error-body")
      assert.equal(missingBody.data?.recipients, " recipient-fixture ")
      assert.equal(missingBody.data?.subject, "Subject")
      assert.equal(missingBody.data?.wikitext, "")

      const missingSession = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(
            {
              recipients: "recipient-fixture",
              subject: "Subject",
              wikitext: "Body",
              replyTo: "",
              locale: "",
              draftId: "draft-form",
              composeKey: "compose-form"
            },
            { token: null }
          )
        )
      )
      assert.equal(missingSession.status, 401)
      assert.equal(missingSession.data?.message, "Authentication required.")
      assert.equal(missingSession.data?.draftId, "draft-form")
      assert.equal(missingSession.data?.composeKey, "compose-form")
      assert.equal(missingSession.data?.recipients, "recipient-fixture")
      assert.equal(missingSession.data?.subject, "Subject")
      assert.equal(missingSession.data?.wikitext, "Body")
      assert.equal(recordedCalls.length, 0)
    })

    test("save draft reports missing and failed action sessions", async () => {
      installRpc({ session_get: () => null })
      const missing = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ composeKey: "" }))
        )
      )
      assert.equal(missing.status, 401)
      assert.equal(missing.data?.message, "Authentication required.")
      assert.deepEqual(recordedCalls, [
        {
          method: "session_get",
          params: ["message-session"],
          context: undefined
        }
      ])

      installRpc({
        session_get: () => {
          throw new Error("session backend exploded")
        }
      })
      const failed = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ composeKey: "" }))
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data?.message, "session backend exploded")

      installRpc({
        session_get: () => {
          throw rpcError("invalid session", 3001)
        }
      })
      const invalid = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ composeKey: "" }))
        )
      )
      assert.equal(invalid.status, 401)
      assert.equal(invalid.data?.message, "invalid session")
    })

    test("save draft resolves recipients and creates a draft with reply metadata", async () => {
      const draftCalls: unknown[] = []
      const users: Record<string, unknown> = {
        "Alice": null,
        alice: {
          user_id: 42,
          user_type: "regular",
          name: "Alice",
          slug: "alice",
          deleted_at: null,
          is_deleted: false
        },
        Bob: {
          user_id: 44,
          user_type: "regular",
          name: "Bob",
          slug: "bob",
          deleted_at: null,
          is_deleted: false
        },
        Roberta: {
          user_id: 44,
          user_type: "regular",
          name: "Roberta",
          slug: "roberta",
          deleted_at: null,
          is_deleted: false
        }
      }
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: (params) => users[requestRecord(params).user as string] ?? null,
        message_draft_create: (params) => {
          draftCalls.push(params)
          return {
            external_id: "draft-1",
            user_id: 41,
            subject: requestRecord(params).subject,
            reply_to: requestRecord(params).reply_to,
            forwarded_from: null
          }
        }
      })

      await assertRedirect(
        messagesLoad.messageSaveDraftAction(
          actionEvent(
            validFields({
              recipients: " Alice, Bob,\nRoberta , ,Alice",
              subject: "  Re: Hello  ",
              wikitext: "  Body text  ",
              replyTo: "rec-reply",
              locale: "ja",
              draftId: "",
              composeKey: ""
            })
          )
        ),
        "/-/messages/drafts/draft-1"
      )

      assert.deepEqual(
        recordedCalls.map((call) => call.method),
        [
          "session_get",
          "user_get",
          "user_get",
          "user_get",
          "user_get",
          "message_draft_create"
        ]
      )
      assert.deepEqual(
        recordedCalls
          .filter((call) => call.method === "user_get")
          .map((call) => requestRecord(call.params).user),
        ["Alice", "alice", "Bob", "Roberta"]
      )
      assert.deepEqual(draftCalls, [
        {
          user_id: 41,
          recipients: [42, 44],
          carbon_copy: [],
          blind_carbon_copy: [],
          locale: "ja",
          subject: "Re: Hello",
          wikitext: "Body text",
          reply_to: "rec-reply",
          forwarded_from: null,
          compose_key: null
        }
      ])
      assert.equal(
        recordedCalls.find((call) => call.method === "message_draft_create")?.context,
        locals.requestContext
      )
    })

    test("save draft edits an existing draft with and without a compose session", async () => {
      const edits: unknown[] = []
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_edit: (params) => {
          edits.push(params)
          return {
            external_id: requestRecord(params).message_draft_id,
            user_id: 41,
            subject: requestRecord(params).subject,
            reply_to: null,
            forwarded_from: null
          }
        }
      })

      await assertRedirect(
        messagesLoad.messageSaveDraftAction(
          actionEvent(
            validFields({
              draftId: "draft-edit",
              subject: "Edited",
              wikitext: "Edited body",
              composeKey: "valid-compose-key"
            })
          )
        ),
        "/-/messages/drafts/draft-edit"
      )
      await assertRedirect(
        messagesLoad.messageSaveDraftAction(
          actionEvent(
            validFields({
              draftId: "draft-edit-invalid-key",
              composeKey: "bad"
            })
          )
        ),
        "/-/messages/drafts/draft-edit-invalid-key"
      )

      assert.equal(edits.length, 2)
      assert.deepEqual(edits[0], {
        message_draft_id: "draft-edit",
        recipients: [42],
        carbon_copy: [],
        blind_carbon_copy: [],
        locale: "en",
        subject: "Edited",
        wikitext: "Edited body"
      })
      assert.equal(
        requestRecord(edits[1] as JSONRPCParams).message_draft_id,
        "draft-edit-invalid-key"
      )
    })

    test("save draft creates once and reuses the compose session draft on retry", async () => {
      const creates: unknown[] = []
      const edits: unknown[] = []
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_create: (params) => {
          creates.push(params)
          return { ...sampleDraft, external_id: "draft-session-1" }
        },
        message_draft_edit: (params) => {
          edits.push(params)
          return {
            external_id: requestRecord(params).message_draft_id,
            user_id: 41,
            subject: "Second",
            reply_to: null,
            forwarded_from: null
          }
        }
      })
      const fields = validFields({
        composeKey: "session-draft-key",
        replyTo: "",
        locale: "ja",
        subject: "First"
      })

      await assertRedirect(
        messagesLoad.messageSaveDraftAction(actionEvent(fields)),
        "/-/messages/drafts/draft-session-1"
      )
      await assertRedirect(
        messagesLoad.messageSaveDraftAction(
          actionEvent({ ...fields, subject: "Second" })
        ),
        "/-/messages/drafts/draft-session-1"
      )

      assert.equal(creates.length, 1)
      assert.equal(
        requestRecord(creates[0] as JSONRPCParams).compose_key,
        "session-draft-key"
      )
      assert.equal(requestRecord(creates[0] as JSONRPCParams).reply_to, null)
      assert.equal(edits.length, 1)
      assert.equal(
        requestRecord(edits[0] as JSONRPCParams).message_draft_id,
        "draft-session-1"
      )
    })

    test("save draft short-circuits already-sent compose keys with and without session state", async () => {
      const alreadySent = rpcError("already sent", 2030, {
        extra: [{ record_id: "record-already-sent" }]
      })
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_create: () => {
          throw alreadySent
        }
      })

      await assertRedirect(
        messagesLoad.messageSaveDraftAction(actionEvent(validFields())),
        "/-/messages/record-already-sent"
      )
      assert.equal(
        recordedCalls.filter((call) => call.method === "message_draft_create").length,
        1
      )

      recordedCalls = []
      const composeKey = "already-sent-key"
      await assertRedirect(
        messagesLoad.messageSaveDraftAction(actionEvent(validFields({ composeKey }))),
        "/-/messages/record-already-sent"
      )
      assert.equal(
        recordedCalls.filter((call) => call.method === "message_draft_create").length,
        1
      )

      recordedCalls = []
      await assertRedirect(
        messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ composeKey, subject: "Again" }))
        ),
        "/-/messages/record-already-sent"
      )
      assert.equal(
        recordedCalls.some((call) => call.method === "user_get"),
        false
      )
      assert.equal(
        recordedCalls.filter((call) => call.method === "message_draft_create").length,
        0
      )
    })

    test("save draft maps missing recipients, not-found drafts, and create failures", async () => {
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => null
      })

      const blankNames = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ recipients: " , " }))
        )
      )
      assert.equal(blankNames.status, 400)
      assert.equal(blankNames.data?.errorKey, "private-messages.error-recipients")
      assert.equal(
        recordedCalls.some((call) => call.method === "user_get"),
        false
      )

      const missingUser = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ recipients: "ghost" }))
        )
      )
      assert.equal(missingUser.status, 400)
      assert.equal(missingUser.data?.errorKey, "private-messages.error-recipient-missing")
      assert.deepEqual(
        recordedCalls
          .filter((call) => call.method === "user_get")
          .map((call) => requestRecord(call.params).user),
        ["ghost"]
      )

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: (params) => {
          const user = requestRecord(params).user
          if (user === "Deleted") return null
          if (user === "deleted") {
            return {
              user_id: 42,
              user_type: "regular",
              name: "Deleted",
              slug: "deleted",
              deleted_at: "2026-01-01T00:00:00Z",
              is_deleted: false
            }
          }
          if (user === "sentinel") {
            return {
              user_id: 2_147_483_647,
              user_type: "wikidot",
              name: "Sentinel",
              slug: "sentinel",
              deleted_at: null,
              is_deleted: false
            }
          }
          return null
        }
      })
      const unavailable = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ recipients: "Deleted" }))
        )
      )
      assert.equal(unavailable.status, 400)
      assert.equal(unavailable.data?.errorKey, "private-messages.error-recipient-missing")

      const sentinelUser = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ recipients: "sentinel" }))
        )
      )
      assert.equal(sentinelUser.status, 400)
      assert.equal(
        sentinelUser.data?.errorKey,
        "private-messages.error-recipient-missing"
      )

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_create: () => {
          throw rpcError("not found", 2014)
        }
      })
      const notFound = actionFailure(
        await messagesLoad.messageSaveDraftAction(actionEvent(validFields()))
      )
      assert.equal(notFound.status, 404)
      assert.equal(notFound.data?.errorKey, "private-messages.missing")
      assert.equal(notFound.data?.recipients, "recipient-fixture")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_create: () => {
          throw new Error("create failed")
        }
      })
      const failed = actionFailure(
        await messagesLoad.messageSaveDraftAction(actionEvent(validFields()))
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data?.message, "create failed")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_create: () => {
          throw new Error("session create failed")
        }
      })
      const sessionFailed = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ composeKey: "session-failure-key" }))
        )
      )
      assert.equal(sessionFailed.status, 500)
      assert.equal(sessionFailed.data?.message, "session create failed")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_edit: () => {
          throw rpcError("draft gone", 2015)
        }
      })
      const editNotFound = actionFailure(
        await messagesLoad.messageSaveDraftAction(
          actionEvent(validFields({ draftId: "draft-missing" }))
        )
      )
      assert.equal(editNotFound.status, 404)
      assert.equal(editNotFound.data?.errorKey, "private-messages.missing")
    })

    test("send draft validation failures return the prepared failure without sending", async () => {
      installRpc({})
      const invalidSubject = actionFailure(
        await messagesLoad.messageSendDraftAction(
          actionEvent(validFields({ subject: "" }), { token: null })
        )
      )
      assert.equal(invalidSubject.status, 400)
      assert.equal(invalidSubject.data?.errorKey, "private-messages.error-subject")
      assert.equal(recordedCalls.length, 0)

      const missingToken = actionFailure(
        await messagesLoad.messageSendDraftAction(
          actionEvent(validFields(), { token: null })
        )
      )
      assert.equal(missingToken.status, 401)
      assert.equal(missingToken.data?.message, "Authentication required.")
      assert.equal(recordedCalls.length, 0)
    })

    test("send draft sends once and short-circuits replay from the compose session", async () => {
      const sends: unknown[] = []
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        user_get: () => ({
          user_id: 42,
          user_type: "regular",
          name: "Recipient",
          slug: "recipient-fixture",
          deleted_at: null,
          is_deleted: false
        }),
        message_draft_create: (params) => ({
          ...sampleDraft,
          external_id: "draft-send-1",
          subject: requestRecord(params).subject
        }),
        message_draft_send: (params) => {
          sends.push(params)
          return { external_id: "record-send-1", sender_id: 41, subject: "Subject" }
        }
      })

      await assertRedirect(
        messagesLoad.messageSendDraftAction(
          actionEvent(validFields({ composeKey: "" }), { ip: "192.0.2.90" })
        ),
        "/-/messages/record-send-1"
      )
      assert.deepEqual(sends[0], {
        message_draft_id: "draft-send-1",
        ip_address: "192.0.2.90",
        compose_key: null
      })

      const composeKey = "send-compose-key"
      await assertRedirect(
        messagesLoad.messageSendDraftAction(actionEvent(validFields({ composeKey }))),
        "/-/messages/record-send-1"
      )
      assert.deepEqual(sends[1], {
        message_draft_id: "draft-send-1",
        ip_address: "192.0.2.80",
        compose_key: composeKey
      })

      recordedCalls = []
      await assertRedirect(
        messagesLoad.messageSendDraftAction(
          actionEvent(validFields({ composeKey, subject: "Retry" }))
        ),
        "/-/messages/record-send-1"
      )
      assert.equal(
        recordedCalls.some((call) => call.method === "message_draft_send"),
        false
      )
      assert.equal(
        recordedCalls.some((call) => call.method === "message_draft_create"),
        false
      )
    })

    test("send draft maps not-found, blocked, rate-limited, and unexpected send errors", async () => {
      const session = () => ({ user_id: 41, session_token: "message-session" })
      const recipient = () => ({
        user_id: 42,
        user_type: "regular",
        name: "Recipient",
        slug: "recipient-fixture",
        deleted_at: null,
        is_deleted: false
      })
      const draft = () => ({ ...sampleDraft, external_id: "draft-send-failure" })

      installRpc({
        session_get: session,
        user_get: recipient,
        message_draft_create: draft,
        message_draft_send: () => {
          throw rpcError("gone", 2014)
        }
      })
      const missingNoSession = actionFailure(
        await messagesLoad.messageSendDraftAction(actionEvent(validFields()))
      )
      assert.equal(missingNoSession.status, 404)
      assert.equal(missingNoSession.data?.errorKey, "private-messages.missing")
      assert.equal(missingNoSession.data?.draftId, "draft-send-failure")
      assert.equal(missingNoSession.data?.recipients, "recipient-fixture")

      installRpc({
        session_get: session,
        user_get: recipient,
        message_draft_create: draft,
        message_draft_send: () => {
          throw rpcError("gone", 2014)
        }
      })
      const missingWithSession = actionFailure(
        await messagesLoad.messageSendDraftAction(
          actionEvent(validFields({ composeKey: "missing-send-key" }))
        )
      )
      assert.equal(missingWithSession.status, 404)
      assert.equal(missingWithSession.data?.errorKey, "private-messages.missing")

      const token = "message-session"
      const composeKey = "race-sent-record-key"
      const key = createHash("sha256").update(`${token}\0${composeKey}`).digest("hex")
      let setSentRecordId: ((recordId: string) => void) | undefined
      await messagesLoad.withComposeDraftSessionForTest(key, async (composeSession) => {
        setSentRecordId = (recordId: string) => {
          composeSession.sentRecordId = recordId
        }
      })
      installRpc({
        session_get: session,
        user_get: recipient,
        message_draft_create: draft,
        message_draft_send: () => {
          setSentRecordId?.("record-race")
          throw rpcError("gone", 2014)
        }
      })
      await assertRedirect(
        messagesLoad.messageSendDraftAction(actionEvent(validFields({ composeKey }))),
        "/-/messages/record-race"
      )

      installRpc({
        session_get: session,
        user_get: recipient,
        message_draft_create: draft,
        message_draft_send: () => {
          throw rpcError("blocked", 6100)
        }
      })
      const blocked = actionFailure(
        await messagesLoad.messageSendDraftAction(actionEvent(validFields()))
      )
      assert.equal(blocked.status, 403)
      assert.equal(blocked.data?.errorKey, "private-messages.error-recipient-blocked")
      assert.equal(blocked.data?.draftId, "draft-send-failure")

      installRpc({
        session_get: session,
        user_get: recipient,
        message_draft_create: draft,
        message_draft_send: () => {
          throw rpcError("rate limited", 1203)
        }
      })
      const rateLimited = actionFailure(
        await messagesLoad.messageSendDraftAction(actionEvent(validFields()))
      )
      assert.equal(rateLimited.status, 429)
      assert.equal(rateLimited.data?.errorKey, "private-messages.error-send-rate-limited")
      assert.equal(rateLimited.data?.draftId, "draft-send-failure")

      installRpc({
        session_get: session,
        user_get: recipient,
        message_draft_create: draft,
        message_draft_send: () => {
          throw new Error("send exploded")
        }
      })
      const unexpected = actionFailure(
        await messagesLoad.messageSendDraftAction(actionEvent(validFields()))
      )
      assert.equal(unexpected.status, 400)
      assert.equal(unexpected.data?.message, "send exploded")
      assert.equal(unexpected.data?.draftId, "draft-send-failure")
    })

    test("mark read and unread authenticate, call matching RPCs, and redirect", async () => {
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        message_mark_read: () => null,
        message_mark_unread: () => null
      })

      await assertRedirect(
        messagesLoad.messageMarkReadAction(actionEvent({ recordId: "record-1" })),
        "/-/messages"
      )
      await assertRedirect(
        messagesLoad.messageMarkUnreadAction(actionEvent({ recordId: "record-1" })),
        "/-/messages"
      )
      await assertRedirect(
        messagesLoad.messageMarkReadAction(actionEvent({})),
        "/-/messages"
      )

      assert.deepEqual(
        recordedCalls
          .filter((call) => call.method === "message_mark_read")
          .map((call) => call.params),
        [{ record_id: "record-1" }, { record_id: "" }]
      )
      assert.deepEqual(
        recordedCalls
          .filter((call) => call.method === "message_mark_unread")
          .map((call) => call.params),
        [{ record_id: "record-1" }]
      )
      assert.equal(
        recordedCalls.find((call) => call.method === "message_mark_read")?.context,
        locals.requestContext
      )
    })

    test("mark read state validates sessions and maps missing or failed records", async () => {
      installRpc({})
      const noToken = actionFailure(
        await messagesLoad.messageMarkReadAction(
          actionEvent({ recordId: "record-1" }, { token: null })
        )
      )
      assert.equal(noToken.status, 401)
      assert.equal(noToken.data?.message, "Authentication required.")
      assert.equal(recordedCalls.length, 0)

      installRpc({ session_get: () => null })
      const noSession = actionFailure(
        await messagesLoad.messageMarkUnreadAction(actionEvent({ recordId: "record-1" }))
      )
      assert.equal(noSession.status, 401)
      assert.equal(noSession.data?.message, "Authentication required.")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        message_mark_read: () => {
          throw rpcError("missing", 2014)
        }
      })
      const missing = actionFailure(
        await messagesLoad.messageMarkReadAction(actionEvent({ recordId: "record-1" }))
      )
      assert.equal(missing.status, 404)
      assert.equal(missing.data?.errorKey, "private-messages.missing")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        message_mark_unread: () => {
          throw new Error("mark unread exploded")
        }
      })
      const failed = actionFailure(
        await messagesLoad.messageMarkUnreadAction(actionEvent({ recordId: "record-1" }))
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data?.message, "mark unread exploded")
    })

    test("delete draft authenticates, deletes, and maps errors", async () => {
      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        message_draft_delete: () => null
      })
      await assertRedirect(
        messagesLoad.messageDeleteDraftAction(actionEvent({ draftId: "draft-delete" })),
        "/-/messages/drafts"
      )
      assert.deepEqual(recordedCalls.at(-1)?.params, {
        message_draft_id: "draft-delete"
      })
      assert.equal(recordedCalls.at(-1)?.context, locals.requestContext)

      installRpc({})
      const noToken = actionFailure(
        await messagesLoad.messageDeleteDraftAction(actionEvent({}, { token: null }))
      )
      assert.equal(noToken.status, 401)
      assert.equal(noToken.data?.message, "Authentication required.")

      installRpc({ session_get: () => null })
      const noSession = actionFailure(
        await messagesLoad.messageDeleteDraftAction(
          actionEvent({ draftId: "draft-delete" })
        )
      )
      assert.equal(noSession.status, 401)
      assert.equal(noSession.data?.message, "Authentication required.")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        message_draft_delete: () => {
          throw rpcError("missing", 2015)
        }
      })
      const missing = actionFailure(
        await messagesLoad.messageDeleteDraftAction(
          actionEvent({ draftId: "draft-delete" })
        )
      )
      assert.equal(missing.status, 404)
      assert.equal(missing.data?.errorKey, "private-messages.missing")

      installRpc({
        session_get: () => ({ user_id: 41, session_token: "message-session" }),
        message_draft_delete: () => {
          throw new Error("delete exploded")
        }
      })
      const failed = actionFailure(
        await messagesLoad.messageDeleteDraftAction(
          actionEvent({ draftId: "draft-delete" })
        )
      )
      assert.equal(failed.status, 500)
      assert.equal(failed.data?.message, "delete exploded")
    })

    test("site block create trims input and maps member, site, and generic errors", async () => {
      installRpc({
        site_block_create: (params) => {
          const site = requestRecord(params).site as string
          if (site === "member.example") {
            throw rpcError("cannot block member", 6102)
          }
          if (site === "missing.example") {
            throw rpcError("site missing", 2004)
          }
          if (site === "broken.example") {
            throw new Error("create exploded")
          }
          return {
            relation_id: 1,
            created_at: "2026-01-01T00:00:00Z",
            site: { site_id: 3, name: site, slug: site }
          }
        }
      })

      const success = await messagesLoad.siteBlockCreateAction(
        actionEvent({ site: "  example.org  " })
      )
      assert.deepEqual(success, { siteBlockSuccessKey: "site-blocks.blocked" })
      assert.deepEqual(recordedCalls.at(-1)?.params, { site: "example.org" })
      assert.equal(recordedCalls.at(-1)?.context, locals.requestContext)

      const missing = actionFailure(
        await messagesLoad.siteBlockCreateAction(actionEvent({}))
      )
      assert.equal(missing.status, 400)
      assert.equal(missing.data?.siteBlockErrorKey, "site-blocks.error-site")
      assert.equal(missing.data?.siteBlockSite, "")

      const blank = actionFailure(
        await messagesLoad.siteBlockCreateAction(actionEvent({ site: "   " }))
      )
      assert.equal(blank.status, 400)
      assert.equal(blank.data?.siteBlockErrorKey, "site-blocks.error-site")
      assert.equal(blank.data?.siteBlockSite, "")

      const member = actionFailure(
        await messagesLoad.siteBlockCreateAction(actionEvent({ site: "member.example" }))
      )
      assert.equal(member.status, 400)
      assert.equal(member.data?.siteBlockErrorKey, "site-blocks.error-member")
      assert.equal(member.data?.siteBlockSite, "member.example")
      assert.equal(member.data?.message, "cannot block member")

      const siteMissing = actionFailure(
        await messagesLoad.siteBlockCreateAction(actionEvent({ site: "missing.example" }))
      )
      assert.equal(siteMissing.status, 400)
      assert.equal(siteMissing.data?.siteBlockErrorKey, "site-blocks.error-site")
      assert.equal(siteMissing.data?.siteBlockSite, "missing.example")
      assert.equal(siteMissing.data?.message, "site missing")

      const failed = actionFailure(
        await messagesLoad.siteBlockCreateAction(actionEvent({ site: "broken.example" }))
      )
      assert.equal(failed.status, 400)
      assert.equal(failed.data?.siteBlockErrorKey, "site-blocks.error")
      assert.equal(failed.data?.siteBlockSite, "broken.example")
      assert.equal(failed.data?.message, "create exploded")
    })

    test("site block remove validates relation ids and reports success or failure", async () => {
      installRpc({
        site_block_remove: (params) => {
          if (requestRecord(params).relation_id === 99) {
            throw new Error("remove exploded")
          }
          return true
        }
      })

      for (const relationId of [undefined, "abc", "1.5", "0", "-2"]) {
        const fields: Record<string, string> =
          relationId === undefined ? {} : { relation_id: relationId }
        const invalid = actionFailure(
          await messagesLoad.siteBlockRemoveAction(actionEvent(fields))
        )
        assert.equal(invalid.status, 400, String(relationId))
        assert.equal(invalid.data?.siteBlockErrorKey, "site-blocks.error")
      }
      assert.equal(
        recordedCalls.some((call) => call.method === "site_block_remove"),
        false
      )

      const success = await messagesLoad.siteBlockRemoveAction(
        actionEvent({ relation_id: "7" })
      )
      assert.deepEqual(success, { siteBlockSuccessKey: "site-blocks.unblocked" })
      assert.deepEqual(recordedCalls.at(-1)?.params, { relation_id: 7 })
      assert.equal(recordedCalls.at(-1)?.context, locals.requestContext)

      const failed = actionFailure(
        await messagesLoad.siteBlockRemoveAction(actionEvent({ relation_id: "99" }))
      )
      assert.equal(failed.status, 400)
      assert.equal(failed.data?.siteBlockErrorKey, "site-blocks.error")
      assert.equal(failed.data?.message, "remove exploded")
    })
  })

  describe("compose draft sessions and runComposeAction", () => {
    test("runComposeAction bypasses serialization without a token or valid compose key", async () => {
      const seen: (unknown | undefined)[] = []
      const action = async (session: unknown) => {
        seen.push(session)
        return "value"
      }

      assert.equal(
        await messagesLoad.runComposeActionForTest(
          { cookies: { get: () => undefined } } as unknown as RequestEvent,
          {
            draftId: "",
            composeKey: "valid-compose-key",
            recipientsText: "recipient",
            subject: "subject",
            wikitext: "body",
            replyTo: null,
            locale: "en"
          },
          action
        ),
        "value"
      )
      assert.equal(
        await messagesLoad.runComposeActionForTest(
          { cookies: { get: () => "" } } as unknown as RequestEvent,
          {
            draftId: "",
            composeKey: "valid-compose-key",
            recipientsText: "recipient",
            subject: "subject",
            wikitext: "body",
            replyTo: null,
            locale: "en"
          },
          action
        ),
        "value"
      )
      for (const composeKey of ["short", "a".repeat(129), "bad key!", "bad/key"]) {
        assert.equal(
          await messagesLoad.runComposeActionForTest(
            { cookies: { get: () => "session-token" } } as unknown as RequestEvent,
            {
              draftId: "",
              composeKey,
              recipientsText: "recipient",
              subject: "subject",
              wikitext: "body",
              replyTo: null,
              locale: "en"
            },
            action
          ),
          "value",
          composeKey
        )
      }
      assert.deepEqual(seen, [
        undefined,
        undefined,
        undefined,
        undefined,
        undefined,
        undefined
      ])
      assert.equal(messagesLoad.composeDraftSessionCountForTest(), 0)

      const validKeys = ["12345678", "a".repeat(128), "A_b-c_123"]
      for (const composeKey of validKeys) {
        let received: unknown
        const result = await messagesLoad.runComposeActionForTest(
          { cookies: { get: () => "session-token" } } as unknown as RequestEvent,
          {
            draftId: "",
            composeKey,
            recipientsText: "recipient",
            subject: "subject",
            wikitext: "body",
            replyTo: null,
            locale: "en"
          },
          async (session) => {
            received = session
            return "serialized"
          }
        )
        assert.equal(result, "serialized")
        assert.ok(received)
      }
      assert.equal(messagesLoad.composeDraftSessionCountForTest(), validKeys.length)
    })

    test("withComposeDraftSession serializes operations and recovers after a failure", async () => {
      const events: string[] = []
      let releaseFirst!: () => void
      let markStarted!: () => void
      const firstGate = new Promise<void>((resolve) => {
        releaseFirst = resolve
      })
      const started = new Promise<void>((resolve) => {
        markStarted = resolve
      })
      const first = messagesLoad.withComposeDraftSessionForTest(
        "serial-key",
        async () => {
          events.push("first-start")
          markStarted()
          await firstGate
          events.push("first-end")
          return "first"
        }
      )
      await started
      const second = messagesLoad.withComposeDraftSessionForTest(
        "serial-key",
        async () => {
          events.push("second")
          return "second"
        }
      )
      assert.deepEqual(events, ["first-start"])
      releaseFirst()
      assert.deepEqual(await Promise.all([first, second]), ["first", "second"])
      assert.deepEqual(events, ["first-start", "first-end", "second"])

      await assert.rejects(
        messagesLoad.withComposeDraftSessionForTest("failure-key", async () => {
          throw new Error("operation failed")
        }),
        /operation failed/
      )
      assert.equal(
        await messagesLoad.withComposeDraftSessionForTest(
          "failure-key",
          async () => "recovered"
        ),
        "recovered"
      )
    })

    test("compose draft sessions retire idle entries while preserving active ones", async () => {
      const realNow = Date.now
      let now = 1_000_000
      Date.now = () => now
      try {
        messagesLoad.resetComposeDraftSessionsForTest()
        let releaseActive!: () => void
        let markActiveStarted!: () => void
        const activeStarted = new Promise<void>((resolve) => {
          markActiveStarted = resolve
        })
        const active = messagesLoad.withComposeDraftSessionForTest(
          "active-key",
          async () => {
            markActiveStarted()
            await new Promise<void>((resolve) => {
              releaseActive = resolve
            })
            return "done"
          }
        )
        await activeStarted
        await messagesLoad.withComposeDraftSessionForTest(
          "idle-key",
          async () => undefined
        )
        assert.equal(messagesLoad.composeDraftSessionCountForTest(), 2)

        now += 10 * 60 * 1000 - 1
        messagesLoad.retireIdleComposeDraftSessionsForTest(now)
        assert.equal(messagesLoad.composeDraftSessionCountForTest(), 2)

        now += 1
        messagesLoad.retireIdleComposeDraftSessionsForTest(now)
        assert.equal(messagesLoad.composeDraftSessionCountForTest(), 1)

        releaseActive()
        assert.equal(await active, "done")
        now += 10 * 60 * 1000
        messagesLoad.retireIdleComposeDraftSessionsForTest()
        assert.equal(messagesLoad.composeDraftSessionCountForTest(), 0)
        assert.equal(messagesLoad.retireIdleComposeDraftSessionsForTest(), undefined)
      } finally {
        Date.now = realNow
        messagesLoad.resetComposeDraftSessionsForTest()
      }
    })

    test("compose draft sessions evict one idle entry at capacity and reject when all active", async () => {
      const realNow = Date.now
      let now = 2_000_000
      Date.now = () => now
      try {
        messagesLoad.resetComposeDraftSessionsForTest()
        for (let index = 0; index < 1024; index += 1) {
          await messagesLoad.withComposeDraftSessionForTest(
            `idle-${index}`,
            async () => undefined
          )
        }
        await messagesLoad.withComposeDraftSessionForTest(
          "idle-overflow",
          async () => undefined
        )
        assert.equal(messagesLoad.composeDraftSessionCountForTest(), 1024)
        now += 1000

        messagesLoad.resetComposeDraftSessionsForTest()
        const pending = new Promise<void>(() => undefined)
        for (let index = 0; index < 1024; index += 1) {
          void messagesLoad.withComposeDraftSessionForTest(
            `active-${index}`,
            async () => pending
          )
        }
        assert.equal(messagesLoad.composeDraftSessionCountForTest(), 1024)
        await assert.rejects(
          messagesLoad.withComposeDraftSessionForTest(
            "active-overflow",
            async () => undefined
          ),
          /Too many active compose sessions/
        )
        const limited = actionFailure(
          await messagesLoad.runComposeActionForTest(
            { cookies: { get: () => "session-token" } } as unknown as RequestEvent,
            {
              draftId: "draft-limit",
              composeKey: "limited-compose-key",
              recipientsText: "recipient",
              subject: "subject",
              wikitext: "body",
              replyTo: null,
              locale: "en"
            },
            async () => "unexpected"
          )
        )
        assert.equal(limited.status, 503)
        assert.equal(limited.data?.errorKey, "private-messages.error-send")
        assert.equal(limited.data?.draftId, "draft-limit")
        assert.equal(limited.data?.composeKey, "limited-compose-key")
        assert.equal(limited.data?.recipients, "recipient")
        assert.equal(limited.data?.subject, "subject")
        assert.equal(limited.data?.wikitext, "body")
      } finally {
        Date.now = realNow
        messagesLoad.resetComposeDraftSessionsForTest()
      }
    })

    test("runComposeAction rethrows non-limit failures", async () => {
      messagesLoad.resetComposeDraftSessionsForTest()
      await assert.rejects(
        messagesLoad.runComposeActionForTest(
          { cookies: { get: () => "session-token" } } as unknown as RequestEvent,
          {
            draftId: "",
            composeKey: "valid-compose-key",
            recipientsText: "recipient",
            subject: "subject",
            wikitext: "body",
            replyTo: null,
            locale: "en"
          },
          async () => {
            throw new Error("compose operation failed")
          }
        ),
        /compose operation failed/
      )
    })
  })
})
