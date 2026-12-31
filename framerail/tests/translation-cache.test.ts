import assert from "node:assert/strict"
import { after, before, test } from "node:test"
import { fileURLToPath } from "node:url"
import type { SsrModuleExport } from "./test-types.ts"

import {
  createTranslationCache,
  dynamicTranslationKeys,
  staticTranslationKeys,
  translationCacheKey
} from "../src/lib/server/deepwell/translate-cache.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let translator: SsrModuleExport
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  translator = await vite.ssrLoadModule("/src/lib/server/deepwell/translate.ts")
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

test("translation cache keys are stable and separate structural and dynamic keys", () => {
  const first = translationCacheKey(
    ["ja", "en"],
    { login: {}, "footer-license-unless": { license_url: "https://example.test" } },
    []
  )
  const second = translationCacheKey(
    ["ja", "en"],
    { "footer-license-unless": { license_url: "https://example.test" }, login: {} },
    []
  )
  assert.equal(first, second)
  assert.notEqual(
    first,
    translationCacheKey(
      ["ja", "en"],
      { login: {}, "footer-license-unless": { license_url: "https://example.test" } },
      [],
      "admin-site"
    )
  )
  assert.deepEqual(staticTranslationKeys({ login: {}, "mfa-code": { code: "1234" } }), {
    login: {}
  })
  assert.deepEqual(dynamicTranslationKeys({ login: {}, "mfa-code": { code: "1234" } }), {
    "mfa-code": { code: "1234" }
  })
})

test("translation cache applies TTL and oldest-entry eviction", () => {
  let now = 0
  const cache = createTranslationCache({
    maxEntries: 2,
    maxBytes: 1000,
    ttlMs: 10,
    now: () => now
  })
  cache.set("first", { login: "ログイン" })
  cache.set("second", { save: "保存" })
  assert.deepEqual(cache.get("first"), { login: "ログイン" })
  cache.set("third", { cancel: "キャンセル" })
  assert.equal(cache.get("second"), undefined)
  assert.deepEqual(cache.get("first"), { login: "ログイン" })
  now = 11
  assert.equal(cache.get("first"), undefined)
  assert.deepEqual(cache.stats(), { entries: 1, bytes: 28 })
})

test("translation cache rejects an entry larger than its byte budget", () => {
  const cache = createTranslationCache({ maxBytes: 4 })
  assert.equal(cache.set("large", { login: "ログイン" }), false)
  assert.equal(cache.get("large"), undefined)
  assert.deepEqual(cache.stats(), { entries: 0, bytes: 0 })
})

test("translation cache clear releases every entry and byte", () => {
  const cache = createTranslationCache()
  cache.set("login", { login: "ログイン" })
  assert.deepEqual(cache.stats(), { entries: 1, bytes: 24 })
  cache.clear()
  assert.deepEqual(cache.stats(), { entries: 0, bytes: 0 })
})

test("translate reuses structural labels while fetching dynamic labels per request", async () => {
  const calls: { method: string; messages: Record<string, unknown> }[] = []
  translator.clearTranslationCache()
  client.request = async (method, params) => {
    const request = params as { messages: Record<string, unknown> }
    calls.push({ method, messages: request.messages })
    return {
      login: "Localized login",
      "footer-license-unless": "Localized footer"
    }
  }

  const first = await translator.translate(["ja", "en"], {
    login: {},
    "footer-license-unless": { license: "CC BY-SA" }
  } as never)
  const second = await translator.translate(["ja", "en"], {
    login: {},
    "footer-license-unless": { license: "CC0" }
  } as never)
  const third = await translator.translate(["ja", "en"], { login: {} } as never)

  assert.equal(first.login, "Localized login")
  assert.equal(second.login, "Localized login")
  assert.equal(third.login, "Localized login")
  assert.equal(calls.length, 2)
  assert.deepEqual(Object.keys(calls[0].messages), ["login", "footer-license-unless"])
  assert.deepEqual(Object.keys(calls[1].messages), ["footer-license-unless"])
})
