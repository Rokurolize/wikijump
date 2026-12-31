import { strict as assert } from "node:assert"
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs"
import http from "node:http"
import type { IncomingMessage, Server, ServerResponse } from "node:http"
import net from "node:net"
import type { AddressInfo } from "node:net"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { afterEach, beforeEach, describe, test } from "node:test"
import { fileURLToPath } from "node:url"

import {
  createArticleResponseFastPathHandler,
  getArticleResponseFastPathRequest,
  readArticleResponseFastPathEntry,
  readArticleResponseFastPathEntryFromStores,
  renewArticleResponseFastPathNonce,
  writeArticleResponseFastPathHit
} from "../article-response-fast-path.ts"
import {
  ARTICLE_RESPONSE_REFRESH_SECRET,
  createFramerailHttpServer,
  createFramerailServerRuntime,
  createLoopbackArticleResponseRefreshRequest,
  isLoopbackRemoteAddress,
  refreshArticleResponseThroughServer,
  resolveFramerailListenHost,
  startFramerailServer,
  staticAssetCacheControl,
  stripUntrustedArticleResponseRefreshHeader
} from "../server.ts"
import { createStartupReadiness, probeStartupDeepwell } from "../startup-readiness.ts"
import {
  buildPublicContentFenceKey,
  createMemoryArticleResponseCacheStore
} from "../src/lib/server/cache/article-response/index.ts"
import type { HeaderPair } from "../src/lib/server/cache/article-response/entry.ts"
import { ARTICLE_RESPONSE_REFRESH_HEADER } from "../src/lib/server/cache/article-response/shared.ts"
import {
  PERMISSION_FENCE,
  PUBLIC_CONTENT_FENCE,
  REQUEST_HOST,
  SITE_ID,
  SITE_SLUG,
  createFastPathFenceBackedStores,
  createFastPathFixtureStore,
  createRecordingResponse,
  fastPathHeaders,
  fetch as rawFetch,
  largeHtmlBody,
  requestRaw,
  seedFastPathStoreEntry
} from "./article-response-fast-path/helpers.ts"

const listenServer = async (server: Server, host = "127.0.0.1") => {
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject)
    server.listen(0, host, resolve)
  })
  const address = server.address() as AddressInfo
  assert.equal(typeof address, "object")
  return {
    port: address.port,
    origin: host.includes(":")
      ? `http://[${host}]:${address.port}`
      : `http://${host}:${address.port}`
  }
}

const closeHttpServer = async (server: Server) => {
  if (!server.listening) return
  await new Promise<void>((resolve, reject) => {
    server.close((error) => (error ? reject(error) : resolve()))
  })
}

const freeTcpPort = async () =>
  new Promise<number>((resolve, reject) => {
    const probe = net.createServer()
    probe.once("error", reject)
    probe.listen(0, "127.0.0.1", () => {
      const address = probe.address() as AddressInfo
      probe.close((error) => (error ? reject(error) : resolve(address.port)))
    })
  })

const createCombinedStore = async () => {
  const store = createMemoryArticleResponseCacheStore()
  await store.set(buildPublicContentFenceKey(SITE_ID), PUBLIC_CONTENT_FENCE)
  await store.set(`permission:site:${SITE_ID}:version`, "11")
  await store.set(`permission:site:${SITE_ID}:user:anonymous:version`, "13")
  await seedFastPathStoreEntry({ responseStore: store, tokenStore: store })
  return store
}

const incomingRequest = (
  url: string | undefined,
  headers: Record<string, string | string[] | undefined>,
  method = "GET"
) => ({ method, url, headers }) as unknown as IncomingMessage

const fastPathRequest = (
  url = "/scp-173",
  headers: Record<string, string | string[] | undefined> = fastPathHeaders
) => incomingRequest(url, headers)

