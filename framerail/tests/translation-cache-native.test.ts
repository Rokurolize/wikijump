import assert from "node:assert/strict"
import test from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

registerNodeTestModuleHooks()
const { clearTranslationCache, translate, translationCacheStats } =
  await import("../src/lib/server/deepwell/translate.ts")
const { client } = await import("../src/lib/server/deepwell/index.ts")

test("translate echoes default locale labels without an RPC", async () => {
  let calls = 0
  const original = Reflect.get(client, "request") as typeof client.request
  client.request = async () => {
    calls += 1
    return {}
  }
  try {
    clearTranslationCache()
    assert.deepEqual(
      await translate(["default"], {
        login: {},
        "footer-license-unless": { license: "x" }
      }),
      { login: "login", "footer-license-unless": "footer-license-unless" }
    )
    assert.equal(calls, 0)
    assert.deepEqual(translationCacheStats(), { entries: 0, bytes: 0 })
  } finally {
    client.request = original
  }
})

test("translate caches structural keys, refreshes dynamic keys, and resets on a new transport", async () => {
  const calls: { messages: Record<string, unknown>; strip: string[] }[] = []
  const original = Reflect.get(client, "request") as typeof client.request
  let includeLogin = true
  client.request = async (_method, params) => {
    const request = params as {
      messages: Record<string, unknown>
      strip_message_keys: string[]
    }
    calls.push({ messages: request.messages, strip: request.strip_message_keys })
    const response: Record<string, unknown> = {}
    for (const key of Object.keys(request.messages)) {
      if (key === "login" && includeLogin) response.login = "Login"
      else if (key === "footer-license-unless") response[key] = "Footer"
      else if (key === "mfa-code") {
        response[key] = (request.messages[key] as { code: string }).code
      }
    }
    return response
  }

  try {
    clearTranslationCache()
    const first = await translate(["ja", "en"], {
      login: {},
      "footer-license-unless": { license: "CC" }
    } as never)
    assert.equal(first.login, "Login")
    assert.equal(first["footer-license-unless"], "Footer")
    assert.equal(translationCacheStats().entries, 1)

    const second = await translate(["ja", "en"], {
      login: {},
      "footer-license-unless": { license: "CC0" }
    } as never)
    assert.equal(second.login, "Login")
    assert.equal(second["footer-license-unless"], "Footer")
    assert.deepEqual(Object.keys(calls.at(-1)?.messages ?? {}), ["footer-license-unless"])
    assert.deepEqual(calls.at(-1)?.strip, ["footer-license-unless"])

    const cached = await translate(["ja", "en"], { login: {} } as never)
    assert.equal(cached.login, "Login")
    assert.equal(calls.length, 2)

    includeLogin = false
    clearTranslationCache()
    const partial = await translate(["ja", "en"], {
      login: {},
      "footer-license-unless": {}
    } as never)
    assert.equal(partial.login, undefined)
    assert.equal(partial["footer-license-unless"], "Footer")
    assert.equal(translationCacheStats().entries, 1)

    clearTranslationCache()
    const dynamicOnly = await translate(["ja", "en"], {
      "mfa-code": { code: "1234" }
    } as never)
    assert.equal(dynamicOnly["mfa-code"], "1234")
    assert.equal(translationCacheStats().entries, 0)

    includeLogin = true
    assert.equal((await translate(["ja", "en"], { login: {} } as never)).login, "Login")
    assert.equal(translationCacheStats().entries, 1)
    client.request = async () => ({ login: "New Login" })
    assert.equal(
      (await translate(["ja", "en"], { login: {} } as never)).login,
      "New Login"
    )
  } finally {
    client.request = original
    clearTranslationCache()
  }
})

test("translate caches the static forum permalink confirmation across thread views", async () => {
  let calls = 0
  const original = Reflect.get(client, "request") as typeof client.request
  client.request = async () => {
    calls += 1
    return { "forum-post-permalink-copied": "Copied post link to clipboard." }
  }
  try {
    clearTranslationCache()
    const first = await translate(["ja", "en"], {
      "forum-post-permalink-copied": {}
    })
    const second = await translate(["ja", "en"], {
      "forum-post-permalink-copied": {}
    })
    assert.deepEqual(first, {
      "forum-post-permalink-copied": "Copied post link to clipboard."
    })
    assert.deepEqual(second, first)
    assert.equal(calls, 1)
  } finally {
    client.request = original
    clearTranslationCache()
  }
})
