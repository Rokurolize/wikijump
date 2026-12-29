import { strict as assert } from "node:assert"
import { readFileSync } from "node:fs"
import http from "node:http"
import type { IncomingMessage, Server } from "node:http"
import test from "node:test"

import { buildPublicContentFenceKey } from "../src/lib/server/cache/article-response/index.ts"
import { getArticleResponseCacheStores } from "../src/lib/server/cache/article-response/runtime.ts"
import {
  ARTICLE_RESPONSE_REFRESH_SECRET,
  createFramerailServerRuntime,
  createLoopbackArticleResponseRefreshRequest,
  refreshArticleResponseThroughServer,
  stripUntrustedArticleResponseRefreshHeader
} from "../server.ts"
import {
  createFastPathFenceBackedStores,
  createFastPathFixtureStore,
  createFenceSubscriber,
  fastPathHeaders,
  fetch as rawFetch,
  seedFastPathStoreEntry,
  type FenceCallbacks
} from "./article-response-fast-path/helpers.ts"

const readDockerfile = (tier: string) =>
  readFileSync(
    new URL(`../../install/${tier}/framerail/Dockerfile`, import.meta.url),
    "utf8"
  )

test("Framerail container entrypoints run server.ts and retain runtime sources", () => {
  for (const tier of ["prod", "dev"]) {
    const dockerfile = readDockerfile(tier)

    assert.match(
      dockerfile,
      /^CMD \["\/usr\/local\/bin\/node", "server\.ts"\]$/m,
      `${tier} image must start the cache-owning server`
    )
    assert.doesNotMatch(
      dockerfile,
      /rm -rf[^\n]*\bsrc\//,
      `${tier} image must retain server runtime sources`
    )
  }
})

const listen = async (server: Server, host = "127.0.0.1") => {
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject)
    server.listen(0, host, resolve)
  })
  const address = server.address() as { port: number }
  assert.equal(typeof address, "object")
  return host.includes(":")
    ? `http://[${host}]:${address.port}`
    : `http://${host}:${address.port}`
}

const closeRuntime = async (runtime: ReturnType<typeof createFramerailServerRuntime>) => {
  await new Promise<void>((resolve, reject) => {
    runtime.server.once("close", resolve)
    runtime.closeServer()
    runtime.server.once("error", reject)
  })
}

test("untrusted article refresh headers are stripped outside loopback", () => {
  const requestWithRemote = (remoteAddress: string | undefined) =>
    ({
      headers: { "x-wikijump-article-response-refresh": "1" },
      socket: { remoteAddress }
    }) as unknown as IncomingMessage

  for (const remoteAddress of ["127.0.0.1", "127.1.2.3", "::1", "::ffff:127.0.0.1"]) {
    const request = requestWithRemote(remoteAddress)
    stripUntrustedArticleResponseRefreshHeader(request)
    assert.equal(request.headers["x-wikijump-article-response-refresh"], "1")
  }

  for (const remoteAddress of [undefined, "10.0.0.8", "::2", "::ffff:10.0.0.8"]) {
    const request = requestWithRemote(remoteAddress)
    stripUntrustedArticleResponseRefreshHeader(request)
    assert.equal(request.headers["x-wikijump-article-response-refresh"], undefined)
  }
})

test("loopback article refresh revalidates then warms with public request headers", async () => {
  const seen: {
    method: string | undefined
    url: string | undefined
    headers: IncomingMessage["headers"]
  }[] = []
  const server = http.createServer((request, response) => {
    seen.push({ method: request.method, url: request.url, headers: request.headers })
    response.statusCode = 200
    response.end("ok")
  })
  const baseUrl = await listen(server)

  try {
    const refresh = createLoopbackArticleResponseRefreshRequest({
      host: "127.0.0.1",
      port: Number(new URL(baseUrl).port)
    })
    await refresh({
      url: "/scp-173",
      headers: {
        accept: "text/html",
        "accept-language": "ja-JP,en-US;q=0.8",
        host: "scp-wiki.example",
        "user-agent": "article-cache-test",
        "x-wikijump-site-id": "6000005",
        "x-wikijump-site-slug": "scp-wiki"
      }
    } as unknown as IncomingMessage)

    assert.equal(seen.length, 2)
    assert.deepEqual(
      seen.map(({ method, url }) => [method, url]),
      [
        ["GET", "/scp-173"],
        ["HEAD", "/scp-173"]
      ]
    )
    assert.equal(
      seen[0].headers["x-wikijump-article-response-refresh"],
      ARTICLE_RESPONSE_REFRESH_SECRET
    )
    assert.equal(seen[1].headers["x-wikijump-article-response-refresh"], undefined)
    for (const { headers } of seen) {
      assert.equal(headers.host, "scp-wiki.example")
      assert.equal(headers["accept-language"], "ja-JP,en-US;q=0.8")
      assert.equal(headers["x-wikijump-site-id"], "6000005")
      assert.equal(headers["x-wikijump-site-slug"], "scp-wiki")
      assert.equal(headers["accept-encoding"], "br")
    }
  } finally {
    await new Promise<void>((resolve, reject) => {
      server.close((error) => (error ? reject(error) : resolve()))
    })
  }
})