describe("article response fast path coverage", () => {
  test("parses array headers and rejects malformed fast-path requests", () => {
    const arrayHeaderRequest = incomingRequest("/scp-173", {
      host: REQUEST_HOST,
      "accept-language": ["ja-JP", "en-US"],
      "x-wikijump-site-id": [String(SITE_ID)],
      "x-wikijump-site-slug": SITE_SLUG
    })
    const parsed = getArticleResponseFastPathRequest(arrayHeaderRequest)
    assert.ok(parsed)
    assert.equal(parsed.route?.slug, "scp-173")
    assert.equal(parsed.requestHost, REQUEST_HOST)
    assert.deepEqual(parsed.requestLocales, ["ja-JP", "en-US"])

    const twoSiteIds = incomingRequest("/scp-173", {
      ...fastPathHeaders,
      "x-wikijump-site-id": [String(SITE_ID), String(SITE_ID)]
    })
    assert.equal(getArticleResponseFastPathRequest(twoSiteIds), null)

    const malformedPercentPath = fastPathRequest("/%E0%A4%A")
    assert.equal(getArticleResponseFastPathRequest(malformedPercentPath), null)

    const malformedUrl = fastPathRequest("http://[::1")
    assert.equal(getArticleResponseFastPathRequest(malformedUrl), null)

    const refreshHeaderRequest = fastPathRequest("/scp-173", {
      ...fastPathHeaders,
      [ARTICLE_RESPONSE_REFRESH_HEADER]: ARTICLE_RESPONSE_REFRESH_SECRET
    })
    assert.equal(getArticleResponseFastPathRequest(refreshHeaderRequest), null)

    const invalidHost = fastPathRequest("/scp-173", {
      ...fastPathHeaders,
      host: "scp-wiki.example/evil"
    })
    assert.equal(getArticleResponseFastPathRequest(invalidHost), null)

    const missingHost = fastPathRequest("/scp-173", {
      "x-wikijump-site-id": String(SITE_ID),
      "x-wikijump-site-slug": SITE_SLUG
    })
    assert.equal(getArticleResponseFastPathRequest(missingHost), null)

    assert.equal(
      getArticleResponseFastPathRequest(
        fastPathRequest("/scp-173", {
          ...fastPathHeaders,
          cookie: "wikijump_token=session"
        })
      ),
      null
    )
    assert.equal(
      getArticleResponseFastPathRequest(
        fastPathRequest("/scp-173", {
          ...fastPathHeaders,
          cookie: ["wikijump_token=session"]
        })
      ),
      null
    )
    assert.equal(
      getArticleResponseFastPathRequest(fastPathRequest("/scp-173?module=forum")),
      null
    )
    assert.equal(
      getArticleResponseFastPathRequest(
        incomingRequest("/scp-173", fastPathHeaders, "POST")
      ),
      null
    )
    assert.equal(getArticleResponseFastPathRequest(fastPathRequest("/about")), null)
    assert.equal(
      getArticleResponseFastPathRequest(fastPathRequest("/scp-173/edit")),
      null
    )
    assert.equal(getArticleResponseFastPathRequest(fastPathRequest("/scp-173/")), null)
    assert.equal(getArticleResponseFastPathRequest(fastPathRequest("/a%2Fb")), null)

    const root = getArticleResponseFastPathRequest(fastPathRequest("/"))
    assert.ok(root)
    assert.equal(root.route, null)

    for (const headers of [
      { ...fastPathHeaders, "x-wikijump-site-id": "invalid" },
      { ...fastPathHeaders, "x-wikijump-site-id": "0" },
      { ...fastPathHeaders, "x-wikijump-site-slug": undefined }
    ]) {
      assert.equal(
        getArticleResponseFastPathRequest(fastPathRequest("/scp-173", headers)),
        null
      )
    }

    const headRequest = incomingRequest("/scp-173", fastPathHeaders, "HEAD")
    assert.equal(getArticleResponseFastPathRequest(headRequest)?.method, "HEAD")

    const missingUrlHeaders = {
      ...fastPathHeaders,
      [ARTICLE_RESPONSE_REFRESH_HEADER]: "not-the-secret"
    }
    assert.ok(
      getArticleResponseFastPathRequest(incomingRequest(undefined, missingUrlHeaders))
    )
  })

  test("merge existing Vary headers and preserve compression eligibility", async () => {
    const cases = [
      { vary: "Accept-Language", expected: "Accept-Language, Accept-Encoding" },
      {
        vary: "Accept-Language, Accept-Encoding",
        expected: "Accept-Language, Accept-Encoding"
      },
      { vary: "accept-encoding", expected: "accept-encoding" }
    ]
    for (const candidate of cases) {
      const stores = await createFastPathFixtureStore({
        body: largeHtmlBody(),
        headers: [
          ["content-type", "text/html; charset=utf-8"],
          ["vary", candidate.vary]
        ]
      })
      const { responseStore, tokenStore } = stores
      const handler = createArticleResponseFastPathHandler({
        responseStore,
        tokenStore,
        handler: async (_request, response) => {
          response.statusCode = 209
          response.end("fallback")
        }
      })
      const server = http.createServer((request, response) => {
        void handler(request, response)
      })
      const { origin } = await listenServer(server)
      try {
        const response = await requestRaw(`${origin}/scp-173`, {
          headers: { ...fastPathHeaders, "accept-encoding": "br" }
        })
        assert.equal(response.status, 200)
        assert.equal(response.headers["content-encoding"], "br")
        assert.equal(response.headers.vary, candidate.expected)
      } finally {
        await closeHttpServer(server)
      }
    }
  })

  test("negotiates wildcard encodings, invalid qualities, and array accept-encoding", async () => {
    const body = largeHtmlBody()
    const stores = await createFastPathFixtureStore({ body })
    const handler = createArticleResponseFastPathHandler({
      responseStore: stores.responseStore,
      tokenStore: stores.tokenStore,
      handler: async (_request, response) => {
        response.statusCode = 209
        response.end("fallback")
      },
      localHotCache: null
    })
    const server = http.createServer((request, response) => {
      void handler(request, response)
    })
    const { origin } = await listenServer(server)
    try {
      const cases: {
        headers: Record<string, string | string[]>
        expectedEncoding: string | undefined
      }[] = [
        { headers: { "accept-encoding": "*" }, expectedEncoding: "br" },
        { headers: { "accept-encoding": "*;q=0" }, expectedEncoding: undefined },
        {
          headers: { "accept-encoding": "gzip;q=0.5, br;q=0.5" },
          expectedEncoding: undefined
        },
        {
          headers: {
            "accept-encoding": "identity;q=0.4, gzip;q=0.5, br;q=0.5"
          },
          expectedEncoding: "br"
        },
        {
          headers: { "accept-encoding": "br;q=invalid, gzip;q=0" },
          expectedEncoding: undefined
        },
        { headers: { "accept-encoding": "br;q=-1, gzip;q=2" }, expectedEncoding: "gzip" },
        { headers: { "accept-encoding": "identity;q=0, *;q=1" }, expectedEncoding: "br" },
        {
          headers: {
            "accept-encoding": "identity;q=0, , ;q=1, br;foo=bar;q=0.5"
          },
          expectedEncoding: "br"
        },
        { headers: { "accept-encoding": ["br"] }, expectedEncoding: "br" },
        { headers: {}, expectedEncoding: undefined }
      ]
      for (const candidate of cases) {
        const response = await requestRaw(`${origin}/scp-173`, {
          headers: { ...fastPathHeaders, ...candidate.headers }
        })
        assert.equal(response.status, 200)
        assert.equal(
          response.headers["content-encoding"],
          candidate.expectedEncoding,
          JSON.stringify(candidate.headers)
        )
      }
    } finally {
      await closeHttpServer(server)
    }
  })

  test("reads through the combined store wrapper and fails closed on missing data", async () => {
    const combined = await createCombinedStore()
    const request = fastPathRequest()
    const entry = await readArticleResponseFastPathEntry({ store: combined, request })
    assert.ok(entry)
    assert.equal(entry.status, 200)
    assert.equal(await readArticleResponseFastPathEntry({ store: null, request }), null)

    const emptyStore = createMemoryArticleResponseCacheStore()
    assert.equal(
      await readArticleResponseFastPathEntryFromStores({
        responseStore: emptyStore,
        tokenStore: emptyStore,
        request
      }),
      null
    )
    assert.equal(
      await readArticleResponseFastPathEntryFromStores({
        responseStore: null,
        tokenStore: emptyStore,
        request
      }),
      null
    )
    assert.equal(
      await readArticleResponseFastPathEntryFromStores({
        responseStore: emptyStore,
        tokenStore: emptyStore,
        request: null as unknown as IncomingMessage
      }),
      null
    )

    const nonOkStores = await createFastPathFixtureStore()
    await nonOkStores.responseStore.set(
      nonOkStores.cacheKey,
      JSON.stringify({
        status: 209,
        headers: [["content-type", "text/plain"]],
        body: "not cached"
      })
    )
    assert.equal(
      await readArticleResponseFastPathEntryFromStores({
        responseStore: nonOkStores.responseStore,
        tokenStore: nonOkStores.tokenStore,
        request
      }),
      null
    )

    type ReadStoresOptions = Parameters<
      typeof readArticleResponseFastPathEntryFromStores
    >[0]
    const nullFenceCache = {
      readFences: async () => null
    } as unknown as ReadStoresOptions["fenceCache"]
    assert.equal(
      await readArticleResponseFastPathEntryFromStores({
        responseStore: emptyStore,
        tokenStore: emptyStore,
        request,
        fenceCache: nullFenceCache
      }),
      null
    )

    const throwingRequest = {
      method: "GET",
      get headers(): never {
        throw new Error("request headers unavailable")
      }
    } as unknown as IncomingMessage
    assert.equal(
      await readArticleResponseFastPathEntryFromStores({
        responseStore: emptyStore,
        tokenStore: emptyStore,
        request: throwingRequest
      }),
      null
    )
  })

  test("revalidates captured fences through stored fence fallback", async () => {
    type ReadStoresOptions = Parameters<
      typeof readArticleResponseFastPathEntryFromStores
    >[0]
    for (const scenario of [
      { currentPublicFence: PUBLIC_CONTENT_FENCE, expected: true },
      { currentPublicFence: "8", expected: false }
    ]) {
      const stores = await createFastPathFixtureStore()
      await stores.tokenStore.set(
        buildPublicContentFenceKey(SITE_ID),
        scenario.currentPublicFence
      )
      const fenceCache = {
        readFences: async () => ({
          publicContentFence: PUBLIC_CONTENT_FENCE,
          permissionFence: PERMISSION_FENCE
        }),
        canValidateFencesLocally: () => true,
        areFencesCurrent: () => undefined,
        attachHotCache: () => {}
      } as unknown as ReadStoresOptions["fenceCache"]
      const entry = await readArticleResponseFastPathEntryFromStores({
        responseStore: stores.responseStore,
        tokenStore: stores.tokenStore,
        request: fastPathRequest(),
        fenceCache
      })
      if (scenario.expected) {
        assert.ok(entry)
        assert.equal(entry.status, 200)
      } else {
        assert.equal(entry, null)
      }
    }
  })

  test("hot entries revalidate local fences and fall back to stored fences", async () => {
    type ReadStoresOptions = Parameters<
      typeof readArticleResponseFastPathEntryFromStores
    >[0]
    const hotEntry = {
      status: 200,
      headers: [["content-type", "text/html; charset=utf-8"]] as HeaderPair[],
      bodyBuffer: Buffer.from("hot article")
    }
    const scenarios: {
      local: boolean | undefined
      currentPublicFence: string
      hotCache: ReadStoresOptions["localHotCache"]
      expected: boolean
    }[] = [
      {
        local: false,
        currentPublicFence: PUBLIC_CONTENT_FENCE,
        hotCache: {
          getSharedReplayForInternalUse: () => hotEntry
        } as unknown as ReadStoresOptions["localHotCache"],
        expected: false
      },
      {
        local: true,
        currentPublicFence: PUBLIC_CONTENT_FENCE,
        hotCache: {
          getSharedReplayForInternalUse: () => hotEntry
        } as unknown as ReadStoresOptions["localHotCache"],
        expected: true
      },
      {
        local: undefined,
        currentPublicFence: PUBLIC_CONTENT_FENCE,
        hotCache: {
          getReplay: () => hotEntry
        } as unknown as ReadStoresOptions["localHotCache"],
        expected: true
      },
      {
        local: undefined,
        currentPublicFence: "8",
        hotCache: {
          get: () => hotEntry
        } as unknown as ReadStoresOptions["localHotCache"],
        expected: false
      },
      {
        local: undefined,
        currentPublicFence: PUBLIC_CONTENT_FENCE,
        hotCache: {
          get: () => ({ ...hotEntry, status: 209 }),
          store: () => true
        } as unknown as ReadStoresOptions["localHotCache"],
        expected: true
      }
    ]

    for (const scenario of scenarios) {
      const stores = await createFastPathFixtureStore()
      await stores.tokenStore.set(
        buildPublicContentFenceKey(SITE_ID),
        scenario.currentPublicFence
      )
      const fenceCache = {
        readFences: async () => ({
          publicContentFence: PUBLIC_CONTENT_FENCE,
          permissionFence: PERMISSION_FENCE
        }),
        canValidateFencesLocally: () => true,
        areFencesCurrent: () => scenario.local,
        attachHotCache: () => {}
      } as unknown as ReadStoresOptions["fenceCache"]
      const entry = await readArticleResponseFastPathEntryFromStores({
        responseStore: stores.responseStore,
        tokenStore: stores.tokenStore,
        request: fastPathRequest(),
        localHotCache: scenario.hotCache,
        fenceCache
      })
      if (scenario.expected) {
        assert.ok(entry)
        assert.equal(entry.status, 200)
      } else {
        assert.equal(entry, null)
      }
    }
  })

  test("writes raw, direct, and fallback article response hits for GET and HEAD", () => {
    const rawGet = createRecordingResponse()
    writeArticleResponseFastPathHit(
      incomingRequest("/scp-173", fastPathHeaders, "GET"),
      rawGet as unknown as ServerResponse,
      {
        status: 200,
        headers: [["x-cache-fixture", "tuple"]],
        nodeRawHeaders: Object.freeze(["x-cache-fixture", "raw"]),
        bodyBuffer: Buffer.from("raw body"),
        finalHeaders: true
      }
    )
    assert.deepEqual(rawGet.calls, [
      ["writeHead", 200, ["x-cache-fixture", "raw"]],
      ["end", Buffer.from("raw body")]
    ])

    const rawBodyString = createRecordingResponse()
    writeArticleResponseFastPathHit(
      incomingRequest("/scp-173", fastPathHeaders, "GET"),
      rawBodyString as unknown as ServerResponse,
      {
        status: 200,
        headers: [["x-cache-fixture", "tuple"]],
        nodeRawHeaders: Object.freeze(["x-cache-fixture", "raw"]),
        body: "raw string body",
        finalHeaders: true
      }
    )
    assert.deepEqual(rawBodyString.calls.at(-1), ["end", "raw string body"])

    const rawHead = createRecordingResponse()
    writeArticleResponseFastPathHit(
      incomingRequest("/scp-173", fastPathHeaders, "HEAD"),
      rawHead as unknown as ServerResponse,
      {
        status: 200,
        headers: [["x-cache-fixture", "tuple"]],
        nodeRawHeaders: Object.freeze(["x-cache-fixture", "raw"]),
        bodyBuffer: Buffer.from("head body"),
        finalHeaders: true
      }
    )
    assert.deepEqual(rawHead.calls.at(-1), ["end", undefined])

    const directString = createRecordingResponse()
    writeArticleResponseFastPathHit(
      incomingRequest(undefined, fastPathHeaders, "GET"),
      directString as unknown as ServerResponse,
      {
        status: 200,
        headers: [["content-type", "text/plain"]],
        body: "string body",
        finalHeaders: false
      }
    )
    assert.ok(
      directString.calls.some(
        ([method, name, value]) =>
          method === "setHeader" && name === "x-frame-options" && value === "DENY"
      )
    )
    assert.deepEqual(directString.calls.at(-1), ["end", "string body"])

    const directFinal = createRecordingResponse()
    writeArticleResponseFastPathHit(
      incomingRequest(undefined, fastPathHeaders, "GET"),
      directFinal as unknown as ServerResponse,
      {
        status: 204,
        headers: [["content-type", "text/plain"]],
        body: "ignored",
        finalHeaders: true
      }
    )
    assert.equal(directFinal.statusCode, 204)
    assert.deepEqual(directFinal.calls.at(-1), ["end", "ignored"])

    const directHead = createRecordingResponse()
    writeArticleResponseFastPathHit(
      incomingRequest("/scp-173", fastPathHeaders, "HEAD"),
      directHead as unknown as ServerResponse,
      {
        status: 200,
        headers: [["content-type", "text/plain"]],
        bodyBuffer: Buffer.from("ignored head body"),
        finalHeaders: true
      }
    )
    assert.deepEqual(directHead.calls.at(-1), ["end", undefined])
  })

  test("skips compression for no-transform bodies and handles etag variants", async () => {
    const body = largeHtmlBody()
    const cases: {
      headers: HeaderPair[]
      expectedEncoding: string | undefined
      etag: string | undefined
      vary: string | undefined
    }[] = [
      {
        headers: [
          ["content-type", "text/html"],
          ["cache-control", "public, no-transform"]
        ],
        expectedEncoding: undefined,
        etag: undefined,
        vary: undefined
      },
      {
        headers: [
          ["content-type", "text/html"],
          ["etag", '"strong-etag"'],
          ["transfer-encoding", "chunked"]
        ],
        expectedEncoding: "br",
        etag: undefined,
        vary: "Accept-Encoding"
      },
      {
        headers: [
          ["content-type", "text/html"],
          ["etag", 'W/"weak-etag"']
        ],
        expectedEncoding: "br",
        etag: 'W/"weak-etag"',
        vary: "Accept-Encoding"
      }
    ]
    for (const candidate of cases) {
      const stores = await createFastPathFixtureStore({
        body,
        headers: candidate.headers
      })
      const handler = createArticleResponseFastPathHandler({
        responseStore: stores.responseStore,
        tokenStore: stores.tokenStore,
        handler: async (_request, response) => {
          response.statusCode = 209
          response.end("fallback")
        }
      })
      const server = http.createServer((request, response) => {
        void handler(request, response)
      })
      const { origin } = await listenServer(server)
      try {
        const response = await requestRaw(`${origin}/scp-173`, {
          headers: { ...fastPathHeaders, "accept-encoding": "br, gzip" }
        })
        assert.equal(response.status, 200)
        assert.equal(response.headers["content-encoding"], candidate.expectedEncoding)
        assert.equal(response.headers.etag, candidate.etag)
        assert.equal(response.headers.vary, candidate.vary)
      } finally {
        await closeHttpServer(server)
      }
    }
  })

  test("deduplicates pending cache refresh requests while a refresh is running", async () => {
    const stores = await createFastPathFenceBackedStores()
    await seedFastPathStoreEntry(stores, {
      writtenAt: Date.now() - 46_000
    })
    let releaseRefresh!: () => void
    const pendingRefresh = new Promise<void>((resolve) => {
      releaseRefresh = resolve
    })
    let refreshCalls = 0
    const handler = createArticleResponseFastPathHandler({
      responseStore: stores.responseStore,
      tokenStore: stores.tokenStore,
      handler: async (_request, response) => {
        response.statusCode = 209
        response.end("fallback")
      },
      localHotCacheOptions: { ttlMs: 1 },
      refreshRequest: () => {
        refreshCalls += 1
        return pendingRefresh
      }
    })
    const server = http.createServer((request, response) => {
      void handler(request, response)
    })
    const { origin } = await listenServer(server)
    try {
      const first = await rawFetch(`${origin}/scp-173`, { headers: fastPathHeaders })
      assert.equal(first.status, 200)
      await new Promise((resolve) => setTimeout(resolve, 10))
      const second = await rawFetch(`${origin}/scp-173`, { headers: fastPathHeaders })
      assert.equal(second.status, 200)
      await new Promise((resolve) => setTimeout(resolve, 10))
      assert.equal(refreshCalls, 1)
    } finally {
      releaseRefresh()
      await closeHttpServer(server)
    }
  })

  test("renews or hashes CSP nonces and returns malformed entries unchanged", async () => {
    const requestWithoutUrl = incomingRequest(undefined, {})
    const malformedEntries = [
      null,
      { status: 200 },
      { status: "200", headers: [] },
      { status: 200, headers: [] }
    ]
    for (const entry of malformedEntries) {
      assert.equal(
        await renewArticleResponseFastPathNonce(
          requestWithoutUrl,
          entry as unknown as Parameters<typeof renewArticleResponseFastPathNonce>[1]
        ),
        entry
      )
    }

    const headers: HeaderPair[] = [
      ["content-type", "text/html; charset=utf-8"],
      ["content-security-policy", "script-src 'nonce-old-nonce'"]
    ]
    const body =
      '<!doctype html><html><body><script nonce="old-nonce">a()</script></body></html>'
    const hashed = await renewArticleResponseFastPathNonce(fastPathRequest("/scp-173"), {
      status: 200,
      headers,
      body,
      bodyBuffer: Buffer.from(body)
    })
    assert.ok(hashed)
    assert.equal(
      hashed.headers
        .find(([name]) => name === "content-security-policy")?.[1]
        .includes("'sha256-"),
      true
    )
    assert.equal(hashed.bodyBuffer?.toString("utf8"), body)

    const unclosedBody = '<!doctype html><html><body><script nonce="old-nonce">a()'
    const renewed = await renewArticleResponseFastPathNonce(requestWithoutUrl, {
      status: 200,
      headers,
      body: unclosedBody
    })
    assert.ok(renewed)
    const renewedCsp = renewed.headers.find(
      ([name]) => name === "content-security-policy"
    )?.[1]
    assert.ok(renewedCsp)
    assert.notEqual(renewedCsp, "script-src 'nonce-old-nonce'")
    assert.equal(renewed.bodyBuffer?.toString("utf8").includes("old-nonce"), false)

    const missingBody = await renewArticleResponseFastPathNonce(requestWithoutUrl, {
      status: 200,
      headers,
      body: undefined as unknown as string
    })
    assert.ok(missingBody)
    assert.equal(missingBody.bodyBuffer?.toString("utf8"), "")
  })

  test("handler supports store aliases, local cache options, and renewal failures", async () => {
    const combined = await createCombinedStore()
    let fallbackCalls = 0
    const fallback = async (_request: IncomingMessage, response: ServerResponse) => {
      fallbackCalls += 1
      response.statusCode = 209
      response.end("fallback")
    }
    const cachedHandler = createArticleResponseFastPathHandler({
      store: combined,
      handler: fallback,
      localHotCacheOptions: { ttlMs: 1000 }
    })
    const server = http.createServer((request, response) => {
      void cachedHandler(request, response)
    })
    const { origin } = await listenServer(server)
    try {
      const response = await rawFetch(`${origin}/scp-173`, { headers: fastPathHeaders })
      assert.equal(response.status, 200)
      assert.equal(fallbackCalls, 0)
    } finally {
      await closeHttpServer(server)
    }

    const nonceStores = await createFastPathFixtureStore({
      headers: [
        ["content-type", "text/html; charset=utf-8"],
        ["content-security-policy", "script-src 'nonce-oldnonce123'"]
      ],
      body: '<!doctype html><html><body><script nonce="oldnonce123">'
    })
    const errorStates = [
      { headersSent: true, writableEnded: false },
      { headersSent: false, writableEnded: true },
      { headersSent: false, writableEnded: false }
    ]
    for (const state of errorStates) {
      let handlerCalls = 0
      const handler = createArticleResponseFastPathHandler({
        responseStore: nonceStores.responseStore,
        tokenStore: nonceStores.tokenStore,
        handler: async (_request, response) => {
          handlerCalls += 1
          response.statusCode = 500
          response.end("error fallback")
        }
      })
      let urlReads = 0
      const request = {
        method: "GET",
        get url() {
          urlReads += 1
          return urlReads > 1 ? "http://[::1" : "/scp-173"
        },
        headers: fastPathHeaders
      } as unknown as IncomingMessage
      const responseState = {
        statusCode: 200,
        headersSent: state.headersSent,
        writableEnded: state.writableEnded,
        removed: [] as string[],
        ended: false,
        setHeader() {},
        removeHeader(name: string) {
          this.removed.push(name)
        },
        writeHead() {},
        once() {},
        end() {
          this.ended = true
        }
      }
      await handler(request, responseState as unknown as ServerResponse)
      if (state.headersSent || state.writableEnded) {
        assert.equal(handlerCalls, 0)
        assert.equal(responseState.ended, false)
      } else {
        assert.equal(handlerCalls, 1)
        assert.equal(responseState.ended, true)
      }
    }
  })
})

