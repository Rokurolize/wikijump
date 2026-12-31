import { strict as assert } from "node:assert"
import test from "node:test"

import {
  buildAnonymousArticleResponseCacheFences,
  buildAnonymousArticleResponseCacheKey,
  buildAnonymousArticleResponseCacheMetadata,
  buildAnonymousArticleResponseTokenKey,
  buildAnonymousPermissionFenceKeys,
  buildPublicContentFenceKey,
  configureArticleResponseRefreshSecret
} from "../src/lib/server/cache/article-response/index.ts"
import { configureArticleResponseCacheStores } from "../src/lib/server/cache/article-response/runtime.ts"
import { client as deepwellClient } from "../src/lib/server/deepwell/index.ts"
import {
  BACKEND_LOCALES,
  DEEPWELL_ARTICLE_PAGE_CACHE_KEY,
  PERMISSION_FENCE,
  PUBLIC_CONTENT_FENCE,
  REQUEST_HOST,
  REQUEST_LOCALES,
  SITE_ID,
  SITE_SLUG,
  createFastPathFenceBackedStores,
  seedFastPathStoreEntry
} from "./article-response-fast-path/helpers.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"
import {
  WIKIDOT_REQUEST_INFO_MARKER,
  buildWikidotRequestInfo
} from "../src/lib/server/wikidot-request-info.ts"

const moduleHooks = registerNodeTestModuleHooks()
const { handle: svelteKitHandle } = await import("../src/hooks.server.ts")
moduleHooks.deregister()

type TestHandle = (input: {
  event: unknown
  resolve: (
    event: unknown,
    options?: {
      transformPageChunk?: (input: { html: string }) => string
    }
  ) => Response | Promise<Response>
}) => Promise<Response>

const testHandle = svelteKitHandle as unknown as TestHandle
const TEST_REFRESH_SECRET = "test-article-response-refresh-secret"

const articleRequest = (refresh: boolean) =>
  new Request(`http://${REQUEST_HOST}/scp-173`, {
    headers: {
      "accept-language": "ja-JP,en-US;q=0.8",
      "x-wikijump-site-id": String(SITE_ID),
      "x-wikijump-site-slug": SITE_SLUG,
      ...(refresh ? { "x-wikijump-article-response-refresh": TEST_REFRESH_SECRET } : {})
    }
  })

const articleEvent = (request: Request, locals: Record<string, unknown>) => ({
  request,
  url: new URL(request.url),
  cookies: { get: () => undefined },
  locals,
  params: { slug: "scp-173", extra: "" },
  route: { id: "/(app)/[slug]/[...extra]" }
})

test("the internal article refresh bypasses the read and renews both cache writes", async () => {
  const resetRefreshSecret = configureArticleResponseRefreshSecret(TEST_REFRESH_SECRET)
  const stores = await createFastPathFenceBackedStores()
  const { cacheKey, tokenKey } = await seedFastPathStoreEntry(stores, {
    writtenAt: 1000
  })
  const resetStores = configureArticleResponseCacheStores(stores)

  try {
    const cachedLocals: Record<string, unknown> = {}
    let cachedResolveCalls = 0
    const cached = await testHandle({
      event: articleEvent(articleRequest(false), cachedLocals),
      resolve: () => {
        cachedResolveCalls += 1
        return new Response("authoritative article")
      }
    })
    assert.equal(cachedResolveCalls, 0)
    assert.equal(
      await cached.text(),
      "<!doctype html><html><body>cached article</body></html>"
    )

    const refreshMetadata = buildAnonymousArticleResponseCacheMetadata({
      siteId: SITE_ID,
      siteSlug: SITE_SLUG,
      requestHost: REQUEST_HOST,
      requestLocales: REQUEST_LOCALES,
      backendLocales: BACKEND_LOCALES,
      deepwellArticlePageCacheKey: DEEPWELL_ARTICLE_PAGE_CACHE_KEY,
      publicContentFence: PUBLIC_CONTENT_FENCE,
      permissionFence: PERMISSION_FENCE
    })
    const refreshLocals: Record<string, unknown> = {}
    let refreshResolveCalls = 0
    const writeStartedAt = Date.now()
    const refreshed = await testHandle({
      event: articleEvent(articleRequest(true), refreshLocals),
      resolve: () => {
        refreshResolveCalls += 1
        refreshLocals.anonymousArticleResponseCacheMetadata = refreshMetadata
        return new Response("refreshed authoritative article", {
          status: 200,
          headers: { "content-type": "text/html; charset=utf-8" }
        })
      }
    })
    assert.equal(refreshResolveCalls, 1)
    assert.equal(await refreshed.text(), "refreshed authoritative article")

    const cachedValue = await stores.responseStore.get(cacheKey)
    assert.equal(typeof cachedValue, "string")
    assert.equal(
      JSON.parse(cachedValue as string).body,
      "refreshed authoritative article"
    )
    const tokenValue = await stores.tokenStore.get(tokenKey)
    assert.equal(typeof tokenValue, "string")
    const token = JSON.parse(tokenValue as string)
    assert.equal(token.articlePageCacheKey, DEEPWELL_ARTICLE_PAGE_CACHE_KEY)
    assert.equal(typeof token.writtenAt, "number")
    assert.equal(token.writtenAt >= writeStartedAt, true)
  } finally {
    resetStores()
    resetRefreshSecret()
  }
})

