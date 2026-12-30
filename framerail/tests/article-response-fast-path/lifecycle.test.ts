import { strict as assert } from "node:assert"
import test from "node:test"
import type { IncomingMessage, ServerResponse } from "node:http"

import {
  ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS,
  createMemoryArticleResponseCacheStore
} from "../../src/lib/server/cache/article-response/index.ts"
import {
  createCountingStore,
  createFastPathFenceBackedStores,
  createFastPathFixtureStore,
  fastPathHeaders,
  fetch as rawFetch,
  largeHtmlBody,
  seedFastPathStoreEntry,
  withServer
} from "./helpers.ts"
import type { FastPathOptions } from "./helpers.ts"
import { readArticleResponseFastPathEntryFromStores } from "../../article-response-fast-path.ts"

type PreparedReplayCache = NonNullable<FastPathOptions["preparedReplayCache"]>
type PreparedReplayEntry = NonNullable<ReturnType<PreparedReplayCache["get"]>>

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

const createRecordingPreparedReplayCache = () => {
  const entries = new Map<string, PreparedReplayEntry>()
  let getCalls = 0
  let insertCalls = 0
  const cache: PreparedReplayCache = {
    get(key) {
      getCalls += 1
      return entries.get(key) ?? null
    },
    insert(key, value) {
      insertCalls += 1
      entries.set(key, value)
      return true
    }
  }
  return { cache, getCalls: () => getCalls, insertCalls: () => insertCalls }
}