describe("startup readiness coverage", () => {
  const envKeys = ["DEEPWELL_RPC_TOKEN", "DEEPWELL_HOST", "DEEPWELL_PORT"] as const
  let previousEnv: Record<string, string | undefined>
  let previousFetch: typeof fetch

  beforeEach(() => {
    previousEnv = {}
    for (const key of envKeys) previousEnv[key] = process.env[key]
    previousFetch = globalThis.fetch
  })

  afterEach(() => {
    for (const key of envKeys) {
      if (previousEnv[key] === undefined) delete process.env[key]
      else process.env[key] = previousEnv[key]
    }
    globalThis.fetch = previousFetch
  })

  test("startup readiness stops when backoff sleep is aborted", async () => {
    let probeCalls = 0
    const readiness = createStartupReadiness({
      probe: async () => {
        probeCalls += 1
        return false
      },
      sleep: (async () => {
        throw new Error("aborted")
      }) as NonNullable<Parameters<typeof createStartupReadiness>[0]["sleep"]>
    })
    await readiness.start()
    assert.equal(probeCalls, 1)
    assert.equal(readiness.isReady(), false)
    readiness.close()
    assert.equal(readiness.isReady(), false)
  })

  test("startup readiness retries thrown probes and caps randomized backoff", async () => {
    const delays: number[] = []
    let attempts = 0
    const readiness = createStartupReadiness({
      probe: async () => {
        attempts += 1
        if (attempts < 5) throw new Error("unavailable")
        return true
      },
      sleep: (async (duration: number) => {
        delays.push(duration)
      }) as NonNullable<Parameters<typeof createStartupReadiness>[0]["sleep"]>,
      random: () => 1
    })
    await readiness.start()
    assert.equal(readiness.isReady(), true)
    assert.deepEqual(delays, [62, 125, 250, 500])
    readiness.close()
  })

  test("probeStartupDeepwell rejects invalid tokens without fetching", async () => {
    let fetchCalls = 0
    globalThis.fetch = (async () => {
      fetchCalls += 1
      return new Response("{}")
    }) as typeof fetch
    for (const token of [undefined, "", "abc", "A".repeat(64), "a".repeat(63)]) {
      if (token === undefined) delete process.env.DEEPWELL_RPC_TOKEN
      else process.env.DEEPWELL_RPC_TOKEN = token
      assert.equal(await probeStartupDeepwell(new AbortController().signal), false)
    }
    assert.equal(fetchCalls, 0)
  })

  test("probeStartupDeepwell validates the RPC response contract", async () => {
    const token = "a".repeat(64)
    process.env.DEEPWELL_RPC_TOKEN = token
    delete process.env.DEEPWELL_HOST
    delete process.env.DEEPWELL_PORT
    const requests: { url: string; init: RequestInit | undefined }[] = []
    let responseBody: unknown = {
      jsonrpc: "2.0",
      id: 1,
      result: "pong"
    }
    let responseStatus = 200
    globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
      requests.push({ url: String(input), init })
      return new Response(JSON.stringify(responseBody), { status: responseStatus })
    }) as typeof fetch

    assert.equal(await probeStartupDeepwell(new AbortController().signal), true)
    assert.equal(requests.length, 1)
    assert.equal(requests[0].url, "http://localhost:2747/jsonrpc")
    assert.equal(requests[0].init?.method, "POST")
    assert.equal(requests[0].init?.redirect, "error")
    assert.equal(
      (requests[0].init?.headers as Record<string, string>).authorization,
      `Bearer ${token}`
    )
    assert.deepEqual(JSON.parse(String(requests[0].init?.body)), {
      jsonrpc: "2.0",
      method: "ping",
      id: 1
    })
    assert.ok(requests[0].init?.signal instanceof AbortSignal)

    responseStatus = 503
    assert.equal(await probeStartupDeepwell(new AbortController().signal), false)
    responseStatus = 200

    const invalidBodies: unknown[] = [
      { jsonrpc: "1.0", id: 1, result: "pong" },
      { jsonrpc: "2.0", id: 2, result: "pong" },
      { jsonrpc: "2.0", id: 1, result: "" },
      { jsonrpc: "2.0", id: 1, result: 1 },
      { jsonrpc: "2.0", id: 1, result: "pong", error: "failed" },
      { jsonrpc: "2.0", id: 1 }
    ]
    for (const body of invalidBodies) {
      responseBody = body
      assert.equal(await probeStartupDeepwell(new AbortController().signal), false)
    }

    process.env.DEEPWELL_HOST = "::1"
    process.env.DEEPWELL_PORT = "9999"
    responseBody = { jsonrpc: "2.0", id: 1, result: "pong" }
    assert.equal(await probeStartupDeepwell(new AbortController().signal), true)
    assert.equal(requests.at(-1)?.url, "http://[::1]:9999/jsonrpc")
  })
})

