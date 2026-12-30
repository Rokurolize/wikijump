import assert from "node:assert/strict"
import test from "node:test"

import {
  createPageWikitextLoader,
  pageWikitextKey,
  type PageWikitextKey,
  type PageWikitextKeyString
} from "../src/lib/page-wikitext-loader.ts"

const key: PageWikitextKey = { siteId: 1, pageId: 2, revisionNumber: 3 }

test("pageWikitextKey creates a stable revision cache key", () => {
  assert.equal(pageWikitextKey(key), "1:2:3")
})

test("loader caches a successful source and deduplicates in-flight requests", async () => {
  let calls = 0
  let resolveRequest: ((source: string) => void) | undefined
  const loader = createPageWikitextLoader({
    fetchRevision: async () => {
      calls += 1
      return new Promise<string>((resolve) => {
        resolveRequest = resolve
      })
    },
    currentKey: () => "1:2:3"
  })

  const first = loader.ensure(key)
  const second = loader.ensure(key)
  assert.strictEqual(first, second)
  assert.equal(calls, 1)
  resolveRequest?.("source")
  assert.equal(await first, "source")
  assert.equal(loader.cached(key), "source")
  assert.equal(await loader.ensure(key), "source")
  assert.equal(calls, 1)
})

test("loader avoids caching a response for a stale navigation", async () => {
  let activeKey: PageWikitextKeyString = "1:2:3"
  const loader = createPageWikitextLoader({
    fetchRevision: async () => "stale source",
    currentKey: () => activeKey
  })

  activeKey = "1:2:4"
  assert.equal(await loader.ensure(key), "stale source")
  assert.equal(loader.cached(key), undefined)
})

test("loader caches without a navigation guard and clears cached values", async () => {
  const loader = createPageWikitextLoader({ fetchRevision: async () => "source" })
  assert.equal(await loader.ensure(key), "source")
  assert.equal(loader.cached(key), "source")
  loader.clear()
  assert.equal(loader.cached(key), undefined)
})

test("loader removes rejected requests so a later attempt can retry", async () => {
  let calls = 0
  const loader = createPageWikitextLoader({
    fetchRevision: async () => {
      calls += 1
      if (calls === 1) throw new Error("expired session")
      return "retried source"
    },
    currentKey: () => "1:2:3"
  })

  await assert.rejects(loader.ensure(key), /expired session/)
  assert.equal(await loader.ensure(key), "retried source")
  assert.equal(calls, 2)
})
