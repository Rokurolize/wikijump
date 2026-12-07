import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { after, before, test } from "node:test"
import { fileURLToPath } from "node:url"

import { pageActionEvent, startPageActionHarness } from "./page-action-test-harness.ts"

// The browser suite also collects tests/*.spec.ts, so only register these
// node:test cases when node's test runner owns the file.
const nodeTestRunnerOwnsFile =
  process.env.NODE_TEST_CONTEXT !== undefined ||
  process.argv[1] === fileURLToPath(import.meta.url)
const nodeTest = nodeTestRunnerOwnsFile ? test : test.skip

const votePaneSourceUrl = new URL(
  "../src/routes/(app)/[slug]/[...extra]/VotePane.svelte",
  import.meta.url
)

const SITE_ID = 17
const SESSION_TOKEN = "vote-current-session"
const TRUSTED_CONTEXT = {
  siteId: SITE_ID,
  page: "main",
  sessionToken: SESSION_TOKEN
}
const VOTE = {
  page_vote_id: 5,
  created_at: "2026-10-10T00:00:00Z",
  deleted_at: null,
  disabled_at: null,
  disabled_by: null,
  from_wikidot: false,
  page_id: 42,
  user_id: 91,
  rating_system: "points",
  value: 1
}

let client: any
let actions: any
let closeHarness: any
let originalClientRequest: any

before(async () => {
  const harness = await startPageActionHarness()
  client = harness.client
  actions = harness.actions
  closeHarness = () => harness.close()
  originalClientRequest = client.request
})

after(async () => {
  await closeHarness?.()
})

const installedSession = () => ({
  session_token: SESSION_TOKEN,
  user_id: 91,
  created_at: "2026-08-10T00:00:00Z",
  expires_at: "2026-08-11T00:00:00Z",
  ip_address: "192.0.2.91",
  user_agent: "page vote current vote test",
  restricted: false
})

const requestEvent = (action: any, overrides: any = {}) =>
  pageActionEvent({
    action,
    siteId: SITE_ID,
    sessionToken: SESSION_TOKEN,
    requestContext: { ...TRUSTED_CONTEXT },
    ...overrides
  } as any)

nodeTest(
  "voteCurrent reads the session user's existing vote through the trusted route context",
  async () => {
    const calls: any[] = []
    client.request = async (method: any, params: any, context: any) => {
      calls.push({ method, params, context })
      if (method === "session_get") return installedSession()
      if (method === "vote_get") return VOTE
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const result = await actions.voteCurrent(
      requestEvent("voteCurrent", { body: { pageId: 42, siteId: SITE_ID } })
    )

    assert.deepEqual(result, { res: VOTE })
    assert.deepEqual(
      calls.map(({ method }) => method),
      ["session_get", "vote_get"]
    )
    assert.deepEqual(calls[1].params, { page_id: 42, user_id: 91 })
    assert.deepEqual(calls[1].context, TRUSTED_CONTEXT)

    calls.length = 0
    const spoofed = await actions.voteCurrent(
      requestEvent("voteCurrent", { body: { pageId: 42, siteId: SITE_ID + 1 } })
    )
    assert.equal(spoofed.status, 403)
    assert.deepEqual(calls, [])
  }
)

nodeTest("voteCurrent exposes no marker for anonymous viewers", async () => {
  const calls: any[] = []
  client.request = async (method: any, params: any, context: any) => {
    calls.push({ method, params, context })
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await actions.voteCurrent(
    pageActionEvent({
      action: "voteCurrent",
      siteId: SITE_ID,
      body: { pageId: 42, siteId: SITE_ID },
      requestContext: { siteId: SITE_ID, page: "main" }
    })
  )

  assert.deepEqual(result, { res: null })
  assert.deepEqual(calls, [])
})

nodeTest(
  "voteCurrent serializes vote_get as a JSON-RPC request carrying the session",
  async (t) => {
    const previousToken = process.env.DEEPWELL_RPC_TOKEN
    const originalFetch = globalThis.fetch
    const requests: any[] = []
    process.env.DEEPWELL_RPC_TOKEN = "0".repeat(64)
    client.request = originalClientRequest
    t.after(() => {
      globalThis.fetch = originalFetch
      if (previousToken === undefined) delete process.env.DEEPWELL_RPC_TOKEN
      else process.env.DEEPWELL_RPC_TOKEN = previousToken
    })

    globalThis.fetch = async (url, init) => {
      const request = JSON.parse(String(init?.body))
      requests.push({ url, headers: new Headers(init?.headers), request })
      const result =
        request.method === "session_get"
          ? installedSession()
          : request.method === "vote_get"
            ? VOTE
            : undefined
      if (result === undefined) {
        throw new Error(`Unexpected Deepwell method ${request.method}`)
      }
      return new Response(JSON.stringify({ jsonrpc: "2.0", id: request.id, result }), {
        status: 200,
        headers: { "content-type": "application/json" }
      })
    }

    const result = await actions.voteCurrent(
      requestEvent("voteCurrent", { body: { pageId: 42, siteId: SITE_ID } })
    )

    assert.deepEqual(result, { res: VOTE })
    assert.deepEqual(
      requests.map(({ request }) => request.method),
      ["session_get", "vote_get"]
    )
    const voteRequest = requests[1]
    assert.equal(new URL(voteRequest.url).pathname, "/jsonrpc")
    assert.equal(voteRequest.request.jsonrpc, "2.0")
    assert.deepEqual(voteRequest.request.params, { page_id: 42, user_id: 91 })
    assert.equal(voteRequest.headers.get("authorization"), `Bearer ${"0".repeat(64)}`)
    assert.equal(voteRequest.headers.get("X-Deepwell-Session-Token"), SESSION_TOKEN)
    assert.equal(voteRequest.headers.get("X-Deepwell-Site-Id"), String(SITE_ID))
    assert.equal(voteRequest.headers.get("X-Deepwell-Page"), "main")
  }
)

nodeTest("VotePane marks the stored vote on every rating control", async () => {
  const source = await readFile(votePaneSourceUrl, "utf8")

  assert.match(source, /fetch\(`\?\/voteCurrent`/u)
  assert.match(source, /aria-pressed=\{currentVote === 1\}/u)
  assert.match(source, /aria-pressed=\{currentVote === -1\}/u)
  assert.match(source, /aria-pressed=\{currentVote === index \+ 1\}/u)
  assert.match(source, /aria-pressed=\{currentVote === value\}/u)
  assert.match(source, /class:voted=\{currentVote === 1\}/u)
  assert.match(source, /class:voted=\{currentVote === -1\}/u)
  assert.match(source, /currentVote = result\.data\?\.res\?\.value \?\? value/u)
  assert.match(source, /currentVote = undefined/u)
})