describe("Framerail server coverage", () => {
  const envKeys = [
    "HOST",
    "PORT",
    "SOCKET_PATH",
    "WIKIJUMP_STARTUP_READINESS",
    "DEEPWELL_RPC_TOKEN"
  ] as const
  let previousEnv: Record<string, string | undefined>
  let previousConsoleLog: typeof console.log
  let previousSigterm: ((signal: "SIGTERM") => void)[]
  let previousSigint: ((signal: "SIGINT") => void)[]
  let createdHandlerFile = false
  let createdBuildDirectory = false
  const buildDirectory = fileURLToPath(new URL("../build/", import.meta.url))
  const handlerPath = join(buildDirectory, "handler.js")

  beforeEach(() => {
    previousEnv = {}
    for (const key of envKeys) previousEnv[key] = process.env[key]
    previousConsoleLog = console.log
    previousSigterm = [...process.listeners("SIGTERM")]
    previousSigint = [...process.listeners("SIGINT")]
    createdHandlerFile = false
    createdBuildDirectory = false
  })

  afterEach(() => {
    for (const key of envKeys) {
      if (previousEnv[key] === undefined) delete process.env[key]
      else process.env[key] = previousEnv[key]
    }
    console.log = previousConsoleLog
    for (const listener of process.listeners("SIGTERM")) {
      if (!previousSigterm.includes(listener)) {
        process.off("SIGTERM", listener as NodeJS.SignalsListener)
      }
    }
    for (const listener of process.listeners("SIGINT")) {
      if (!previousSigint.includes(listener)) {
        process.off("SIGINT", listener as NodeJS.SignalsListener)
      }
    }
    if (createdHandlerFile) rmSync(handlerPath, { force: true })
    if (createdBuildDirectory) rmSync(buildDirectory, { recursive: true, force: true })
  })

  test("static asset cache control covers fonts and hashed wikidot assets", () => {
    assert.equal(staticAssetCacheControl(undefined), null)
    assert.equal(staticAssetCacheControl("/"), null)
    assert.equal(staticAssetCacheControl("/-/login"), null)
    assert.equal(staticAssetCacheControl("/_app/immutable/app.js"), null)
    assert.equal(
      staticAssetCacheControl("/fonts/a.woff2?v=1"),
      "public, max-age=31536000, immutable"
    )
    assert.equal(
      staticAssetCacheControl("/fonts/a.woff2"),
      "public, max-age=0, must-revalidate"
    )
    for (const prefix of ["/wikidot/", "/common--misc/", "/common--theme/"]) {
      assert.equal(
        staticAssetCacheControl(`${prefix}asset-0123abcd.css`),
        "public, max-age=31536000, immutable"
      )
      assert.equal(
        staticAssetCacheControl(`${prefix}asset.css`),
        "public, max-age=0, must-revalidate"
      )
    }
    assert.equal(resolveFramerailListenHost(undefined), "::")
    assert.equal(resolveFramerailListenHost("127.0.0.1"), "127.0.0.1")
  })

  test("loopback detection and refresh header stripping handle mapped addresses", () => {
    assert.equal(isLoopbackRemoteAddress(undefined), false)
    for (const address of ["127.0.0.1", "127.9.8.7", "::1", "::ffff:127.0.0.1"]) {
      assert.equal(isLoopbackRemoteAddress(address), true, address)
    }
    for (const address of ["10.0.0.1", "::2", "::ffff:10.0.0.1", "local"]) {
      assert.equal(isLoopbackRemoteAddress(address), false, address)
    }

    const requestWithRemote = (remoteAddress: string | undefined) =>
      ({
        headers: { [ARTICLE_RESPONSE_REFRESH_HEADER]: "1" },
        socket: { remoteAddress }
      }) as unknown as IncomingMessage
    for (const remoteAddress of ["127.0.0.1", "::1", "::ffff:127.0.0.1"]) {
      const request = requestWithRemote(remoteAddress)
      stripUntrustedArticleResponseRefreshHeader(request)
      assert.equal(request.headers[ARTICLE_RESPONSE_REFRESH_HEADER], "1")
    }
    for (const remoteAddress of [undefined, "10.0.0.8", "::2"]) {
      const request = requestWithRemote(remoteAddress)
      stripUntrustedArticleResponseRefreshHeader(request)
      assert.equal(request.headers[ARTICLE_RESPONSE_REFRESH_HEADER], undefined)
    }
  })

  test("server applies static cache control through writeHead object and status branches", async () => {
    const lifecycle = createFramerailHttpServer({
      fenceCache: { close() {} },
      fastPathHandler: async (request, response) => {
        const path = request.url ?? ""
        if (path === "/fonts/object") {
          response.writeHead(200, {
            "Content-Type": "font/woff2"
          } as http.OutgoingHttpHeaders)
          response.end("font")
          return
        }
        if (path === "/fonts/existing") {
          response.writeHead(200, {
            "Cache-Control": "private, max-age=1",
            "Content-Type": "font/woff2"
          } as http.OutgoingHttpHeaders)
          response.end("font")
          return
        }
        if (path === "/fonts/header-already-set") {
          response.setHeader("Cache-Control", "public, max-age=5")
          response.writeHead(200, {
            "Content-Type": "font/woff2"
          } as http.OutgoingHttpHeaders)
          response.end("font")
          return
        }
        if (path === "/fonts/partial") {
          response.writeHead(206, {
            "Content-Type": "font/woff2"
          } as http.OutgoingHttpHeaders)
          response.end("font")
          return
        }
        if (path === "/fonts/not-modified") {
          response.writeHead(304, {
            "Content-Type": "font/woff2"
          } as http.OutgoingHttpHeaders)
          response.end()
          return
        }
        if (path === "/fonts/not-found") {
          response.writeHead(404, {
            "Content-Type": "text/plain"
          } as http.OutgoingHttpHeaders)
          response.end("missing")
          return
        }
        if (path === "/fonts/status-message") {
          response.writeHead(200, "OK", {
            "Content-Type": "font/woff2"
          } as http.OutgoingHttpHeaders)
          response.end("font")
          return
        }
        if (path === "/fonts/raw-array") {
          response.writeHead(200, ["Content-Type", "font/woff2"])
          response.end("font")
          return
        }
        if (path === "/fonts/no-headers") {
          response.writeHead(200)
          response.end("font")
          return
        }
        response.writeHead(200, { "Content-Type": "text/plain" })
        response.end("page")
      }
    })
    const { origin } = await listenServer(lifecycle.server)
    try {
      const object = await rawFetch(`${origin}/fonts/object`)
      assert.equal(
        object.headers.get("cache-control"),
        "public, max-age=0, must-revalidate"
      )
      const existing = await rawFetch(`${origin}/fonts/existing`)
      assert.equal(existing.headers.get("cache-control"), "private, max-age=1")
      const headerAlreadySet = await rawFetch(`${origin}/fonts/header-already-set`)
      assert.equal(headerAlreadySet.headers.get("cache-control"), "public, max-age=5")
      const partial = await requestRaw(`${origin}/fonts/partial`)
      assert.equal(partial.status, 206)
      assert.equal(partial.headers["cache-control"], "public, max-age=0, must-revalidate")
      const notModified = await requestRaw(`${origin}/fonts/not-modified`)
      assert.equal(notModified.status, 304)
      assert.equal(
        notModified.headers["cache-control"],
        "public, max-age=0, must-revalidate"
      )
      const notFound = await rawFetch(`${origin}/fonts/not-found`)
      assert.equal(notFound.status, 404)
      assert.equal(notFound.headers.get("cache-control"), null)
      const statusMessage = await rawFetch(`${origin}/fonts/status-message`)
      assert.equal(
        statusMessage.headers.get("cache-control"),
        "public, max-age=0, must-revalidate"
      )
      const rawArray = await rawFetch(`${origin}/fonts/raw-array`)
      assert.equal(
        rawArray.headers.get("cache-control"),
        "public, max-age=0, must-revalidate"
      )
      const noHeaders = await rawFetch(`${origin}/fonts/no-headers`)
      assert.equal(
        noHeaders.headers.get("cache-control"),
        "public, max-age=0, must-revalidate"
      )
      const page = await rawFetch(`${origin}/`)
      assert.equal(page.status, 200)
      assert.equal(page.headers.get("cache-control"), null)
    } finally {
      await closeHttpServer(lifecycle.server)
    }
  })

  test("server readiness gate, handler errors, and close lifecycle", async () => {
    let ready = false
    let closeCalls = 0
    const readiness = {
      isReady: () => ready,
      start: async () => {},
      close: () => {
        closeCalls += 1
      }
    }
    let fenceCloseCalls = 0
    let resourceCloseCalls = 0
    const lifecycle = createFramerailHttpServer({
      readiness,
      fenceCache: {
        close: () => {
          fenceCloseCalls += 1
        }
      },
      closeResources: () => {
        resourceCloseCalls += 1
      },
      fastPathHandler: async (request, response) => {
        if (request.url === "/throw-string") {
          const failure = { message: "string failure" }
          throw failure
        }
        if (request.url === "/throw-error") throw new Error("error failure")
        if (request.url === "/throw-after-headers") {
          response.writeHead(200, { "Content-Type": "text/plain" })
          response.end("already sent")
          throw new Error("late failure")
        }
        response.statusCode = 200
        response.end("application")
      }
    })
    const { origin } = await listenServer(lifecycle.server)
    try {
      for (const path of ["/", "/-/startup-ready"]) {
        const response = await rawFetch(`${origin}${path}`)
        assert.equal(response.status, 503)
        assert.equal(response.headers.get("cache-control"), "no-store")
        assert.equal(response.headers.get("content-type"), "text/plain; charset=utf-8")
        assert.equal(await response.text(), "Wikijump is starting\n")
      }
      ready = true
      const readyResponse = await rawFetch(`${origin}/-/startup-ready`)
      assert.equal(readyResponse.status, 200)
      assert.equal(await readyResponse.text(), "Ready\n")
      const application = await rawFetch(`${origin}/`)
      assert.equal(await application.text(), "application")

      const stringError = await rawFetch(`${origin}/throw-string`)
      assert.equal(stringError.status, 500)
      assert.equal(await stringError.text(), "Internal Server Error")
      const errorResponse = await rawFetch(`${origin}/throw-error`)
      assert.equal(errorResponse.status, 500)
      assert.equal(await errorResponse.text(), "error failure")
      const lateError = await rawFetch(`${origin}/throw-after-headers`)
      assert.equal(lateError.status, 200)
      assert.equal(await lateError.text(), "already sent")
    } finally {
      lifecycle.closeServer()
    }
    assert.equal(closeCalls, 1)
    assert.equal(fenceCloseCalls, 1)
    assert.equal(resourceCloseCalls, 1)
  })

  test("loopback article refresh copies headers, maps wildcard hosts, and skips failed warmup", async () => {
    const seen: {
      method: string | undefined
      url: string | undefined
      headers: IncomingMessage["headers"]
    }[] = []
    const server = http.createServer((request, response) => {
      seen.push({ method: request.method, url: request.url, headers: request.headers })
      if (request.url === "/unavailable") {
        response.statusCode = 503
        response.end("unavailable")
        return
      }
      response.statusCode = 200
      response.end("ok")
    })
    const { port } = await listenServer(server)
    try {
      const refresh = createLoopbackArticleResponseRefreshRequest({
        host: "127.0.0.1",
        port
      })
      await refresh({
        headers: {
          accept: "text/html",
          "accept-language": ["ja-JP", "en-US"],
          "user-agent": "coverage-test",
          "x-wikijump-site-id": String(SITE_ID)
        }
      } as unknown as IncomingMessage)
      assert.equal(seen.length, 2)
      assert.equal(seen[0].method, "GET")
      assert.equal(seen[0].url, "/")
      assert.equal(seen[0].headers["accept-encoding"], "br")
      assert.equal(
        seen[0].headers[ARTICLE_RESPONSE_REFRESH_HEADER],
        ARTICLE_RESPONSE_REFRESH_SECRET
      )
      assert.equal(seen[0].headers["accept-language"], "ja-JP, en-US")
      assert.equal(seen[1].method, "HEAD")
      assert.equal(seen[1].headers[ARTICLE_RESPONSE_REFRESH_HEADER], undefined)

      await refresh({
        url: "/unavailable",
        headers: {}
      } as unknown as IncomingMessage)
      assert.equal(seen.length, 3)
      assert.equal(seen[2].url, "/unavailable")
    } finally {
      await closeHttpServer(server)
    }

    for (const [listenHost, refreshHost] of [
      ["127.0.0.1", "0.0.0.0"],
      ["::1", "::"]
    ]) {
      const hostServer = http.createServer((_request, response) => {
        response.statusCode = 200
        response.end("ok")
      })
      const { port: hostPort } = await listenServer(hostServer, listenHost)
      try {
        const refresh = createLoopbackArticleResponseRefreshRequest({
          host: refreshHost,
          port: hostPort
        })
        await refresh({ url: "/scp-173", headers: {} } as unknown as IncomingMessage)
      } finally {
        await closeHttpServer(hostServer)
      }
    }
  })

  test("loopback article refresh times out and propagates connection errors", async () => {
    const hangingServer = http.createServer(() => {})
    const { port } = await listenServer(hangingServer)
    try {
      const refresh = createLoopbackArticleResponseRefreshRequest({
        host: "127.0.0.1",
        port,
        timeoutMs: 10
      })
      await assert.rejects(
        refresh({ url: "/scp-173", headers: {} } as unknown as IncomingMessage),
        /article response refresh timed out/
      )
    } finally {
      hangingServer.closeAllConnections?.()
      await closeHttpServer(hangingServer)
    }

    const closedPort = await freeTcpPort()
    const refused = createLoopbackArticleResponseRefreshRequest({
      host: "127.0.0.1",
      port: closedPort,
      timeoutMs: 200
    })
    await assert.rejects(
      refused({ url: "/scp-173", headers: {} } as unknown as IncomingMessage)
    )

    const brokenServer = http.createServer((_request, response) => {
      response.writeHead(200, { "Content-Length": "100" })
      response.write("partial")
      response.socket?.destroy()
    })
    const { port: brokenPort } = await listenServer(brokenServer)
    try {
      const brokenRefresh = createLoopbackArticleResponseRefreshRequest({
        host: "127.0.0.1",
        port: brokenPort,
        timeoutMs: 500
      })
      await assert.rejects(
        brokenRefresh({ url: "/scp-173", headers: {} } as unknown as IncomingMessage)
      )
    } finally {
      brokenServer.closeAllConnections?.()
      await closeHttpServer(brokenServer)
    }
  })

  test("refreshArticleResponseThroughServer handles unavailable listeners and live servers", async () => {
    const request = { url: "/scp-173", headers: {} } as unknown as IncomingMessage
    assert.equal(await refreshArticleResponseThroughServer(null, request), undefined)
    assert.equal(
      await refreshArticleResponseThroughServer(
        { listening: false, address: () => null } as unknown as Server,
        request
      ),
      undefined
    )
    assert.equal(
      await refreshArticleResponseThroughServer(
        {
          listening: true,
          address: () => "/tmp/framerail-test.sock"
        } as unknown as Server,
        request
      ),
      undefined
    )

    const seen: string[] = []
    const server = http.createServer((incoming, response) => {
      seen.push(`${incoming.method} ${incoming.url}`)
      response.statusCode = 200
      response.end("ok")
    })
    await listenServer(server)
    try {
      assert.equal(
        await refreshArticleResponseThroughServer(server, request, { timeoutMs: 1000 }),
        undefined
      )
      assert.deepEqual(seen, ["GET /scp-173", "HEAD /scp-173"])
    } finally {
      await closeHttpServer(server)
    }
  })

  test("Framerail server runtime serves cached articles and resets owned stores", async () => {
    const fixture = await createFastPathFixtureStore()
    let responseResets = 0
    let tokenResets = 0
    const cacheStores = {
      responseStore: {
        ...fixture.responseStore,
        reset: () => {
          responseResets += 1
        }
      },
      tokenStore: {
        ...fixture.tokenStore,
        reset: () => {
          tokenResets += 1
        }
      }
    }
    const runtime = createFramerailServerRuntime({
      cacheStores,
      handler: async (_request, response) => {
        response.statusCode = 209
        response.end("fallback")
      }
    })
    const { origin } = await listenServer(runtime.server)
    try {
      const hit = await rawFetch(`${origin}/scp-173`, { headers: fastPathHeaders })
      assert.equal(hit.status, 200)
      assert.equal(
        await hit.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
    } finally {
      const closed = new Promise<void>((resolve) => {
        runtime.server.once("close", () => resolve())
      })
      runtime.closeServer()
      await closed
    }
    assert.equal(responseResets, 1)
    assert.equal(tokenResets, 1)
  })

  test("Framerail server runtime survives null stores and refreshes expiring entries", async () => {
    const nullRuntime = createFramerailServerRuntime({
      cacheStores: { responseStore: null, tokenStore: null },
      handler: async (request, response) => {
        if (request.url === "/other") {
          response.statusCode = 209
          response.end("other")
          return
        }
        response.statusCode = 200
        response.end("fresh")
      }
    })
    const { origin } = await listenServer(nullRuntime.server)
    try {
      const response = await rawFetch(`${origin}/scp-173`, { headers: fastPathHeaders })
      assert.equal(response.status, 200)
      assert.equal(await response.text(), "fresh")
      const other = await rawFetch(`${origin}/other`, { headers: fastPathHeaders })
      assert.equal(other.status, 209)
      assert.equal(await other.text(), "other")
      await new Promise((resolve) => setImmediate(resolve))
    } finally {
      const closed = new Promise<void>((resolve) => {
        nullRuntime.server.once("close", () => resolve())
      })
      nullRuntime.closeServer()
      await closed
    }

    const stores = await createFastPathFenceBackedStores()
    await seedFastPathStoreEntry(stores, {
      writtenAt: Date.now() - 46_000
    })
    let fallbackCalls = 0
    const runtime = createFramerailServerRuntime({
      cacheStores: stores,
      handler: async (request, response) => {
        fallbackCalls += 1
        if (request.method === "HEAD") {
          response.statusCode = 404
          response.end()
          return
        }
        response.statusCode = 200
        response.end("refreshed")
      }
    })
    const { origin: refreshOrigin } = await listenServer(runtime.server)
    try {
      const response = await rawFetch(`${refreshOrigin}/scp-173`, {
        headers: fastPathHeaders
      })
      assert.equal(response.status, 200)
      assert.equal(
        await response.text(),
        "<!doctype html><html><body>cached article</body></html>"
      )
      const deadline = Date.now() + 3000
      while (fallbackCalls === 0 && Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 10))
      }
      assert.ok(fallbackCalls >= 1)
    } finally {
      const closed = new Promise<void>((resolve) => {
        runtime.server.once("close", () => resolve())
      })
      runtime.closeServer()
      await closed
    }
  })

  test("startFramerailServer listens with and without startup readiness", async () => {
    if (!existsSync(handlerPath)) {
      if (!existsSync(buildDirectory)) {
        mkdirSync(buildDirectory, { recursive: true })
        createdBuildDirectory = true
      }
      writeFileSync(
        handlerPath,
        [
          "export const handler = (_request, response) => {",
          "  response.statusCode = 200",
          '  response.setHeader("content-type", "text/plain")',
          '  response.end("temporary handler")',
          "}",
          ""
        ].join("\n"),
        "utf8"
      )
      createdHandlerFile = true
    }

    for (const readinessFlag of [undefined, "true"]) {
      if (readinessFlag === undefined) delete process.env.WIKIJUMP_STARTUP_READINESS
      else process.env.WIKIJUMP_STARTUP_READINESS = readinessFlag
      process.env.HOST = "127.0.0.1"
      process.env.PORT = "0"
      delete process.env.SOCKET_PATH
      process.env.DEEPWELL_RPC_TOKEN = "invalid"

      const logs: string[] = []
      console.log = (...args: unknown[]) => {
        logs.push(args.map((arg) => String(arg)).join(" "))
      }
      const lifecycle = await startFramerailServer()
      try {
        if (!lifecycle.server.listening) {
          await new Promise<void>((resolve, reject) => {
            lifecycle.server.once("listening", resolve)
            lifecycle.server.once("error", reject)
          })
        }
        const address = lifecycle.server.address() as AddressInfo
        assert.equal(typeof address, "object")
        const deadline = Date.now() + 1000
        while (
          !logs.some((line) => line.startsWith("Listening on")) &&
          Date.now() < deadline
        ) {
          await new Promise((resolve) => setTimeout(resolve, 5))
        }
        assert.equal(
          logs.some((line) => line.startsWith("Listening on")),
          true
        )
        const response = await rawFetch(`http://127.0.0.1:${address.port}/about`)
        if (readinessFlag === "true") {
          assert.equal(response.status, 503)
          assert.equal(await response.text(), "Wikijump is starting\n")
        } else {
          assert.equal(response.status, 200)
          assert.equal(await response.text(), "temporary handler")
        }
      } finally {
        const closed = new Promise<void>((resolve) => {
          if (!lifecycle.server.listening) {
            resolve()
            return
          }
          lifecycle.server.once("close", () => resolve())
        })
        lifecycle.closeServer()
        await closed
      }
    }
  })

  test("startFramerailServer binds SOCKET_PATH with the default port value", async () => {
    if (!existsSync(handlerPath)) {
      if (!existsSync(buildDirectory)) {
        mkdirSync(buildDirectory, { recursive: true })
        createdBuildDirectory = true
      }
      writeFileSync(
        handlerPath,
        [
          "export const handler = (_request, response) => {",
          "  response.statusCode = 200",
          '  response.setHeader("content-type", "text/plain")',
          '  response.end("temporary handler")',
          "}",
          ""
        ].join("\n"),
        "utf8"
      )
      createdHandlerFile = true
    }
    delete process.env.WIKIJUMP_STARTUP_READINESS
    delete process.env.HOST
    delete process.env.PORT
    delete process.env.DEEPWELL_RPC_TOKEN
    const socketPath = join(
      tmpdir(),
      `wikijump-framerail-socket-${process.pid}-${Date.now()}.sock`
    )
    process.env.SOCKET_PATH = socketPath
    const logs: string[] = []
    console.log = (...args: unknown[]) => {
      logs.push(args.map((arg) => String(arg)).join(" "))
    }
    const lifecycle = await startFramerailServer()
    try {
      if (!lifecycle.server.listening) {
        await new Promise<void>((resolve, reject) => {
          lifecycle.server.once("listening", resolve)
          lifecycle.server.once("error", reject)
        })
      }
      const deadline = Date.now() + 1000
      while (
        !logs.some((line) => line.startsWith("Listening on")) &&
        Date.now() < deadline
      ) {
        await new Promise((resolve) => setTimeout(resolve, 5))
      }
      assert.equal(
        logs.some((line) => line === `Listening on ${socketPath}`),
        true
      )
    } finally {
      const closed = new Promise<void>((resolve) => {
        if (!lifecycle.server.listening) {
          resolve()
          return
        }
        lifecycle.server.once("close", () => resolve())
      })
      lifecycle.closeServer()
      await closed
      rmSync(socketPath, { force: true })
    }
  })
})