test("SSR hook transforms the exempt response with all shell options", async () => {
  const previousEnvironment = process.env.FRAMERAIL_ENV
  process.env.FRAMERAIL_ENV = "local"
  const info = buildWikidotRequestInfo({
    domain: REQUEST_HOST,
    site: { site_id: SITE_ID, slug: SITE_SLUG, locale: "ja-corrections" },
    page: { page_id: 3000011662, page_category_id: 100000053, slug: "scp-173" }
  })
  const html = `<html lang="en"><head><meta data-wikidot-document-language /><script data-wikidot-request-info nonce="test">${WIKIDOT_REQUEST_INFO_MARKER}</script></head><body id="html-body">body</body></html>`

  try {
    let transformed = ""
    const response = await testHandle({
      event: {
        request: new Request(`http://localhost:34091/xml-rpc-api.php?_wj_compare_pane=1`),
        url: new URL("http://localhost:34091/xml-rpc-api.php?_wj_compare_pane=1"),
        cookies: { get: () => undefined },
        locals: {
          wikidotRequestInfo: info,
          siteLocale: "ja-corrections",
          wikidotDocument: true
        },
        params: {},
        route: { id: "/printer--friendly/[...path]" }
      },
      resolve: (_event, options) => {
        transformed = options?.transformPageChunk?.({ html }) ?? html
        return new Response(transformed)
      }
    })

    assert.equal(response.status, 200)
    assert.match(transformed, /class="print-body"/u)
    assert.match(transformed, /content-language" content="ja-corrections"/u)
    assert.match(transformed, /WIKIREQUEST\.info\.pageId = 3000011662/u)
    assert.match(transformed, /compare-pane-bridge\.js/u)
  } finally {
    if (previousEnvironment === undefined) delete process.env.FRAMERAIL_ENV
    else process.env.FRAMERAIL_ENV = previousEnvironment
  }
})

test("SSR hook skips Deepwell metadata fallback on clean token misses and evicted responses", async () => {
  const originalRequest = deepwellClient.request.bind(deepwellClient)
  let metadataCalls = 0
  deepwellClient.request = (async (method: string) => {
    if (method === "article_view_cache_metadata") {
      metadataCalls += 1
      return {
        article_page_cache_key: DEEPWELL_ARTICLE_PAGE_CACHE_KEY,
        public_content_cache_fence: PUBLIC_CONTENT_FENCE,
        anonymous_permission_cache_fence: PERMISSION_FENCE
      }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }) as typeof deepwellClient.request

  const stores = await createFastPathFenceBackedStores()
  const resetStores = configureArticleResponseCacheStores(stores)
  try {
    let resolveCalls = 0
    const missResponse = await testHandle({
      event: articleEvent(articleRequest(false), {}),
      resolve: () => {
        resolveCalls += 1
        return new Response("uncacheable cross-site article")
      }
    })
    assert.equal(resolveCalls, 1)
    assert.equal(metadataCalls, 0)
    assert.equal(await missResponse.text(), "uncacheable cross-site article")

    const tokenMetadata = buildAnonymousArticleResponseCacheFences({
      siteId: SITE_ID,
      siteSlug: SITE_SLUG,
      requestHost: REQUEST_HOST,
      route: { slug: "scp-173", extra: "" },
      requestLocales: REQUEST_LOCALES,
      backendLocales: BACKEND_LOCALES,
      publicContentFence: PUBLIC_CONTENT_FENCE,
      permissionFence: PERMISSION_FENCE
    })
    await stores.tokenStore.set(
      buildAnonymousArticleResponseTokenKey(tokenMetadata!),
      JSON.stringify({
        articlePageCacheKey: DEEPWELL_ARTICLE_PAGE_CACHE_KEY,
        writtenAt: 1000
      })
    )
    const evictedResponse = await testHandle({
      event: articleEvent(articleRequest(false), {}),
      resolve: () => {
        resolveCalls += 1
        return new Response("evicted article")
      }
    })
    assert.equal(resolveCalls, 2)
    assert.equal(metadataCalls, 0)
    assert.equal(await evictedResponse.text(), "evicted article")

    const resetThrowingResponseStore = configureArticleResponseCacheStores({
      tokenStore: stores.tokenStore,
      responseStore: {
        async get() {
          throw new Error("response store unavailable")
        },
        async set() {
          return false
        }
      }
    })
    try {
      const storeErrorResponse = await testHandle({
        event: articleEvent(articleRequest(false), {}),
        resolve: () => {
          resolveCalls += 1
          return new Response("resolved after response error")
        }
      })
      assert.equal(resolveCalls, 3)
      assert.equal(metadataCalls, 0)
      assert.equal(await storeErrorResponse.text(), "resolved after response error")
    } finally {
      resetThrowingResponseStore()
    }
  } finally {
    resetStores()
    deepwellClient.request = originalRequest
  }
})

test("SSR hook falls back to Deepwell metadata when token store is missing or unhealthy", async () => {
  const originalRequest = deepwellClient.request.bind(deepwellClient)
  const stores = await createFastPathFenceBackedStores()
  const metadata = buildAnonymousArticleResponseCacheMetadata({
    siteId: SITE_ID,
    siteSlug: SITE_SLUG,
    requestHost: REQUEST_HOST,
    requestLocales: REQUEST_LOCALES,
    backendLocales: BACKEND_LOCALES,
    deepwellArticlePageCacheKey: DEEPWELL_ARTICLE_PAGE_CACHE_KEY,
    publicContentFence: PUBLIC_CONTENT_FENCE,
    permissionFence: PERMISSION_FENCE
  })
  const cacheKey = buildAnonymousArticleResponseCacheKey(metadata!)
  await stores.responseStore.set(
    cacheKey,
    JSON.stringify({
      status: 200,
      headers: [["content-type", "text/html; charset=utf-8"]],
      body: "fallback cached article"
    })
  )

  let metadataCalls = 0
  let metadataMode: "hit" | "null" | "throw" = "hit"
  deepwellClient.request = (async (method: string) => {
    if (method !== "article_view_cache_metadata") {
      throw new Error(`Unexpected Deepwell method ${method}`)
    }
    metadataCalls += 1
    if (metadataMode === "throw") throw new Error("deepwell unavailable")
    if (metadataMode === "null") {
      return {
        article_page_cache_key: null,
        public_content_cache_fence: null,
        anonymous_permission_cache_fence: null
      }
    }
    return {
      article_page_cache_key: DEEPWELL_ARTICLE_PAGE_CACHE_KEY,
      public_content_cache_fence: PUBLIC_CONTENT_FENCE,
      anonymous_permission_cache_fence: PERMISSION_FENCE
    }
  }) as typeof deepwellClient.request

  try {
    const resetNoTokenStore = configureArticleResponseCacheStores({
      responseStore: stores.responseStore,
      tokenStore: null
    })
    try {
      const response = await testHandle({
        event: articleEvent(articleRequest(false), {}),
        resolve: () => new Response("unexpected resolve")
      })
      assert.equal(await response.text(), "fallback cached article")
      assert.equal(metadataCalls, 1)

      metadataMode = "null"
      const miss = await testHandle({
        event: articleEvent(articleRequest(false), {}),
        resolve: () => new Response("resolved on null metadata")
      })
      assert.equal(await miss.text(), "resolved on null metadata")
      assert.equal(metadataCalls, 2)

      metadataMode = "throw"
      const afterError = await testHandle({
        event: articleEvent(articleRequest(false), {}),
        resolve: () => new Response("resolved after metadata error")
      })
      assert.equal(await afterError.text(), "resolved after metadata error")
      assert.equal(metadataCalls, 3)
    } finally {
      resetNoTokenStore()
    }

    metadataMode = "hit"
    const resetBadFenceStore = configureArticleResponseCacheStores({
      responseStore: stores.responseStore,
      tokenStore: {
        async get() {
          return "not-a-fence"
        },
        async set() {
          return true
        }
      }
    })
    try {
      const response = await testHandle({
        event: articleEvent(articleRequest(false), {}),
        resolve: () => new Response("unexpected resolve")
      })
      assert.equal(await response.text(), "fallback cached article")
      assert.equal(metadataCalls, 4)
    } finally {
      resetBadFenceStore()
    }

    const { siteKey, userKey } = buildAnonymousPermissionFenceKeys(SITE_ID)
    const publicKey = buildPublicContentFenceKey(SITE_ID)
    const resetMalformedTokenStore = configureArticleResponseCacheStores({
      responseStore: stores.responseStore,
      tokenStore: {
        async get(key) {
          if (key === publicKey) return PUBLIC_CONTENT_FENCE
          if (key === siteKey) return "0"
          if (key === userKey) return "0"
          return "{not-json"
        },
        async set() {
          return true
        }
      }
    })
    try {
      const response = await testHandle({
        event: articleEvent(articleRequest(false), {}),
        resolve: () => new Response("unexpected resolve")
      })
      assert.equal(await response.text(), "fallback cached article")
      assert.equal(metadataCalls, 5)
    } finally {
      resetMalformedTokenStore()
    }
  } finally {
    deepwellClient.request = originalRequest
  }
})
