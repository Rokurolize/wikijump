import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createJiti } from "jiti"

const root = fileURLToPath(new URL("..", import.meta.url))
let previousWorkingDirectory: string
let messagesModule: typeof import("../src/lib/server/load/messages.ts")

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  messagesModule = await createJiti(import.meta.url, {
    alias: { $lib: fileURLToPath(new URL("../src/lib", import.meta.url)) }
  }).import<typeof import("../src/lib/server/load/messages.ts")>(
    "../src/lib/server/load/messages.ts"
  )
})

after(() => process.chdir(previousWorkingDirectory))

const input = {
  draftId: "",
  composeKey: "valid-compose-key",
  recipientsText: "recipient",
  subject: "subject",
  wikitext: "body",
  replyTo: null,
  locale: "en"
}

test("composeDraftSession retires expired idle entries before creating a session", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const realNow = Date.now
  let now = realNow()
  Date.now = () => now
  try {
    await messagesModule.withComposeDraftSessionForTest(
      "expired-entry",
      async () => undefined
    )
    now += 10 * 60 * 1000
    await messagesModule.withComposeDraftSessionForTest(
      "new-entry",
      async () => undefined
    )
    assert.equal(messagesModule.composeDraftSessionCountForTest(), 1)
    messagesModule.retireIdleComposeDraftSessionsForTest()
    assert.equal(messagesModule.composeDraftSessionCountForTest(), 1)
  } finally {
    Date.now = realNow
  }
  messagesModule.resetComposeDraftSessionsForTest()
})

test("composeDraftSession evicts a recent idle entry at the session limit", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  for (let index = 0; index < 1024; index += 1) {
    await messagesModule.withComposeDraftSessionForTest(
      `idle-${index}`,
      async () => undefined
    )
  }
  await messagesModule.withComposeDraftSessionForTest("new-entry", async () => undefined)
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 1024)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("compose draft sessions stay capped when every entry is active", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const pending = new Promise<void>(() => undefined)
  for (let index = 0; index < 1024; index += 1) {
    void messagesModule.withComposeDraftSessionForTest(
      `active-${index}`,
      async () => pending
    )
  }
  await assert.rejects(
    messagesModule.withComposeDraftSessionForTest("overflow", async () => undefined),
    /Too many active compose sessions/
  )
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 1024)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("runComposeAction returns 503 when every session is active", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const pending = new Promise<void>(() => undefined)
  for (let index = 0; index < 1024; index += 1) {
    void messagesModule.withComposeDraftSessionForTest(
      `active-${index}`,
      async () => pending
    )
  }

  const result = await messagesModule.runComposeActionForTest(
    { cookies: { get: () => "session-token" } } as never,
    input,
    async () => "unexpected"
  )
  assert.equal((result as { status?: number }).status, 503)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("runComposeAction propagates non-limit errors with a valid session key", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  await assert.rejects(
    messagesModule.runComposeActionForTest(
      { cookies: { get: () => "session-token" } } as never,
      input,
      async () => {
        throw new Error("compose operation failed")
      }
    ),
    /compose operation failed/
  )
  messagesModule.resetComposeDraftSessionsForTest()
})

test("runComposeAction bypasses draft serialization without a session token", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const result = await messagesModule.runComposeActionForTest(
    { cookies: { get: () => undefined } } as never,
    { ...input, composeKey: "" },
    async (session) => session
  )
  assert.equal(result, undefined)
})
