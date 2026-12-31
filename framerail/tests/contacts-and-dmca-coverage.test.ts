import assert from "node:assert/strict"
import { after, afterEach, beforeEach, describe, test } from "node:test"

import type { JSONRPCParams } from "json-rpc-2.0"
import type { RequestEvent } from "@sveltejs/kit"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type ClientHandler = (
  method: string,
  params: JSONRPCParams | undefined,
  context: unknown
) => unknown | Promise<unknown>

type RequestFn = (
  method: string,
  params: JSONRPCParams | undefined,
  context: unknown
) => Promise<unknown>

type RecordedCall = {
  method: string
  params: JSONRPCParams | undefined
  context: unknown
}

type ActionResult = {
  status?: number
  data?: Record<string, unknown>
}

type DmcaNoticeRecord = {
  id: string
  receivedDate: string
  publishedDate: string
  noticeType: "takedown" | "counter-notice" | "retraction"
  status: "processed" | "reversed" | "rejected" | "pending"
  affectedPaths: string[]
  summary: string
  redactedText: string
  externalUrl?: string
}

const hooks = registerNodeTestModuleHooks()

const { client } = (await import("../src/lib/server/deepwell/index.ts")) as unknown as {
  client: { request: RequestFn }
}
const contactsClient = await import("../src/lib/server/deepwell/contacts.ts")
const { clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts")
const contactsRoute =
  await import("../src/routes/(native)/[x+2d]/contacts/+page.server.ts")
const dmca = await import("../src/lib/dmca-notices.ts")

const originalClientRequest = client.request.bind(client)
const contactContext = { sessionToken: "contacts-session", siteId: 17 } as const
const contactLocals = { requestContext: contactContext } as unknown as App.Locals

const installClient = (handler: ClientHandler) => {
  const calls: RecordedCall[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    return await handler(method, params, context)
  }
  return calls
}

const actionEvent = (
  fields: Record<string, string>,
  locals: App.Locals = contactLocals
): RequestEvent => {
  const body = new URLSearchParams(fields)
  return {
    request: new Request("https://wikijump.test/-/contacts", {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: body.toString()
    }),
    locals
  } as unknown as RequestEvent
}

const makeNotice = (overrides: Partial<DmcaNoticeRecord> = {}): DmcaNoticeRecord => ({
  id: "DMCA-2026-001",
  receivedDate: "2026-03-01",
  publishedDate: "2026-03-02",
  noticeType: "takedown",
  status: "processed",
  affectedPaths: ["/example-page"],
  summary: "Removed infringing attachment",
  redactedText: "Sender: [REDACTED]\nTarget: /example-page",
  ...overrides
})

const notices: DmcaNoticeRecord[] = [
  makeNotice({
    id: "DMCA-2026-001",
    receivedDate: "2026-03-01",
    noticeType: "takedown",
    status: "processed",
    summary: "Alpha summary",
    redactedText: "Redacted alpha",
    affectedPaths: ["/alpha"]
  }),
  makeNotice({
    id: "DMCA-2026-002",
    receivedDate: "2026-05-10",
    noticeType: "counter-notice",
    status: "reversed",
    summary: "Beta restored",
    redactedText: "Redacted beta",
    affectedPaths: ["/beta"]
  }),
  makeNotice({
    id: "DMCA-2026-003",
    receivedDate: "2026-04-15",
    noticeType: "retraction",
    status: "rejected",
    summary: "Gamma withdrawn",
    redactedText: "Redacted gamma",
    affectedPaths: ["/gamma"]
  }),
  makeNotice({
    id: "DMCA-2026-004",
    receivedDate: "2026-06-20",
    noticeType: "takedown",
    status: "pending",
    summary: "Delta pending",
    redactedText: "Redacted delta",
    affectedPaths: ["/delta"],
    externalUrl: "https://example.test/notices/4"
  })
]

const newestFirstIds = [
  "DMCA-2026-004",
  "DMCA-2026-002",
  "DMCA-2026-003",
  "DMCA-2026-001"
]

after(() => {
  hooks.deregister()
})

describe("Deepwell contact client adapters", () => {
  afterEach(() => {
    client.request = originalClientRequest
  })

  test("forwards each contact operation with its parameters and request context", async () => {
    const responses: Record<string, unknown> = {
      contact_list: { contacts: [], incoming_requests: [], outgoing_requests: [] },
      contact_request_send: {
        relation_id: 10,
        created_at: "2026-01-01T00:00:00Z",
        user: { user_id: 2, name: "Target", slug: "target" }
      },
      contact_request_accept: {
        relation_id: 11,
        created_at: "2026-01-02T00:00:00Z",
        user: { user_id: 3, name: "Accepted", slug: "accepted" }
      },
      contact_request_decline: true,
      contact_request_cancel: false,
      contact_remove: true
    }
    const calls = installClient((method) => {
      if (!(method in responses)) throw new Error(`Unexpected RPC ${method}`)
      return responses[method]
    })
    const requestContext = {
      sessionToken: "adapter-session",
      siteId: 23,
      page: "contacts"
    }

    assert.strictEqual(
      await contactsClient.contactList(requestContext),
      responses.contact_list
    )
    assert.strictEqual(
      await contactsClient.contactRequestSend(19, requestContext),
      responses.contact_request_send
    )
    assert.strictEqual(
      await contactsClient.contactRequestAccept(20, requestContext),
      responses.contact_request_accept
    )
    assert.strictEqual(
      await contactsClient.contactRequestDecline(21, requestContext),
      responses.contact_request_decline
    )
    assert.strictEqual(
      await contactsClient.contactRequestCancel(22, requestContext),
      responses.contact_request_cancel
    )
    assert.strictEqual(
      await contactsClient.contactRemove(23, requestContext),
      responses.contact_remove
    )
    assert.deepEqual(calls, [
      { method: "contact_list", params: {}, context: requestContext },
      {
        method: "contact_request_send",
        params: { user_id: 19 },
        context: requestContext
      },
      {
        method: "contact_request_accept",
        params: { relation_id: 20 },
        context: requestContext
      },
      {
        method: "contact_request_decline",
        params: { relation_id: 21 },
        context: requestContext
      },
      {
        method: "contact_request_cancel",
        params: { relation_id: 22 },
        context: requestContext
      },
      { method: "contact_remove", params: { relation_id: 23 }, context: requestContext }
    ])
  })
})

describe("contacts page server route", () => {
  beforeEach(() => {
    clearTranslationCache()
  })

  afterEach(() => {
    client.request = originalClientRequest
    clearTranslationCache()
  })

  const makeParent =
    (userSession: unknown, locales: string[] = ["en"]) =>
    async () =>
      ({ user_session: userSession, locales }) as never

  test("load redirects anonymous and user id-less sessions without calling the RPC client", async () => {
    for (const userSession of [null, undefined, { user: {} }, { user: { user_id: 0 } }]) {
      const calls = installClient(() => {
        throw new Error("Unexpected RPC during anonymous redirect")
      })
      await assert.rejects(
        contactsRoute.load({
          parent: makeParent(userSession),
          locals: contactLocals
        } as never),
        (error: { status?: number; location?: string }) =>
          error.status === 303 && error.location === "/-/login"
      )
      assert.equal(calls.length, 0)
    }
  })

  test("load fetches contact labels and list with localized fallbacks", async () => {
    const contactList = {
      contacts: [
        {
          relation_id: 7,
          created_at: "2026-02-01T00:00:00Z",
          user: { user_id: 8, name: "Friend", slug: "friend" }
        }
      ],
      incoming_requests: [],
      outgoing_requests: []
    }
    const calls = installClient((method, params, context) => {
      if (method === "translate") {
        const messages = (params as { messages: Record<string, unknown> }).messages
        assert.equal(Object.hasOwn(messages, "contacts"), true)
        return {
          contacts: "Contacts Translated",
          "contacts.list": "   ",
          "contacts.accept": "contacts.accept",
          "contacts.incoming": "Incoming Translated",
          "contacts.decline": "",
          "contacts.remove": "Remove Translated",
          "contacts.error": null
        }
      }
      if (method === "contact_list") {
        assert.deepEqual(params, {})
        assert.equal(context, contactContext)
        return contactList
      }
      throw new Error(`Unexpected RPC ${method}`)
    })

    const result = (await contactsRoute.load({
      parent: makeParent({ user: { user_id: 41 } }, ["en", "ja"]),
      locals: contactLocals
    } as never)) as {
      contactLabels: Record<string, string>
      contactList: typeof contactList
    }

    assert.deepEqual(calls.map((call) => call.method).sort(), [
      "contact_list",
      "translate"
    ])
    const translateCall = calls.find((call) => call.method === "translate")
    assert.ok(translateCall)
    assert.equal(translateCall.context, undefined)
    assert.deepEqual((translateCall.params as { locales: string[] }).locales, [
      "en",
      "ja"
    ])
    const messages = (translateCall.params as { messages: Record<string, unknown> })
      .messages
    assert.deepEqual(Object.keys(messages).sort(), [
      "contacts",
      "contacts.accept",
      "contacts.cancel",
      "contacts.decline",
      "contacts.error",
      "contacts.incoming",
      "contacts.incoming-empty",
      "contacts.list",
      "contacts.list-empty",
      "contacts.outgoing",
      "contacts.outgoing-empty",
      "contacts.remove"
    ])
    for (const value of Object.values(messages)) assert.deepEqual(value, {})
    assert.deepEqual(result.contactLabels, {
      contacts: "Contacts Translated",
      list: "Contacts",
      listEmpty: "No contacts yet.",
      incoming: "Incoming Translated",
      incomingEmpty: "No incoming contact requests.",
      outgoing: "Outgoing requests",
      outgoingEmpty: "No outgoing contact requests.",
      accept: "Accept",
      decline: "Decline",
      cancel: "Cancel request",
      remove: "Remove Translated",
      error: "The contact action could not be completed."
    })
    assert.strictEqual(result.contactList, contactList)
  })

  test("load returns English fallback labels when the catalogue is empty", async () => {
    installClient((method) => {
      if (method === "translate") return {}
      if (method === "contact_list") {
        return { contacts: [], incoming_requests: [], outgoing_requests: [] }
      }
      throw new Error(`Unexpected RPC ${method}`)
    })

    const result = (await contactsRoute.load({
      parent: makeParent({ user: { user_id: 41 } }),
      locals: contactLocals
    } as never)) as { contactLabels: Record<string, string> }
    assert.deepEqual(result.contactLabels, {
      contacts: "Contacts",
      list: "Contacts",
      listEmpty: "No contacts yet.",
      incoming: "Incoming requests",
      incomingEmpty: "No incoming contact requests.",
      outgoing: "Outgoing requests",
      outgoingEmpty: "No outgoing contact requests.",
      accept: "Accept",
      decline: "Decline",
      cancel: "Cancel request",
      remove: "Remove",
      error: "The contact action could not be completed."
    })
  })

  test("contact actions reject missing and invalid relation ids before calling Deepwell", async () => {
    const invalidValues = [undefined, "", "abc", "0", "-1", "1.5", "9007199254740992"]
    for (const action of ["accept", "decline", "cancel", "remove"] as const) {
      for (const value of invalidValues) {
        const calls = installClient(() => {
          throw new Error("Unexpected RPC for invalid relation id")
        })
        const fields: Record<string, string> =
          value === undefined ? {} : { relationId: value }
        const result = (await contactsRoute.actions[action](
          actionEvent(fields)
        )) as ActionResult
        assert.equal(result.status, 400)
        assert.deepEqual(result.data, { message: "Invalid contact relation." })
        assert.equal(calls.length, 0)
      }
    }
  })

  test("contact actions forward valid relation ids to the matching RPC", async () => {
    const operations = [
      { action: "accept", method: "contact_request_accept", relationId: 41 },
      { action: "decline", method: "contact_request_decline", relationId: 42 },
      { action: "cancel", method: "contact_request_cancel", relationId: 43 },
      { action: "remove", method: "contact_remove", relationId: 44 }
    ] as const
    for (const { action, method, relationId } of operations) {
      const calls = installClient((calledMethod) => {
        assert.equal(calledMethod, method)
        return method === "contact_request_accept"
          ? {
              relation_id: relationId,
              created_at: "2026-03-01T00:00:00Z",
              user: { user_id: 9, name: "Friend", slug: "friend" }
            }
          : true
      })
      const result = await contactsRoute.actions[action](
        actionEvent({ relationId: String(relationId) })
      )
      assert.deepEqual(result, { contactActionCompleted: true })
      assert.deepEqual(calls, [
        { method, params: { relation_id: relationId }, context: contactContext }
      ])
    }
  })

  test("contact actions map Deepwell failures through failForActionError", async () => {
    const failures = [
      {
        error: Object.assign(new Error("Contact target unavailable"), { code: 4115 }),
        status: 400
      },
      {
        error: Object.assign(new Error("Permission denied"), { code: 3106 }),
        status: 403
      },
      { error: new Error("Transport exploded"), status: 500 }
    ]
    for (const { error, status } of failures) {
      installClient(() => {
        throw error
      })
      const result = (await contactsRoute.actions.accept(
        actionEvent({ relationId: "7" })
      )) as ActionResult
      assert.equal(result.status, status)
      assert.equal(result.data?.message, error.message)
    }
  })
})

describe("DMCA notice helpers", () => {
  const originalArchiveUrl = process.env.WIKIJUMP_DMCA_ARCHIVE_URL

  afterEach(() => {
    if (originalArchiveUrl === undefined) delete process.env.WIKIJUMP_DMCA_ARCHIVE_URL
    else process.env.WIKIJUMP_DMCA_ARCHIVE_URL = originalArchiveUrl
  })

  test("published notices start as a frozen empty list", () => {
    assert.deepEqual(dmca.PUBLISHED_DMCA_NOTICES, [])
    assert.equal(Object.isFrozen(dmca.PUBLISHED_DMCA_NOTICES), true)
  })

  test("resolveDmcaArchiveUrl accepts only absolute https URLs from explicit env", () => {
    assert.equal(dmca.resolveDmcaArchiveUrl({}), null)
    assert.equal(dmca.resolveDmcaArchiveUrl({ WIKIJUMP_DMCA_ARCHIVE_URL: "   " }), null)
    assert.equal(
      dmca.resolveDmcaArchiveUrl({
        WIKIJUMP_DMCA_ARCHIVE_URL: "http://insecure.example/dmca"
      }),
      null
    )
    assert.equal(
      dmca.resolveDmcaArchiveUrl({
        WIKIJUMP_DMCA_ARCHIVE_URL: "ftp://example.test/dmca"
      }),
      null
    )
    assert.equal(
      dmca.resolveDmcaArchiveUrl({ WIKIJUMP_DMCA_ARCHIVE_URL: "not a url" }),
      null
    )
    assert.equal(
      dmca.resolveDmcaArchiveUrl({
        WIKIJUMP_DMCA_ARCHIVE_URL: "  https://Example.test:443/archive?view=redacted  "
      }),
      "https://example.test/archive?view=redacted"
    )
  })

  test("resolveDmcaArchiveUrl defaults to process.env and trims whitespace", () => {
    delete process.env.WIKIJUMP_DMCA_ARCHIVE_URL
    assert.equal(dmca.resolveDmcaArchiveUrl(), null)

    process.env.WIKIJUMP_DMCA_ARCHIVE_URL = "  https://github.com/wikijump/dmca  "
    assert.equal(dmca.resolveDmcaArchiveUrl(), "https://github.com/wikijump/dmca")

    process.env.WIKIJUMP_DMCA_ARCHIVE_URL = "https://github.com/wikijump/dmca/about"
    assert.equal(dmca.resolveDmcaArchiveUrl(), "https://github.com/wikijump/dmca/about")
  })

  test("filterDmcaNotices defaults to all notices sorted newest first without mutating input", () => {
    const inputOrder = notices.map((notice) => notice.id)
    assert.deepEqual(
      dmca.filterDmcaNotices(notices).map((notice) => notice.id),
      newestFirstIds
    )
    assert.deepEqual(dmca.filterDmcaNotices([]), [])
    assert.deepEqual(
      notices.map((notice) => notice.id),
      inputOrder
    )
  })

  test("filterDmcaNotices applies notice type and trimmed case-insensitive queries", () => {
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { noticeType: "takedown" }).map((n) => n.id),
      ["DMCA-2026-004", "DMCA-2026-001"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { noticeType: "all" }).map((n) => n.id),
      newestFirstIds
    )
    assert.deepEqual(
      dmca
        .filterDmcaNotices(notices, { noticeType: "counter-notice", query: "RESTORED" })
        .map((n) => n.id),
      ["DMCA-2026-002"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { query: "  beta  " }).map((n) => n.id),
      ["DMCA-2026-002"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { query: "dmca-2026-003" }).map((n) => n.id),
      ["DMCA-2026-003"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { query: "withdrawn" }).map((n) => n.id),
      ["DMCA-2026-003"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { query: "redacted delta" }).map((n) => n.id),
      ["DMCA-2026-004"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { query: "/alpha" }).map((n) => n.id),
      ["DMCA-2026-001"]
    )
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { noticeType: "retraction", query: "beta" }),
      []
    )
    assert.deepEqual(dmca.filterDmcaNotices(notices, { query: "missing-token" }), [])
    assert.deepEqual(
      dmca.filterDmcaNotices(notices, { query: "   " }).map((n) => n.id),
      newestFirstIds
    )
  })
})
