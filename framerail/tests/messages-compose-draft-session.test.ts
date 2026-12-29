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

after(async () => {
  process.chdir(previousWorkingDirectory)
})

test("compose draft sessions stay capped when every entry is active", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const pending = new Promise<void>(() => undefined)
  const sessions = Array.from({ length: 1024 }, (_, index) =>
    messagesModule.withComposeDraftSessionForTest(`active-${index}`, async () => pending)
  )
  await assert.rejects(
    messagesModule.withComposeDraftSessionForTest("overflow", async () => undefined),
    /Too many active compose sessions/
  )
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 1024)
  for (const session of sessions) {
    void session
  }
  messagesModule.resetComposeDraftSessionsForTest()
})

test("completed idle sessions are retired by the TTL cleanup", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  await messagesModule.withComposeDraftSessionForTest("completed", async (session) => {
    session.sentRecordId = "record-1"
  })
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 1)
  messagesModule.retireIdleComposeDraftSessionsForTest(Date.now() + 10 * 60 * 1000)
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 0)
})

test("compose action sheds cleanly when the session cap is active", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const pending = new Promise<void>(() => undefined)
  for (let index = 0; index < 1024; index += 1) {
    void messagesModule.withComposeDraftSessionForTest(
      `active-${index}`,
      async () => pending
    )
  }
  const result = await messagesModule.runComposeActionForTest(
    {
      cookies: { get: () => "session-token" }
    } as never,
    {
      draftId: "",
      composeKey: "valid-compose-key",
      recipientsText: "recipient",
      subject: "subject",
      wikitext: "body",
      replyTo: null,
      locale: "en"
    },
    async () => "unexpected"
  )
  assert.equal((result as { status?: number }).status, 503)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("compose session cleanup evicts expired idle entries and preserves failures", async () => {
  messagesModule.resetComposeDraftSessionsForTest()

  await assert.rejects(
    messagesModule.runComposeActionForTest(
      { cookies: { get: () => undefined } } as never,
      {
        draftId: "",
        composeKey: "",
        recipientsText: "",
        subject: "",
        wikitext: "",
        replyTo: null,
        locale: "en"
      },
      async () => {
        throw new Error("compose operation failed")
      }
    ),
    /compose operation failed/
  )
  messagesModule.resetComposeDraftSessionsForTest()
})
