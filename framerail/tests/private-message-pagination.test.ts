import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { after, before, test } from "node:test"
import { fileURLToPath } from "node:url"

import { createTestViteServer } from "./vite-test-server.ts"
import {
  MESSAGE_PER_PAGE_OPTIONS,
  messagePageHref,
  parseMessagePagination
} from "../src/lib/private-message-pagination.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let inboxPage: SsrModuleExport
let sentPage: SsrModuleExport
let draftsPage: SsrModuleExport
let loadMessageList: SsrModuleExport
let client: typeof import("../src/lib/server/deepwell/index.ts").client

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ default: inboxPage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/+page.svelte"
  ))
  ;({ default: sentPage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/sent/+page.svelte"
  ))
  ;({ default: draftsPage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/messages/drafts/+page.svelte"
  ))
  ;({ loadMessageList } = await vite.ssrLoadModule("/src/lib/server/load/messages.ts"))
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const labels = {
  "messages": "Messages",
  "inbox": "Inbox",
  "sent": "Sent",
  "private-messages.compose": "Compose message",
  "private-messages.drafts": "Drafts",
  "private-messages.subject": "Subject",
  "private-messages.from": "From",
  "private-messages.to": "To",
  "private-messages.date": "Date",
  "private-messages.inbox-empty": "No received messages.",
  "private-messages.sent-empty": "No sent messages.",
  "private-messages.drafts-empty": "No drafts.",
  "private-messages.page-size": "Messages per page",
  "private-messages.apply": "Apply",
  "private-messages.previous": "Previous",
  "private-messages.next": "Next",
  "private-messages.desktop-notification-title": "New private message"
}

test("message pagination allows exactly 25, 50, 100, and 200 with default 50", () => {
  assert.deepEqual(MESSAGE_PER_PAGE_OPTIONS, [25, 50, 100, 200])
  assert.deepEqual(parseMessagePagination(new URLSearchParams()), {
    page: 1,
    perPage: 50,
    offset: 0
  })
  for (const perPage of MESSAGE_PER_PAGE_OPTIONS) {
    assert.deepEqual(parseMessagePagination(new URLSearchParams(`perPage=${perPage}`)), {
      page: 1,
      perPage,
      offset: 0
    })
  }
})

test("message pagination rejects invalid page and perPage values independently", () => {
  for (const perPage of ["0", "1", "24", "26", "99", "101", "201", "-1", "25.5", "abc"]) {
    assert.equal(
      parseMessagePagination(new URLSearchParams(`perPage=${perPage}`)).perPage,
      50,
      `perPage=${perPage}`
    )
  }
  for (const page of ["0", "-1", "1.5", "abc", ""]) {
    assert.equal(
      parseMessagePagination(new URLSearchParams(`page=${page}`)).page,
      1,
      `page=${page}`
    )
  }
  assert.deepEqual(parseMessagePagination(new URLSearchParams("page=3&perPage=201")), {
    page: 3,
    perPage: 50,
    offset: 100
  })
  assert.deepEqual(parseMessagePagination(new URLSearchParams("page=0&perPage=200")), {
    page: 1,
    perPage: 200,
    offset: 0
  })
})

test("message pagination computes one-indexed boundary offsets", () => {
  assert.deepEqual(parseMessagePagination(new URLSearchParams("page=1&perPage=25")), {
    page: 1,
    perPage: 25,
    offset: 0
  })
  assert.deepEqual(parseMessagePagination(new URLSearchParams("page=2&perPage=25")), {
    page: 2,
    perPage: 25,
    offset: 25
  })
  assert.deepEqual(parseMessagePagination(new URLSearchParams("page=4&perPage=200")), {
    page: 4,
    perPage: 200,
    offset: 600
  })
  assert.equal(messagePageHref("/-/messages", 3, 100), "/-/messages?page=3&perPage=100")
})

