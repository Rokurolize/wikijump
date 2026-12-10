import assert from "node:assert/strict"
import test from "node:test"

import {
  buildDefaultEchoTranslations,
  shouldUseDefaultEchoLocale,
  translateRequest
} from "../src/lib/server/deepwell/translate-request.ts"

test("strips control characters only from requested messages", () => {
  assert.deepEqual(
    translateRequest(["en"], { "mfa-code": {} }, ["footer-license-unless"]),
    {
      locales: ["en"],
      messages: { "mfa-code": {} },
      strip_message_keys: [],
      allow_missing: true
    }
  )
})

test("keeps a strip key whose message is in the batch", () => {
  const keys = { "footer-license-unless": {}, "login": {} }
  assert.deepEqual(
    translateRequest(["ja", "en"], keys, ["footer-license-unless"]).strip_message_keys,
    ["footer-license-unless"]
  )
})

test("detects the default echo locale when it is the primary locale", () => {
  assert.equal(shouldUseDefaultEchoLocale(["default", "en"]), true)
  assert.equal(shouldUseDefaultEchoLocale(["", " DEFAULT ", "en"]), true)
  assert.equal(shouldUseDefaultEchoLocale(["en", "default"]), false)
  assert.equal(shouldUseDefaultEchoLocale([]), false)
})

test("builds default echo translations mirroring every requested message key", () => {
  const keys = {
    "login": {},
    "footer-license-unless": {},
    "wiki-page-revision-filter.all": {}
  }

  assert.deepEqual(buildDefaultEchoTranslations(keys), {
    "login": "login",
    "footer-license-unless": "footer-license-unless",
    "wiki-page-revision-filter.all": "wiki-page-revision-filter.all"
  })
})