test("loopback article refresh does not warm after a non-200 revalidation", async () => {
  const seen: string[] = []
  const server = http.createServer((request, response) => {
    seen.push(`${request.method} ${request.url}`)
    response.statusCode = 503
    response.end("unavailable")
  })
  const baseUrl = await listen(server)

  try {
    const refresh = createLoopbackArticleResponseRefreshRequest({
      host: "127.0.0.1",
      port: Number(new URL(baseUrl).port)
    })
    await refresh({ url: "/scp-173", headers: {} } as unknown as IncomingMessage)

    assert.deepEqual(seen, ["GET /scp-173"])
  } finally {
    await new Promise<void>((resolve, reject) => {
      server.close((error) => (error ? reject(error) : resolve()))
    })
  }
})

test("loopback article refresh connects through wildcard listener addresses", async () => {
  for (const [listenHost, refreshHost] of [
    ["127.0.0.1", "0.0.0.0"],
    ["::1", "::"]
  ]) {
    const seen: string[] = []
    const server = http.createServer((request, response) => {
      seen.push(`${request.method} ${request.url}`)
      response.statusCode = 200
      response.end("ok")
    })
    const baseUrl = await listen(server, listenHost)

    try {
      const refresh = createLoopbackArticleResponseRefreshRequest({
        host: refreshHost,
        port: Number(new URL(baseUrl).port)
      })
      await refresh({ url: "/scp-173", headers: {} } as unknown as IncomingMessage)
      assert.deepEqual(seen, ["GET /scp-173", "HEAD /scp-173"])
    } finally {
      await new Promise<void>((resolve, reject) => {
        server.close((error) => (error ? reject(error) : resolve()))
      })
    }
  }
})

test("loopback article refresh defaults the path and joins array header values", async () => {
  const seen: { url: string | undefined; acceptLanguage: string | undefined }[] = []
  const server = http.createServer((request, response) => {
    seen.push({ url: request.url, acceptLanguage: request.headers["accept-language"] })
    response.statusCode = 200
    response.end("ok")
  })
  const baseUrl = await listen(server)

  try {
    const refresh = createLoopbackArticleResponseRefreshRequest({
      host: "127.0.0.1",
      port: Number(new URL(baseUrl).port)
    })
    await refresh({
      headers: { "accept-language": ["ja-JP", "en-US"] }
    } as unknown as IncomingMessage)

    assert.deepEqual(seen, [
      { url: "/", acceptLanguage: "ja-JP, en-US" },
      { url: "/", acceptLanguage: "ja-JP, en-US" }
    ])
  } finally {
    await new Promise<void>((resolve, reject) => {
      server.close((error) => (error ? reject(error) : resolve()))
    })
  }
})

test("article refresh through a server ignores unavailable and non-TCP listeners", async () => {
  const request = { url: "/scp-173", headers: {} } as unknown as IncomingMessage

  await refreshArticleResponseThroughServer(null, request)
  await refreshArticleResponseThroughServer(
    { listening: false, address: () => null } as unknown as Server,
    request
  )
  await refreshArticleResponseThroughServer(
    { listening: true, address: () => "/tmp/framerail-test.sock" } as unknown as Server,
    request
  )
})

test("loopback article refresh times out instead of pending forever", async () => {
  const server = http.createServer(() => {})
  const baseUrl = await listen(server)

  try {
    const refresh = createLoopbackArticleResponseRefreshRequest({
      host: "127.0.0.1",
      port: Number(new URL(baseUrl).port),
      timeoutMs: 10
    })

    await assert.rejects(
      refresh({ url: "/scp-173", headers: {} } as unknown as IncomingMessage),
      /article response refresh timed out/
    )
  } finally {
    await new Promise<void>((resolve, reject) => {
      server.close((error) => (error ? reject(error) : resolve()))
    })
  }
})