test("message list loading forwards parsed offsets and limits for all folders", async () => {
  const parent = async () => ({
    locales: ["en"],
    user_session: { user: { user_id: 1001 } }
  })
  const locals = { requestContext: { sessionToken: "fixture-session" } }
  const originalRequest = client.request.bind(client)
  const calls: { method: string; params: Record<string, unknown> }[] = []
  client.request = async (method: string, params: Record<string, unknown>) => {
    calls.push({ method, params })
    if (method === "translate") return {}
    if (method === "site_block_list") return { blocks: [] }
    if (method === "message_draft_list") {
      return { drafts: [], total: 0, offset: params.offset, limit: params.limit }
    }
    return { messages: [], total: 0, offset: params.offset, limit: params.limit }
  }

  try {
    for (const [folder, method] of [
      ["inbox", "message_inbox_list"],
      ["sent", "message_sent_list"],
      ["drafts", "message_draft_list"]
    ] as const) {
      calls.length = 0
      const result = await loadMessageList(
        parent,
        locals,
        folder,
        new URL(`https://wikijump.test/-/messages?page=2&perPage=100`)
      )
      const listCall = calls.find(({ method: called }) => called === method)
      assert.ok(listCall, `${method} should be called`)
      assert.deepEqual(listCall.params, { offset: 100, limit: 100 })
      assert.deepEqual(result.pagination, { page: 2, perPage: 100, offset: 100 })
    }

    calls.length = 0
    await loadMessageList(
      parent,
      locals,
      "sent",
      new URL("https://wikijump.test/-/messages?page=0&perPage=201")
    )
    const defaultCall = calls.find(({ method }) => method === "message_sent_list")
    assert.deepEqual(defaultCall?.params, { offset: 0, limit: 50 })
  } finally {
    client.request = originalRequest
  }
})

function assertPaginationControls(body: string, baseHref: string) {
  assert.match(body, /<form[^>]*method="GET"[^>]*>/u)
  assert.match(body, new RegExp(`action="${baseHref.replaceAll("/", "\\/")}"`, "u"))
  assert.match(body, /<input[^>]*type="hidden"[^>]*name="page"[^>]*value="1"/u)
  assert.match(body, /<select[^>]*name="perPage"/u)
  for (const option of MESSAGE_PER_PAGE_OPTIONS) {
    assert.match(body, new RegExp(`<option[^>]*value="${option}"`, "u"))
  }
  assert.match(body, />Apply<\/button>/u)
}

test("inbox and sent render no-JS pagination controls preserving perPage", () => {
  for (const [component, baseHref, emptyLabel] of [
    [inboxPage, "/-/messages", "No received messages."],
    [sentPage, "/-/messages/sent", "No sent messages."]
  ] as const) {
    const body = render(component, {
      props: {
        data: {
          internationalization: labels,
          user_session: { user: { desktop_notifications_enabled: false } },
          list: { messages: [], total: 150 },
          pagination: { page: 2, perPage: 50, offset: 50 },
          siteBlocks: { blocks: [] }
        },
        form: null
      }
    }).body

    assertPaginationControls(body, baseHref)
    assert.match(
      body,
      new RegExp(`href="${baseHref.replaceAll("/", "\\/")}\\?page=1&amp;perPage=50"`, "u")
    )
    assert.match(
      body,
      new RegExp(`href="${baseHref.replaceAll("/", "\\/")}\\?page=3&amp;perPage=50"`, "u")
    )
    assert.match(body, new RegExp(emptyLabel, "u"))
  }
})

test("drafts render no-JS pagination controls preserving perPage", () => {
  const body = render(draftsPage, {
    props: {
      data: {
        internationalization: labels,
        list: { drafts: [], total: 26 },
        pagination: { page: 1, perPage: 25, offset: 0 }
      }
    }
  }).body

  assertPaginationControls(body, "/-/messages/drafts")
  assert.doesNotMatch(body, /page=0&amp;perPage=25/u)
  assert.match(body, /href="\/-\/messages\/drafts\?page=2&amp;perPage=25"/u)
  assert.match(body, /value="25"[^>]*selected|selected[^>]*value="25"/u)
})
