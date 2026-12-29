import { strict as assert } from "node:assert"
import test from "node:test"

import {
  buildAnonymousArticleResponseCacheMetadata,
  configureArticleResponseRefreshSecret
} from "../src/lib/server/cache/article-response/index.ts"
import { configureArticleResponseCacheStores } from "../src/lib/server/cache/article-response/runtime.ts"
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

const moduleHooks = registerNodeTestModuleHooks()
const { handle: svelteKitHandle } = await import("../src/hooks.server.ts")
moduleHooks.deregister()

type TestHandle = (input: {
  event: unknown
  resolve: () => Response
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
