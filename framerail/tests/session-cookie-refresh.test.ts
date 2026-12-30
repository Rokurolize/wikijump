import type { Cookies } from "@sveltejs/kit"
import assert from "node:assert/strict"
import { after, before, beforeEach, test } from "node:test"
import { fileURLToPath } from "node:url"

import { createTestViteServer } from "./vite-test-server.ts"

const REQUEST_URL = "https://custom.example/page"
const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let getSession: typeof import("../src/lib/server/auth/get-session.ts")
let sessionCookie: typeof import("../src/lib/server/auth/session-cookie.ts")
let writes: { kind: string; name?: string; value?: string; expires?: string }[]

const jar = new Map<string, string>()

const cookies = {
  get: (name: string) => jar.get(name),
  set: (name: string, value: string, options: { expires: Date }) => {
    jar.set(name, value)
    writes.push({ kind: "set", name, value, expires: options.expires.toISOString() })
  },
  delete: (name: string) => {
    jar.delete(name)
    writes.push({ kind: "delete", name })
  }
} as unknown as Cookies

const isoFromNow = (milliseconds: number) =>
  new Date(Date.now() + milliseconds).toISOString()

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ client } = (await vite.ssrLoadModule(
    "/src/lib/server/deepwell/index.ts"
  )) as typeof import("../src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  getSession = (await vite.ssrLoadModule(
    "/src/lib/server/auth/get-session.ts"
  )) as typeof getSession
  sessionCookie = (await vite.ssrLoadModule(
    "/src/lib/server/auth/session-cookie.ts"
  )) as typeof sessionCookie
})

beforeEach(() => {
  writes = []
  jar.clear()
  jar.set("wikijump_token", "wj:session")
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

test("only a future expiry refreshes the session cookie", () => {
  const { refreshedSessionCookieExpiry } = sessionCookie
  const expiresAt = "2026-12-30T00:00:00.000Z"
  const expiry = Date.parse(expiresAt)
  assert.equal(refreshedSessionCookieExpiry(expiresAt, expiry - 1), expiresAt)
  assert.equal(refreshedSessionCookieExpiry(expiresAt, expiry), undefined)
  assert.equal(refreshedSessionCookieExpiry("not a date", expiry), undefined)
})

test("a valid session carries its current expiry onto the cookie", async () => {
  const expiresAt = isoFromNow(60_000)
  client.request = async () => ({ expires_at: expiresAt })
  assert.equal(
    await getSession.resolveCookieSessionToken(cookies, REQUEST_URL),
    "wj:session"
  )
  assert.deepEqual(writes, [
    { kind: "set", name: "wikijump_token", value: "wj:session", expires: expiresAt },
    {
      kind: "set",
      name: "wikijump_token_expiry",
      value: expiresAt,
      expires: expiresAt
    }
  ])
})

test("a session already in sync with the browser cookie writes nothing", async () => {
  const expiresAt = isoFromNow(60_000)
  jar.set("wikijump_token_expiry", expiresAt)
  client.request = async () => ({ expires_at: expiresAt })
  assert.equal(
    await getSession.resolveCookieSessionToken(cookies, REQUEST_URL),
    "wj:session"
  )
  assert.deepEqual(writes, [])
})

test("a stale expiry companion re-syncs the cookie pair", async () => {
  const expiresAt = isoFromNow(60_000)
  jar.set("wikijump_token_expiry", isoFromNow(30_000))
  client.request = async () => ({ expires_at: expiresAt })
  assert.equal(
    await getSession.resolveCookieSessionToken(cookies, REQUEST_URL),
    "wj:session"
  )
  assert.deepEqual(writes, [
    { kind: "set", name: "wikijump_token", value: "wj:session", expires: expiresAt },
    {
      kind: "set",
      name: "wikijump_token_expiry",
      value: expiresAt,
      expires: expiresAt
    }
  ])
})

test("a clock-skewed expiry leaves the cookie alone", async () => {
  client.request = async () => ({ expires_at: isoFromNow(-60_000) })
  assert.equal(
    await getSession.resolveCookieSessionToken(cookies, REQUEST_URL),
    "wj:session"
  )
  assert.deepEqual(writes, [])
})

test("an expired session still clears the cookie", async () => {
  client.request = async () => null
  assert.equal(
    await getSession.resolveCookieSessionToken(cookies, REQUEST_URL),
    undefined
  )
  assert.deepEqual(writes, [
    { kind: "delete", name: "wikijump_token" },
    { kind: "delete", name: "wikijump_token_expiry" }
  ])
})
