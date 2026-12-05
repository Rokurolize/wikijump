import assert from "node:assert/strict"
import test from "node:test"

import {
  createWikidotFrameCache,
  wikidotInterwikiFrameCacheKey
} from "../src/lib/server/wikidot-frame-cache.ts"

const frameKey = (overrides: Record<string, unknown> = {}) =>
  wikidotInterwikiFrameCacheKey({
    community: "scp",
    lang: "en",
    pagename: "scp-173",
    preventWikidotBaseStyle: false,
    ...overrides
  })

test("the interwiki frame cache key covers every rendered content field", () => {
  assert.equal(frameKey(), frameKey())

  for (const overrides of [
    { community: "wl" },
    { lang: "jp" },
    { pagename: "scp-174" },
    { preventWikidotBaseStyle: true }
  ]) {
    assert.notEqual(frameKey(overrides), frameKey(), JSON.stringify(overrides))
  }
})

test("the interwiki frame cache key cannot collide across field boundaries", () => {
  assert.notEqual(
    frameKey({ community: "scp", pagename: "en:scp-173:false" }),
    frameKey({ community: "scp:en", pagename: "scp-173:false" })
  )
})

test("cached frame bodies expire after the configured TTL", () => {
  let now = 1_000
  const cache = createWikidotFrameCache({ now: () => now, ttlMs: 1_000 })

  cache.set("frame", "body")
  assert.equal(cache.get("frame"), "body")

  now = 1_999
  assert.equal(cache.get("frame"), "body")

  now = 2_000
  assert.equal(cache.get("frame"), null)
  assert.equal(cache.size(), 0)
})

test("the frame cache evicts the least recently used entry", () => {
  const cache = createWikidotFrameCache({ maxEntries: 2 })

  cache.set("a", "A")
  cache.set("b", "B")
  assert.equal(cache.get("a"), "A")
  cache.set("c", "C")

  assert.equal(cache.get("b"), null)
  assert.equal(cache.get("a"), "A")
  assert.equal(cache.get("c"), "C")
  assert.equal(cache.size(), 2)
})

test("the frame cache reports inserted entries and clears them", () => {
  const cache = createWikidotFrameCache()

  cache.set("one", "1")
  cache.set("two", "2")
  assert.equal(cache.size(), 2)

  cache.clear()
  assert.equal(cache.size(), 0)
  assert.equal(cache.get("one"), null)
})
