import {
  ARTICLE_RESPONSE_REFRESH_HEADER,
  isArticleResponseRefreshHeader,
  buildAnonymousArticleResponseCacheFences,
  buildAnonymousArticleResponseCacheMetadata,
  canConsiderAnonymousArticleResponseCache,
  readAnonymousArticleResponseCacheFences,
  readAnonymousArticleResponseCache,
  readAnonymousArticleResponseTokenLookup,
  writeAnonymousArticleResponseToken,
  writeAnonymousArticleResponseCache
} from "$lib/server/cache/article-response/index"
import { getArticleResponseCacheStores } from "$lib/server/cache/article-response/runtime"
import { handleCachedRequest } from "$lib/server/cache/request-orchestration"
import { articleViewCacheMetadata } from "$lib/server/deepwell/views"
import {
  getPreloadBackendLocales,
  getPreloadRequestLocales
} from "$lib/server/load/preload"
import { resolveCookieSessionToken } from "$lib/server/auth/get-session"
import { storeRequestContext } from "$lib/server/request-context"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { parseDeploymentEnvironment } from "$lib/server/deployment-environment"
import {
  applyStaticSecurityHeaders,
  isLoopbackOrigin
} from "$lib/server/security-headers"
import { canonicalizeRequestUrl } from "$lib/server/url-hygiene"
import {
  transformWikidotSsrHtml,
  requestHostFromRequest
} from "$lib/server/wikidot-request-info"
import type { RequestEvent } from "@sveltejs/kit"
import type { Handle } from "@sveltejs/kit/hooks"

const SITE_CONTEXT_EXEMPT_PATHS = new Set(["/xml-rpc-api.php"])
const PRINTER_FRIENDLY_ROUTE = "/printer--friendly/[...path]"
const ARTICLE_PAGE_ROUTE = "/(app)/[slug]/[...extra]"

function getArticleRoute(event: RequestEvent) {
  return event.params.slug || event.params.extra
    ? { slug: event.params.slug, extra: event.params.extra }
    : null
}

function canUseAnonymousArticleResponseCache(
  event: RequestEvent,
  siteId: number,
  siteSlug: string,
  requestUrl: URL
) {
  return canConsiderAnonymousArticleResponseCache({
    method: event.request.method,
    routeId: event.route.id,
    url: event.url,
    requestUrl,
    siteId,
    siteSlug,
    route: getArticleRoute(event),
    cookieHeader: event.request.headers.get("cookie")
  })
}

async function readAnonymousArticleResponseFromDeepwellMetadata({
  siteId,
  siteSlug,
  requestHost,
  requestLocales,
  backendLocales,
  route,
  responseStore
}: {
  siteId: number
  siteSlug: string
  requestHost: string
  requestLocales: string[]
  backendLocales: string[]
  route: ReturnType<typeof getArticleRoute>
  responseStore: ReturnType<typeof getArticleResponseCacheStores>["responseStore"]
}) {
  try {
    const cacheMetadata = await articleViewCacheMetadata(siteId, backendLocales, route)
    const metadata = buildAnonymousArticleResponseCacheMetadata({
      siteId,
      siteSlug,
      requestHost,
      requestLocales,
      backendLocales,
      deepwellArticlePageCacheKey: cacheMetadata.article_page_cache_key,
      publicContentFence: cacheMetadata.public_content_cache_fence,
      permissionFence: cacheMetadata.anonymous_permission_cache_fence
    })
    if (!metadata) return null

    return await readAnonymousArticleResponseCache({
      store: responseStore,
      metadata
    })
  } catch {
    return null
  }
}

async function readAnonymousArticleResponseCacheForEvent(
  event: RequestEvent,
  siteId: number,
  siteSlug: string,
  requestUrl: URL,
  responseStore: ReturnType<typeof getArticleResponseCacheStores>["responseStore"],
  tokenStore: ReturnType<typeof getArticleResponseCacheStores>["tokenStore"]
) {
  const route = getArticleRoute(event)
  const requestLocales = getPreloadRequestLocales(event.request)
  const backendLocales = getPreloadBackendLocales(requestLocales)
  const gate = canUseAnonymousArticleResponseCache(event, siteId, siteSlug, requestUrl)

  if (!gate.cacheable) return null
  const requestHost = requestHostFromRequest(event.request)
  const readFallback = () =>
    readAnonymousArticleResponseFromDeepwellMetadata({
      siteId,
      siteSlug,
      requestHost,
      requestLocales,
      backendLocales,
      route,
      responseStore
    })

  if (!tokenStore) return readFallback()

  const fences = await readAnonymousArticleResponseCacheFences({
    store: tokenStore,
    siteId
  })
  if (!fences) return readFallback()

  const tokenMetadata = buildAnonymousArticleResponseCacheFences({
    siteId,
    siteSlug,
    requestHost,
    route,
    requestLocales,
    backendLocales,
    publicContentFence: fences.publicContentFence,
    permissionFence: fences.permissionFence
  })
  const tokenLookup = await readAnonymousArticleResponseTokenLookup({
    store: tokenStore,
    tokenMetadata
  })
  if (tokenLookup.status === "error") return readFallback()
  if (tokenLookup.status === "miss") return null

  const metadata = buildAnonymousArticleResponseCacheMetadata({
    siteId,
    siteSlug,
    requestHost,
    requestLocales,
    backendLocales,
    deepwellArticlePageCacheKey: tokenLookup.value.articlePageCacheKey,
    publicContentFence: fences.publicContentFence,
    permissionFence: fences.permissionFence
  })
  try {
    return await readAnonymousArticleResponseCache({
      store: responseStore,
      metadata
    })
  } catch {
    return null
  }
}