test("production-like server construction wires cache stores through hit and invalidation", async () => {
  const previousNodeEnv = process.env.NODE_ENV
  process.env.NODE_ENV = "production"
  const fixture = await createFastPathFixtureStore()
  const subscriber = createFenceSubscriber()
  const stores = {
    responseStore: fixture.responseStore,
    tokenStore: {
      get: (key: string) => fixture.tokenStore.get(key),
      set: (key: string, value: string, ttlSeconds?: number) =>
        fixture.tokenStore.set(key, value, ttlSeconds),
      subscribe: (callbacks: FenceCallbacks) => subscriber.subscribe(callbacks)
    }
  }
  let handlerCalls = 0
  const runtime = createFramerailServerRuntime({
    cacheStores: stores,
    handler: (_request, response) => {
      handlerCalls += 1
      response.statusCode = 209
      response.end(`authoritative response ${handlerCalls}`)
    }
  })

  try {
    assert.equal(getArticleResponseCacheStores(), stores)
    subscriber.callbacks.onSubscribed()
    const baseUrl = await listen(runtime.server)

    const cached = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(cached.status, 200)
    assert.equal(
      await cached.text(),
      "<!doctype html><html><body>cached article</body></html>"
    )
    assert.equal(handlerCalls, 0)

    for (const request of [
      { path: "/scp-173?draft=1" },
      {
        path: "/scp-173",
        headers: { ...fastPathHeaders, cookie: "wikijump_token=session" }
      },
      { path: "/scp-173", method: "POST" },
      { path: "/scp-173/comments" },
      { path: "/about" },
      { path: "/scp-173/__data.json?x-sveltekit-invalidated=01" }
    ]) {
      const response = await rawFetch(`${baseUrl}${request.path}`, {
        method: request.method,
        headers: { ...fastPathHeaders, ...request.headers }
      })
      assert.equal(response.status, 209, request.path)
      assert.equal(await response.text(), `authoritative response ${handlerCalls}`)
    }
    assert.equal(handlerCalls, 6)

    const spoofed = await rawFetch(`${baseUrl}/scp-173`, {
      headers: { ...fastPathHeaders, "x-wikijump-article-response-refresh": "1" }
    })
    assert.equal(spoofed.status, 200)
    assert.equal(
      await spoofed.text(),
      "<!doctype html><html><body>cached article</body></html>"
    )
    assert.equal(handlerCalls, 6)

    await stores.tokenStore.set(buildPublicContentFenceKey(6000005), "8")
    subscriber.callbacks.onMessage(
      JSON.stringify({ type: "public-content", site_id: 6000005, version: "8" })
    )
    const invalidated = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(invalidated.status, 209)
    assert.equal(await invalidated.text(), "authoritative response 7")
    assert.equal(handlerCalls, 7)
  } finally {
    await closeRuntime(runtime)
    if (previousNodeEnv === undefined) delete process.env.NODE_ENV
    else process.env.NODE_ENV = previousNodeEnv
  }
})

test("production runtime refreshes an expiring hit through its own listener", async () => {
  const stores = await createFastPathFenceBackedStores()
  await seedFastPathStoreEntry(stores, { writtenAt: Date.now() - 46_000 })
  const fallbackRequests: IncomingMessage[] = []
  const runtime = createFramerailServerRuntime({
    cacheStores: stores,
    handler: (request, response) => {
      fallbackRequests.push(request)
      response.statusCode = 200
      response.end("refreshed authoritative response")
    }
  })

  try {
    const baseUrl = await listen(runtime.server)
    const cached = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(cached.status, 200)
    assert.equal(
      await cached.text(),
      "<!doctype html><html><body>cached article</body></html>"
    )

    const deadline = Date.now() + 5000
    while (fallbackRequests.length === 0 && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 10))
    }
    assert.equal(fallbackRequests.length, 1)
    assert.equal(fallbackRequests[0].method, "GET")
    assert.equal(fallbackRequests[0].url, "/scp-173")
    assert.equal(
      fallbackRequests[0].headers["x-wikijump-article-response-refresh"],
      ARTICLE_RESPONSE_REFRESH_SECRET
    )
    assert.equal(fallbackRequests[0].headers.host, "SCP-WIKI.EXAMPLE")
  } finally {
    await closeRuntime(runtime)
  }
})

test("cache store outages leave the authoritative production handler available", async () => {
  const previousNodeEnv = process.env.NODE_ENV
  process.env.NODE_ENV = "production"
  const runtime = createFramerailServerRuntime({
    cacheStores: { responseStore: null, tokenStore: null },
    handler: (_request, response) => {
      response.statusCode = 200
      response.end("fresh authoritative response")
    }
  })

  try {
    assert.deepEqual(getArticleResponseCacheStores(), {
      responseStore: null,
      tokenStore: null
    })
    const baseUrl = await listen(runtime.server)
    const response = await rawFetch(`${baseUrl}/scp-173`, { headers: fastPathHeaders })
    assert.equal(response.status, 200)
    assert.equal(await response.text(), "fresh authoritative response")
  } finally {
    await closeRuntime(runtime)
    if (previousNodeEnv === undefined) delete process.env.NODE_ENV
    else process.env.NODE_ENV = previousNodeEnv
  }
})