test("article response fast path local hot cache entries expire by TTL", async () => {
  const stores = await createFastPathFixtureStore()
  const tokenStore = createCountingStore(stores.tokenStore)
  const responseStore = createCountingStore(stores.responseStore)
  let now = 0

  await withServer(
    { responseStore, tokenStore },
    async ({ baseUrl, handlerCalls }) => {
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      assert.equal(
        await first.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
      assert.equal(tokenStore.getCalls(), 1)
      assert.equal(responseStore.getCalls(), 1)

      now = 9
      const stillFresh = await rawFetch(`${baseUrl}/scp-173`, {
        headers: fastPathHeaders
      })
      assert.equal(stillFresh.status, 200)
      assert.equal(
        await stillFresh.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
      assert.equal(tokenStore.mgetCalls(), 2)
      assert.equal(tokenStore.getCalls(), 1)
      assert.equal(responseStore.getCalls(), 1)

      now = 11
      const expired = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(expired.status, 200)
      assert.equal(
        await expired.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
      assert.equal(handlerCalls(), 0)
      assert.equal(tokenStore.mgetCalls(), 3)
      assert.equal(tokenStore.getCalls(), 2)
      assert.equal(responseStore.getCalls(), 2)
    },
    { localHotCacheOptions: { ttlMs: 10, now: () => now } }
  )
})

test("article response fast path local hot cache evicts least recently used entries and oversized entries", async () => {
  const stores = await createFastPathFixtureStore()
  await seedFastPathStoreEntry(stores, {
    route: { slug: "scp-174", extra: "" },
    deepwellArticlePageCacheKey:
      "deepwell:article-view:page:v1:site=6000005:page=174:rev=9:updated=123:permission=site=11,user=13:body=bb",
    body: "<!doctype html><html><body>cached article 174</body></html>"
  })
  await seedFastPathStoreEntry(stores, {
    route: { slug: "scp-175", extra: "" },
    deepwellArticlePageCacheKey:
      "deepwell:article-view:page:v1:site=6000005:page=175:rev=9:updated=123:permission=site=11,user=13:body=cc",
    body: "<!doctype html><html><body>cached article 175</body></html>"
  })
  const tokenStore = createCountingStore(stores.tokenStore)
  const responseStore = createCountingStore(stores.responseStore)

  await withServer(
    { responseStore, tokenStore },
    async ({ baseUrl }) => {
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      assert.equal(
        await first.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )

      const second = await rawFetch(`${baseUrl}/scp-174`, { headers: fastPathHeaders })
      assert.equal(second.status, 200)
      assert.equal(
        await second.text(),
        "<!doctype html><html><body>cached article 174</body></html>"
      )

      const third = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(third.status, 200)
      assert.equal(
        await third.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
      assert.equal(tokenStore.getCalls(), 2)
      assert.equal(responseStore.getCalls(), 2)

      const fourth = await rawFetch(`${baseUrl}/scp-175`, { headers: fastPathHeaders })
      assert.equal(fourth.status, 200)
      assert.equal(
        await fourth.text(),
        "<!doctype html><html><body>cached article 175</body></html>"
      )

      const fifth = await rawFetch(`${baseUrl}/scp-174`, { headers: fastPathHeaders })
      assert.equal(fifth.status, 200)
      assert.equal(
        await fifth.text(),
        "<!doctype html><html><body>cached article 174</body></html>"
      )
      assert.equal(tokenStore.getCalls(), 4)
      assert.equal(responseStore.getCalls(), 4)
    },
    { localHotCacheOptions: { maxEntries: 2 } }
  )

  const smallTokenStore = createCountingStore(stores.tokenStore)
  const smallResponseStore = createCountingStore(stores.responseStore)
  await withServer(
    { responseStore: smallResponseStore, tokenStore: smallTokenStore },
    async ({ baseUrl }) => {
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      assert.equal(
        await first.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )

      const second = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(second.status, 200)
      assert.equal(
        await second.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
      assert.equal(smallTokenStore.getCalls(), 2)
      assert.equal(smallResponseStore.getCalls(), 2)
    },
    { localHotCacheOptions: { maxBytes: 1 } }
  )
})

test("article response fast path replays HEAD from local hot cache", async () => {
  const stores = await createFastPathFixtureStore()
  const tokenStore = createCountingStore(stores.tokenStore)
  const responseStore = createCountingStore(stores.responseStore)

  await withServer({ responseStore, tokenStore }, async ({ baseUrl, handlerCalls }) => {
    const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(first.status, 200)
    assert.equal(
      await first.text(),
      "<!doctype html><html><body>cached article</body></html>"
    )

    const second = await rawFetch(`${baseUrl}/scp-173`, {
      method: "HEAD",
      headers: fastPathHeaders
    })
    assert.equal(second.status, 200)
    assert.equal(second.headers.get("x-cache-fixture"), "hit")
    assert.equal(await second.text(), "")
    assert.equal(handlerCalls(), 0)
    assert.equal(tokenStore.mgetCalls(), 2)
    assert.equal(tokenStore.getCalls(), 1)
    assert.equal(responseStore.getCalls(), 1)
  })
})

test("article response fast path reuses a prepared replay after the hot entry expires", async () => {
  const body = largeHtmlBody().replace(
    "</body></html>",
    '<script nonce="cached-nonce"></script></body></html>'
  )
  const stores = await createFastPathFixtureStore({
    headers: [
      ["content-type", "text/html; charset=utf-8"],
      ["content-security-policy", "script-src 'nonce-cached-nonce'"]
    ],
    body
  })
  const preparedReplay = createRecordingPreparedReplayCache()

  await withServer(
    stores,
    async ({ baseUrl, handlerCalls }) => {
      const headers = { ...fastPathHeaders, "accept-encoding": "br" }
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers })
      assert.equal(first.status, 200)
      assert.equal(preparedReplay.getCalls(), 1)
      assert.equal(preparedReplay.insertCalls(), 1)

      await sleep(15)
      const second = await rawFetch(`${baseUrl}/scp-173`, { headers })
      assert.equal(second.status, 200)
      assert.equal(preparedReplay.getCalls(), 2)
      assert.equal(preparedReplay.insertCalls(), 1)
      assert.equal(handlerCalls(), 0)
    },
    {
      localHotCacheOptions: { ttlMs: 5 },
      preparedReplayCache: preparedReplay.cache
    }
  )
})

test("article response fast path shares one pending prepared replay across concurrent reads", async () => {
  const body = `<!doctype html><html><body>${"<p>cached article paragraph</p>".repeat(40000)}</body></html>`
  const stores = await createFastPathFixtureStore({ body })
  const preparedReplay = createRecordingPreparedReplayCache()

  await withServer(
    stores,
    async ({ baseUrl, handlerCalls }) => {
      const responses = await Promise.all(
        Array.from({ length: 6 }, () =>
          rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
        )
      )
      for (const response of responses) {
        assert.equal(response.status, 200)
        assert.equal(await response.text(), body)
      }
      assert.equal(handlerCalls(), 0)
      assert.equal(preparedReplay.insertCalls(), 1)
    },
    {
      localHotCacheOptions: { ttlMs: 1 },
      preparedReplayCache: preparedReplay.cache
    }
  )
})

test("article response fast path prepares replay bytes when a cache-writing fallback finishes", async () => {
  const stores = await createFastPathFenceBackedStores()
  const preparedReplay = createRecordingPreparedReplayCache()
  const fallbackHandler = async (_request: IncomingMessage, response: ServerResponse) => {
    await seedFastPathStoreEntry(stores, {
      body: "<!doctype html><html><body>cache warming fixture</body></html>"
    })
    response.statusCode = 200
    response.end("cache warming fixture")
  }

  await withServer(
    stores,
    async ({ baseUrl, handlerCalls }) => {
      const response = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(response.status, 200)
      assert.equal(await response.text(), "cache warming fixture")
      assert.equal(handlerCalls(), 1)

      const deadline = Date.now() + 2000
      while (preparedReplay.insertCalls() === 0 && Date.now() < deadline) {
        await sleep(5)
      }
      assert.equal(preparedReplay.insertCalls(), 1)
    },
    { preparedReplayCache: preparedReplay.cache },
    fallbackHandler
  )
})

test("article response fast path refresh threshold is inclusive", async () => {
  const refreshAfterMs = ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS
  const now = 1_000_000_000

  for (const [ageMs, expectedCalls] of [
    [refreshAfterMs - 1, 0],
    [refreshAfterMs, 1],
    [undefined, 0]
  ]) {
    const stores = await createFastPathFenceBackedStores()
    await seedFastPathStoreEntry(stores, {
      writtenAt: ageMs === undefined ? undefined : now - ageMs
    })
    let refreshCalls = 0
    const entry = await readArticleResponseFastPathEntryFromStores({
      responseStore: stores.responseStore,
      tokenStore: stores.tokenStore,
      request: {
        method: "GET",
        url: "/scp-173",
        headers: fastPathHeaders
      } as unknown as IncomingMessage,
      localHotCache: null,
      now: () => now,
      onExpiringCacheEntry: () => {
        refreshCalls += 1
      }
    })

    assert.ok(entry)
    assert.equal(refreshCalls, expectedCalls)
  }
})

test("article response fast path deduplicates refresh of an expiring backing entry", async () => {
  const stores = await createFastPathFenceBackedStores()
  const refreshAfterMs = ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS
  await seedFastPathStoreEntry(stores, {
    writtenAt: Date.now() - refreshAfterMs - 1
  })
  let releaseRefresh!: () => void
  let resolveRefreshStarted!: () => void
  const refreshStarted = new Promise<void>((resolve) => {
    resolveRefreshStarted = resolve
  })
  const refreshUrls: (string | undefined)[] = []
  const refreshRequest = (request: IncomingMessage) => {
    refreshUrls.push(request.url)
    resolveRefreshStarted()
    return new Promise((resolve) => {
      releaseRefresh = () => resolve(undefined)
    })
  }

  await withServer(
    stores,
    async ({ baseUrl }) => {
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      await refreshStarted

      await sleep(5)
      const second = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(second.status, 200)
      assert.deepEqual(refreshUrls, ["/scp-173"])
      releaseRefresh()
      await sleep(5)
    },
    {
      localHotCacheOptions: { ttlMs: 1 },
      refreshRequest
    }
  )
})

test("article response fast path retries refresh after a refresh failure", async () => {
  const stores = await createFastPathFenceBackedStores()
  const refreshAfterMs = ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS
  await seedFastPathStoreEntry(stores, {
    writtenAt: Date.now() - refreshAfterMs - 1
  })
  let rejectFirstRefresh!: (error: Error) => void
  let resolveFirstRefreshStarted!: () => void
  const firstRefreshStarted = new Promise<void>((resolve) => {
    resolveFirstRefreshStarted = resolve
  })
  let refreshCalls = 0
  const refreshRequest = () => {
    refreshCalls += 1
    if (refreshCalls === 1) {
      resolveFirstRefreshStarted()
      return new Promise((_resolve, reject) => {
        rejectFirstRefresh = reject
      })
    }
    return Promise.resolve()
  }

  await withServer(
    stores,
    async ({ baseUrl }) => {
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      await firstRefreshStarted
      rejectFirstRefresh(new Error("refresh unavailable"))
      await sleep(5)

      const second = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(second.status, 200)
      await sleep(5)
      assert.equal(refreshCalls, 2)
    },
    {
      localHotCacheOptions: { ttlMs: 1 },
      refreshRequest
    }
  )
})

test("article response fast path does not refresh a fresh backing entry", async () => {
  const stores = await createFastPathFenceBackedStores()
  await seedFastPathStoreEntry(stores, { writtenAt: Date.now() })
  let refreshCalls = 0

  await withServer(
    stores,
    async ({ baseUrl }) => {
      const first = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      await sleep(5)
      const second = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
      assert.equal(second.status, 200)
      assert.equal(refreshCalls, 0)
    },
    {
      localHotCacheOptions: { ttlMs: 1 },
      refreshRequest: async () => {
        refreshCalls += 1
      }
    }
  )
})

test("article response fast path handlers keep stores isolated", async () => {
  const firstStores = await createFastPathFixtureStore({
    body: "<!doctype html><html><body>first store article</body></html>"
  })
  const secondStores = await createFastPathFixtureStore({
    body: "<!doctype html><html><body>second store article</body></html>"
  })

  await withServer(firstStores, async ({ baseUrl, handlerCalls }) => {
    const response = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(response.status, 200)
    assert.equal(
      await response.text(),
      "<!doctype html><html><body>first store article</body></html>"
    )
    assert.equal(handlerCalls(), 0)
  })

  await withServer(secondStores, async ({ baseUrl, handlerCalls }) => {
    const response = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(response.status, 200)
    assert.equal(
      await response.text(),
      "<!doctype html><html><body>second store article</body></html>"
    )
    assert.equal(handlerCalls(), 0)
  })
})

test("article response fast path falls through when cache entries miss", async () => {
  const responseStore = createMemoryArticleResponseCacheStore()
  const tokenStore = createMemoryArticleResponseCacheStore()

  await withServer({ responseStore, tokenStore }, async ({ baseUrl, handlerCalls }) => {
    const response = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })

    assert.equal(response.status, 209)
    assert.equal(await response.text(), "fallback handler")
    assert.equal(handlerCalls(), 1)
  })
})

test("article response fast path falls through for seeded non-article app routes", async () => {
  const stores = await createFastPathFixtureStore({
    route: { slug: "about", extra: "" },
    body: "<!doctype html><html><body>cached about poison</body></html>"
  })

  await withServer(stores, async ({ baseUrl, handlerCalls }) => {
    const response = await rawFetch(`${baseUrl}/about`, { headers: fastPathHeaders })

    assert.equal(response.status, 209)
    assert.equal(await response.text(), "fallback handler")
    assert.equal(handlerCalls(), 1)
  })
})
