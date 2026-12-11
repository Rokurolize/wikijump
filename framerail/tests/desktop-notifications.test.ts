import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { after, before, test } from "node:test"
import { fileURLToPath } from "node:url"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let decideInboxDesktopNotifications: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ decideInboxDesktopNotifications } = await vite.ssrLoadModule(
    "/src/lib/desktop-notifications.ts"
  ))
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const unreadInboxMessage = {
  record_id: "msg-1",
  subject: "Hello",
  sender_name: "alice",
  flag_read: false,
  flag_inbox: true
}

test("opted out preference never fires", () => {
  const decision = decideInboxDesktopNotifications({
    enabled: false,
    permission: "granted",
    messages: [unreadInboxMessage],
    seenRecordIds: new Set<string>(),
    initialized: true
  })
  assert.deepEqual(decision.notify, [])
  assert.equal(decision.nextInitialized, true)
  assert.equal(decision.nextSeenRecordIds.has("msg-1"), true)
})

test("permission not granted never fires", () => {
  const decision = decideInboxDesktopNotifications({
    enabled: true,
    permission: "denied",
    messages: [unreadInboxMessage],
    seenRecordIds: new Set<string>(),
    initialized: true
  })
  assert.deepEqual(decision.notify, [])
  assert.equal(decision.nextSeenRecordIds.has("msg-1"), true)
})

test("initial load seeds seen messages without firing", () => {
  const decision = decideInboxDesktopNotifications({
    enabled: true,
    permission: "granted",
    messages: [unreadInboxMessage],
    seenRecordIds: new Set<string>(),
    initialized: false
  })
  assert.deepEqual(decision.notify, [])
  assert.equal(decision.nextInitialized, true)
  assert.equal(decision.nextSeenRecordIds.has("msg-1"), true)
})

test("genuine arrival fires once for an unseen unread inbox message", () => {
  const first = decideInboxDesktopNotifications({
    enabled: true,
    permission: "granted",
    messages: [unreadInboxMessage],
    seenRecordIds: new Set<string>(),
    initialized: true
  })
  assert.equal(first.notify.length, 1)
  assert.equal(first.notify[0].record_id, "msg-1")

  const second = decideInboxDesktopNotifications({
    enabled: true,
    permission: "granted",
    messages: [unreadInboxMessage],
    seenRecordIds: first.nextSeenRecordIds,
    initialized: first.nextInitialized
  })
  assert.deepEqual(second.notify, [])
})

test("read or non-inbox messages do not fire", () => {
  const decision = decideInboxDesktopNotifications({
    enabled: true,
    permission: "granted",
    messages: [
      { ...unreadInboxMessage, record_id: "read", flag_read: true },
      { ...unreadInboxMessage, record_id: "sent", flag_inbox: false }
    ],
    seenRecordIds: new Set<string>(),
    initialized: true
  })
  assert.deepEqual(decision.notify, [])
})

test("badge-only and muted display modes suppress desktop popups while tracking seen messages", () => {
  for (const displayMode of ["badge-only", "muted"] as const) {
    const decision = decideInboxDesktopNotifications({
      enabled: true,
      displayMode,
      permission: "granted",
      messages: [unreadInboxMessage],
      seenRecordIds: new Set<string>(),
      initialized: true
    })
    assert.deepEqual(decision.notify, [])
    assert.equal(decision.nextSeenRecordIds.has("msg-1"), true)
  }

  const subtle = decideInboxDesktopNotifications({
    enabled: true,
    displayMode: "subtle",
    permission: "granted",
    messages: [unreadInboxMessage],
    seenRecordIds: new Set<string>(),
    initialized: true
  })
  assert.equal(subtle.notify.length, 1)
})