export const handle: Handle = async ({ event, resolve }) => {
  const { request, cookies, locals, params } = event
  const { responseStore, tokenStore } = getArticleResponseCacheStores()
  const bypassArticleResponseCacheRead = isArticleResponseRefreshHeader(
    request.headers.get(ARTICLE_RESPONSE_REFRESH_HEADER)
  )
  const isLocalComparePane =
    parseDeploymentEnvironment() === "local" &&
    event.url.searchParams.get("_wj_compare_pane") === "1" &&
    isLoopbackOrigin(event.url.origin)
  const resolveWithWikidotRequestInfo = async () =>
    resolve(event, {
      transformPageChunk: ({ html }) => {
        return transformWikidotSsrHtml(html, {
          info: locals.wikidotRequestInfo,
          siteLocale: locals.siteLocale,
          wikidotDocument: locals.wikidotDocument === true,
          printerFriendly: event.route.id === PRINTER_FRIENDLY_ROUTE,
          comparePane: isLocalComparePane
        })
      }
    })

  if (SITE_CONTEXT_EXEMPT_PATHS.has(event.url.pathname)) {
    const response = await resolveWithWikidotRequestInfo()
    applyStaticSecurityHeaders(response, event.url.pathname)
    return response
  }

  const canonicalTarget = canonicalizeRequestUrl(event.url, request.method, {
    allowSingleTrailingSlash: event.route.id === ARTICLE_PAGE_ROUTE
  })
  if (canonicalTarget !== null) {
    const response = new Response(null, {
      status: 308,
      headers: { location: canonicalTarget }
    })
    applyStaticSecurityHeaders(response, event.url.pathname)
    return response
  }

  const { siteId, siteSlug } = loadSiteInfo(request.headers)
  const requestUrl = new URL(request.url)
  const page_slug = params.slug
  const sessionToken = await resolveCookieSessionToken(cookies, request.url)

  storeRequestContext(locals, sessionToken, siteId, page_slug)

  return handleCachedRequest({
    readCachedResponse: async () =>
      bypassArticleResponseCacheRead
        ? null
        : readAnonymousArticleResponseCacheForEvent(
            event,
            siteId,
            siteSlug,
            requestUrl,
            responseStore,
            tokenStore
          ),
    resolveResponse: resolveWithWikidotRequestInfo,
    applySecurityHeaders: (response) =>
      applyStaticSecurityHeaders(
        response,
        event.url.pathname,
        siteSlug,
        undefined,
        event.url.origin,
        event.url.searchParams
      ),
    writeResolvedResponse: async (response) => {
      const writeGate = canUseAnonymousArticleResponseCache(
        event,
        siteId,
        siteSlug,
        requestUrl
      )
      if (writeGate.cacheable) {
        const wroteResponse = await writeAnonymousArticleResponseCache({
          store: responseStore,
          metadata: locals.anonymousArticleResponseCacheMetadata ?? null,
          response
        })
        const metadata = locals.anonymousArticleResponseCacheMetadata
        if (wroteResponse && tokenStore && metadata) {
          const tokenMetadata = buildAnonymousArticleResponseCacheFences({
            siteId: metadata.siteId,
            siteSlug: metadata.siteSlug,
            requestHost: metadata.requestHost,
            route: getArticleRoute(event),
            requestLocales: metadata.requestLocales,
            backendLocales: metadata.backendLocales,
            publicContentFence: metadata.publicContentFence,
            permissionFence: metadata.permissionFence
          })
          await writeAnonymousArticleResponseToken({
            store: tokenStore,
            tokenMetadata,
            deepwellArticlePageCacheKey: metadata.deepwellArticlePageCacheKey
          })
        }
      }
    }
  })
}
