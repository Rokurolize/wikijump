import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let messagesModule: typeof import("../src/lib/server/load/messages.ts")

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  messagesModule = (await vite.ssrLoadModule(
    "/src/lib/server/load/messages.ts"
  )) as typeof import("../src/lib/server/load/messages.ts")
})

after(async () => {
  await vite.close()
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
