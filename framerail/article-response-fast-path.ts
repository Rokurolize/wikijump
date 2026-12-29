import {
  ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS,
  ARTICLE_RESPONSE_CACHE_TTL_SECONDS,
  ARTICLE_RESPONSE_REFRESH_HEADER,
  isArticleResponseRefreshHeader,
  buildAnonymousArticleResponseCacheMetadata,
  buildAnonymousArticleResponseTokenKey,
  readAnonymousArticleResponseCacheEntryWithSerialized,
  readAnonymousArticleResponseTokenValue
} from "./src/lib/server/cache/article-response/index.ts"
import {
  buildAnonymousArticleResponseCacheFences,
  readAnonymousArticleResponseCacheFences
} from "./src/lib/server/cache/article-response/fences.ts"
import { createLocalArticleResponseHotCache } from "./src/lib/server/cache/article-response/hot.ts"
import { createByteLimitedCache } from "./src/lib/server/cache/article-response/byte-limited-cache.ts"
import { hasSessionCookie } from "./src/lib/server/cache/article-response/shared.ts"
import {
  containsCspNonceSource,
  renewCspNonce,
  replaceCspNonceWithScriptHashes
} from "./src/lib/server/cache/article-response/entry.ts"
import { applyStaticSecurityHeadersToNodeResponse } from "./src/lib/server/security-headers.ts"
import { requestHostFromRequest } from "./src/lib/server/wikidot-request-info.ts"
import {
  FALLBACK_LOCALE,
  limitLocalePreferences,
  parseAcceptLangHeader
} from "./src/lib/locales.ts"
import type { IncomingHttpHeaders, IncomingMessage, ServerResponse } from "node:http"
import { promisify } from "node:util"
import zlib from "node:zlib"
import { randomBytes } from "node:crypto"
import type { createMemoryArticleResponseFenceCache } from "./src/lib/server/cache/article-response/fences.ts"
import type { ArticleResponseFencePair } from "./src/lib/server/cache/article-response/fence-values.ts"
import type {
  CachedArticleResponseEntry,
  HeaderPair
} from "./src/lib/server/cache/article-response/entry.ts"
import type { ArticleResponseCacheStore } from "./src/lib/server/cache/article-response/storage.ts"
import type { ArticleResponseTokenStore } from "./src/lib/server/cache/article-response/stores.ts"
import type { ReplayInput } from "./src/lib/server/cache/article-response/replay.ts"

export type FastPathFallbackHandler = (
  request: IncomingMessage,
  response: ServerResponse
) => Promise<void> | void

export type FastPathRefreshHandler = (request: IncomingMessage) => Promise<unknown>

export type ArticleResponseFastPathHandler = (
  request: IncomingMessage,
  response: ServerResponse
) => Promise<void>

export interface FastPathRequest {
  route: { slug: string; extra: string } | null
  pathname: string
  siteId: number
  siteSlug: string
  requestHost: string
  requestLocales: string[]
  backendLocales: string[]
  method: string | undefined
}

interface FastPathVariant {
  headers: readonly Readonly<HeaderPair>[]
  bodyBuffer?: Buffer
  nodeRawHeaders?: readonly string[]
}

interface FastPathEntry extends FastPathVariant {
  status: number
  body?: string
  variants?: { br?: FastPathVariant; gzip?: FastPathVariant }
  finalHeaders?: boolean
}

interface PreparedFastPathEntry extends FastPathEntry {
  bodyBuffer: Buffer
}

interface PreparedReplayCacheEntry {
  pathname: string
  replay: PreparedFastPathEntry
}

interface PendingPreparedReplay {
  pathname: string
  promise: Promise<PreparedFastPathEntry>
}

type FastPathFenceCache = ReturnType<typeof createMemoryArticleResponseFenceCache>
type FastPathLocalHotCache = ReturnType<typeof createLocalArticleResponseHotCache>

const SITE_ID_HEADER = "x-wikijump-site-id"
const SITE_SLUG_HEADER = "x-wikijump-site-slug"
const MIN_COMPRESSED_REPLAY_BODY_BYTES = 2048
const PREPARED_REPLAY_CACHE_MAX_ENTRIES = 256
const PREPARED_REPLAY_CACHE_MAX_BYTES = 24 * 1024 * 1024
const brotliCompress = promisify(zlib.brotliCompress)
const gzipCompress = promisify(zlib.gzip)
const STATIC_APP_ROUTE_SLUGS = new Set([
  "-",
  ".well-known",
  "about",
  "forum",
  "xml-rpc-api.php"
])
const singleHeaderValue = (headers: IncomingHttpHeaders, name: string): string | null => {
  const value = headers[name]
  if (typeof value === "string") return value
  if (Array.isArray(value) && value.length === 1) return value[0]
  return null
}

const toFetchHeaders = (headers: IncomingHttpHeaders): Headers => {
  const fetchHeaders = new Headers()
  for (const [name, value] of Object.entries(headers)) {
    if (typeof value === "string") {
      fetchHeaders.set(name, value)
    } else if (Array.isArray(value)) {
      fetchHeaders.set(name, value.join(", "))
    }
  }
  return fetchHeaders
}

const articleRouteFromPathname = (
  pathname: string
): { slug: string; extra: string } | null | undefined => {
  if (pathname === "/") return null
  if (!pathname.startsWith("/") || pathname.endsWith("/")) return undefined

  const segments = pathname.split("/")
  if (segments.length !== 2 || !segments[1]) return undefined

  try {
    const slug = decodeURIComponent(segments[1])
    if (!slug || slug.includes("/")) return undefined
    if (STATIC_APP_ROUTE_SLUGS.has(slug)) return undefined
    return { slug, extra: "" }
  } catch {
    return undefined
  }
}

const fencesMatch = (
  currentFences: ArticleResponseFencePair | null | undefined,
  capturedFences: ArticleResponseFencePair | null | undefined
): boolean => {
  return (
    currentFences?.publicContentFence === capturedFences?.publicContentFence &&
    currentFences?.permissionFence === capturedFences?.permissionFence
  )
}

const revalidateCapturedFences = async ({
  store,
  fenceCache,
  siteId,
  fences
}: {
  store: ArticleResponseTokenStore | null
  fenceCache: FastPathFenceCache | null
  siteId: number
  fences: ArticleResponseFencePair | null | undefined
}): Promise<boolean> => {
  if (!fences) return false

  const localValidation = fenceCache?.areFencesCurrent?.({
    siteId,
    publicContentFence: fences.publicContentFence,
    permissionFence: fences.permissionFence
  })
  if (localValidation !== null && localValidation !== undefined) {
    return localValidation === true
  }

  return fencesMatch(
    await readAnonymousArticleResponseCacheFences({
      store,
      siteId
    }),
    fences
  )
}

export const getArticleResponseFastPathRequest = (
  request: IncomingMessage
): FastPathRequest | null => {
  if (request.method !== "GET" && request.method !== "HEAD") return null
  if (hasSessionCookie(singleHeaderValue(request.headers, "cookie"))) return null
  if (
    isArticleResponseRefreshHeader(
      singleHeaderValue(request.headers, ARTICLE_RESPONSE_REFRESH_HEADER)
    )
  ) {
    return null
  }

  let url
  try {
    url = new URL(request.url ?? "", "http://localhost")
  } catch {
    return null
  }
  if (url.search !== "") return null

  const route = articleRouteFromPathname(url.pathname)
  if (route === undefined) return null

  const siteSlug = singleHeaderValue(request.headers, SITE_SLUG_HEADER)
  const siteId = Number.parseInt(
    singleHeaderValue(request.headers, SITE_ID_HEADER) ?? "",
    10
  )
  if (!siteSlug || !Number.isInteger(siteId) || siteId <= 0) return null

  const fetchHeaders = toFetchHeaders(request.headers)
  if (!fetchHeaders.has("host")) return null
  let requestHost: string
  try {
    requestHost = requestHostFromRequest({
      headers: fetchHeaders,
      url: url.href
    } as Request)
  } catch {
    return null
  }
  const requestLocales = parseAcceptLangHeader({ headers: fetchHeaders } as Request)
  const backendLocales = limitLocalePreferences(
    [...requestLocales, FALLBACK_LOCALE],
    [FALLBACK_LOCALE]
  )

  return {
    route,
    pathname: url.pathname,
    siteId,
    siteSlug,
    requestHost,
    requestLocales,
    backendLocales,
    method: request.method
  }
}

const finalArticleResponseFastPathHeaders = (
  entry: { headers: readonly HeaderPair[] },
  pathname: string
): HeaderPair[] => {
  const headers = new Map<string, string>(
    entry.headers.map(([name, value]): HeaderPair => [name.toLowerCase(), value])
  )
  const headerTarget = {
    setHeader(name: string, value: string) {
      headers.set(name.toLowerCase(), String(value))
    },
    removeHeader(name: string) {
      headers.delete(name.toLowerCase())
    }
  }

  applyStaticSecurityHeadersToNodeResponse(headerTarget, pathname)
  return [...headers.entries()].sort(([left], [right]) => left.localeCompare(right))
}

const mergeVaryAcceptEncoding = (value: string | undefined): string => {
  if (!value) return "Accept-Encoding"
  const parts = value.split(",").map((part) => part.trim())
  if (parts.some((part) => part.toLowerCase() === "accept-encoding")) return value
  return `${value}, Accept-Encoding`
}

const shouldPrepareCompressedReplayVariants = ({
  status,
  headers,
  bodyBuffer
}: {
  status: number
  headers: readonly HeaderPair[]
  bodyBuffer: Buffer
}): boolean => {
  if (status !== 200) return false
  if (bodyBuffer.byteLength < MIN_COMPRESSED_REPLAY_BODY_BYTES) return false

  const headerMap = new Map(headers)
  if (headerMap.has("set-cookie")) return false
  if (headerMap.has("content-encoding")) return false
  if (
    headerMap
      .get("cache-control")
      ?.split(",")
      .some((part) => part.trim().toLowerCase() === "no-transform")
  ) {
    return false
  }
  return headerMap.get("content-type")?.toLowerCase().startsWith("text/html") === true
}

const compressedVariantHeaders = (
  headers: readonly HeaderPair[],
  encoding: string,
  bodyBuffer: Buffer
): HeaderPair[] => {
  const mapped = new Map(headers)
  mapped.set("content-encoding", encoding)
  mapped.set("content-length", String(bodyBuffer.byteLength))
  mapped.set("vary", mergeVaryAcceptEncoding(mapped.get("vary")))
  mapped.delete("transfer-encoding")

  const etag = mapped.get("etag")
  if (etag && !etag.trim().startsWith("W/")) {
    mapped.delete("etag")
  }

  return [...mapped.entries()].sort(([left], [right]) => left.localeCompare(right))
}

const prepareCompressedReplayVariant = (
  headers: readonly HeaderPair[],
  encoding: string,
  bodyBuffer: Buffer
): FastPathVariant => {
  const variantHeaders = compressedVariantHeaders(headers, encoding, bodyBuffer)
  return {
    headers: variantHeaders,
    nodeRawHeaders: Object.freeze(
      variantHeaders.flatMap(([name, value]) => [name, value])
    ),
    bodyBuffer
  }
}

const prepareCompressedReplayVariants = async (
  headers: readonly HeaderPair[],
  bodyBuffer: Buffer
) => {
  const [brBodyBuffer, gzipBodyBuffer] = await Promise.all([
    brotliCompress(bodyBuffer, {
      params: {
        [zlib.constants.BROTLI_PARAM_MODE]: zlib.constants.BROTLI_MODE_TEXT,
        [zlib.constants.BROTLI_PARAM_QUALITY]: 5,
        [zlib.constants.BROTLI_PARAM_SIZE_HINT]: bodyBuffer.byteLength
      }
    }),
    gzipCompress(bodyBuffer, { level: 6 })
  ])

  return {
    br: prepareCompressedReplayVariant(headers, "br", brBodyBuffer),
    gzip: prepareCompressedReplayVariant(headers, "gzip", gzipBodyBuffer)
  }
}

const createPreparedReplayCache = () => {
  const cache = createByteLimitedCache<PreparedReplayCacheEntry>({
    now: () => Date.now(),
    maxEntries: PREPARED_REPLAY_CACHE_MAX_ENTRIES,
    maxBytes: PREPARED_REPLAY_CACHE_MAX_BYTES,
    touchOnRead: true
  })
  return {
    get: (key: string) => cache.get(key),
    insert: (key: string, value: PreparedReplayCacheEntry, bytes: number) =>
      cache.insert(
        key,
        value,
        bytes,
        Date.now() + ARTICLE_RESPONSE_CACHE_TTL_SECONDS * 1000
      )
  }
}

type FastPathPreparedReplayCache = ReturnType<typeof createPreparedReplayCache>

const sharedPreparedReplayCache = createPreparedReplayCache()
const pendingPreparedReplays = new WeakMap<
  FastPathPreparedReplayCache,
  Map<string, PendingPreparedReplay>
>()

const prepareSharedArticleResponseFastPathReplay = ({
  serialized,
  pathname,
  entry,
  preparedReplayCache
}: {
  serialized: string
  pathname: string
  entry: CachedArticleResponseEntry
  preparedReplayCache: FastPathPreparedReplayCache
}) => {
  let pendingForCache = pendingPreparedReplays.get(preparedReplayCache)
  if (!pendingForCache) {
    pendingForCache = new Map()
    pendingPreparedReplays.set(preparedReplayCache, pendingForCache)
  }
  const pending = pendingForCache.get(serialized)
  if (pending?.pathname === pathname) return pending.promise

  const promise = prepareArticleResponseFastPathReplay(entry, pathname).then((replay) => {
    preparedReplayCache.insert(
      serialized,
      { pathname, replay },
      preparedReplayCacheBytes(serialized, replay)
    )
    return replay
  })
  const tracked = { pathname, promise }
  const cleanup = () => {
    if (pendingForCache.get(serialized) === tracked) {
      pendingForCache.delete(serialized)
    }
  }
  pendingForCache.set(serialized, tracked)
  void promise.then(cleanup, cleanup)
  return promise
}

const headerListBytes = (headers: readonly Readonly<HeaderPair>[]) => {
  let bytes = 0
  for (const [name, value] of headers) {
    bytes += Buffer.byteLength(name, "utf8") + Buffer.byteLength(value, "utf8") + 4
  }
  return bytes
}

const preparedReplayCacheBytes = (serialized: string, replay: PreparedFastPathEntry) => {
  let bytes =
    Buffer.byteLength(serialized, "utf8") +
    replay.bodyBuffer.byteLength +
    headerListBytes(replay.headers)
  for (const variant of Object.values(replay.variants ?? {})) {
    bytes += (variant.bodyBuffer?.byteLength ?? 0) + headerListBytes(variant.headers)
  }
  return bytes
}

const prepareArticleResponseFastPathReplay = async (
  entry: CachedArticleResponseEntry,
  pathname: string
): Promise<PreparedFastPathEntry> => {
  const immutableEntry = replaceCspNonceWithScriptHashes(entry) ?? entry
  const headers = finalArticleResponseFastPathHeaders(immutableEntry, pathname)
  const bodyBuffer = Buffer.from(immutableEntry.body, "utf8")
  const variants = shouldPrepareCompressedReplayVariants({
    status: immutableEntry.status,
    headers,
    bodyBuffer
  })
    ? await prepareCompressedReplayVariants(headers, bodyBuffer)
    : undefined
  const replayHeaders = variants
    ? headers
        .map(([name, value]): HeaderPair =>
          name === "vary" ? [name, mergeVaryAcceptEncoding(value)] : [name, value]
        )
        .concat(
          headers.some(([name]) => name === "vary")
            ? []
            : ([["vary", "Accept-Encoding"]] as HeaderPair[])
        )
        .sort(([left], [right]) => left.localeCompare(right))
    : headers

  return {
    status: immutableEntry.status,
    headers: replayHeaders,
    nodeRawHeaders: Object.freeze(
      replayHeaders.flatMap(([name, value]) => [name, value])
    ),
    bodyBuffer,
    variants,
    finalHeaders: true
  }
}

const parseEncodingQuality = (value: string): number => {
  const quality = Number.parseFloat(value)
  if (!Number.isFinite(quality)) return 0
  if (quality < 0) return 0
  if (quality > 1) return 1
  return quality
}

const parseAcceptEncoding = (
  header: string | null
): {
  br: number | null
  gzip: number | null
  identity: number | null
  wildcard: number | null
} => {
  const accepted: {
    br: number | null
    gzip: number | null
    identity: number | null
    wildcard: number | null
  } = { br: null, gzip: null, identity: null, wildcard: null }
  if (!header) return accepted

  for (const part of header.split(",")) {
    const [rawEncoding, ...parameters] = part.split(";")
    const encoding = rawEncoding.trim().toLowerCase()
    if (!encoding) continue
    let quality = 1
    for (const parameter of parameters) {
      const [name, value] = parameter.split("=")
      if (name?.trim().toLowerCase() === "q") {
        quality = parseEncodingQuality(value?.trim())
      }
    }
    if (encoding === "br" || encoding === "gzip" || encoding === "identity") {
      accepted[encoding] = quality
    } else if (encoding === "*") {
      accepted.wildcard = quality
    }
  }

  return accepted
}

const selectReplayVariant = (
  request: IncomingMessage,
  entry: FastPathEntry
): FastPathEntry => {
  const variants = entry.variants
  if (!variants?.br && !variants?.gzip) return entry

  const acceptEncoding = singleHeaderValue(request.headers, "accept-encoding")
  if (!acceptEncoding) return entry

  const accepted = parseAcceptEncoding(acceptEncoding)
  const quality = (encoding: "br" | "gzip" | "identity"): number => {
    if (accepted[encoding] !== null) return accepted[encoding]
    if (accepted.wildcard !== null && encoding !== "identity") return accepted.wildcard
    return encoding === "identity" ? 1 : 0
  }
  const candidates = [
    variants.br ? { encoding: "br", variant: variants.br, priority: 3 } : null,
    variants.gzip ? { encoding: "gzip", variant: variants.gzip, priority: 2 } : null,
    { encoding: "identity", variant: entry, priority: 1 }
  ].filter(Boolean) as {
    encoding: "br" | "gzip" | "identity"
    variant: FastPathVariant
    priority: number
  }[]

  candidates.sort((left, right) => {
    const qualityDelta = quality(right.encoding) - quality(left.encoding)
    if (qualityDelta !== 0) return qualityDelta
    return right.priority - left.priority
  })

  const selected = candidates[0]
  if (quality(selected.encoding) <= 0) return entry
  if (selected.encoding === "identity") return entry

  return {
    status: entry.status,
    headers: selected.variant.headers,
    nodeRawHeaders: selected.variant.nodeRawHeaders,
    bodyBuffer: selected.variant.bodyBuffer,
    finalHeaders: entry.finalHeaders
  }
}

export const readArticleResponseFastPathEntry = async ({
  store,
  request,
  localHotCache,
  fenceCache = null
}: {
  store: (ArticleResponseCacheStore & ArticleResponseTokenStore) | null | undefined
  request: IncomingMessage
  localHotCache?: FastPathLocalHotCache | null
  fenceCache?: FastPathFenceCache | null
}): Promise<FastPathEntry | null> => {
  return readArticleResponseFastPathEntryFromStores({
    responseStore: store,
    tokenStore: store,
    request,
    localHotCache,
    fenceCache
  })
}

export const readArticleResponseFastPathEntryFromStores = async ({
  responseStore,
  tokenStore,
  request,
  localHotCache,
  fenceCache = null,
  preparedReplayCache = sharedPreparedReplayCache,
  now = () => Date.now(),
  onExpiringCacheEntry
}: {
  responseStore?: ArticleResponseCacheStore | null
  tokenStore?: ArticleResponseTokenStore | null
  request: IncomingMessage
  localHotCache?: FastPathLocalHotCache | null
  fenceCache?: FastPathFenceCache | null
  preparedReplayCache?: FastPathPreparedReplayCache
  now?: () => number
  onExpiringCacheEntry?: (candidate: {
    request: IncomingMessage
    tokenKey: string
  }) => void
}): Promise<FastPathEntry | null> => {
  if (!responseStore || !tokenStore || !request) return null

  try {
    const candidate = getArticleResponseFastPathRequest(request)
    if (!candidate) return null

    const fences = fenceCache
      ? await fenceCache.readFences({ siteId: candidate.siteId })
      : await readAnonymousArticleResponseCacheFences({
          store: tokenStore,
          siteId: candidate.siteId
        })
    const tokenMetadata = buildAnonymousArticleResponseCacheFences({
      siteId: candidate.siteId,
      siteSlug: candidate.siteSlug,
      requestHost: candidate.requestHost,
      route: candidate.route,
      requestLocales: candidate.requestLocales,
      backendLocales: candidate.backendLocales,
      publicContentFence: fences?.publicContentFence,
      permissionFence: fences?.permissionFence
    })
    if (!tokenMetadata) return null

    const shouldRevalidateLocalFences =
      fenceCache?.canValidateFencesLocally?.({ siteId: candidate.siteId }) === true
    const tokenKey = buildAnonymousArticleResponseTokenKey(tokenMetadata)
    const hotEntry =
      localHotCache?.getSharedReplayForInternalUse?.(tokenKey) ??
      localHotCache?.getReplay?.(tokenKey) ??
      localHotCache?.get(tokenKey)
    if (hotEntry?.status === 200) {
      if (
        shouldRevalidateLocalFences &&
        !(await revalidateCapturedFences({
          store: tokenStore,
          fenceCache,
          siteId: candidate.siteId,
          fences
        }))
      ) {
        return null
      }
      return hotEntry
    }

    const tokenValue = await readAnonymousArticleResponseTokenValue({
      store: tokenStore,
      tokenMetadata
    })
    const deepwellArticlePageCacheKey = tokenValue?.articlePageCacheKey
    const metadata = buildAnonymousArticleResponseCacheMetadata({
      siteId: candidate.siteId,
      siteSlug: candidate.siteSlug,
      requestHost: candidate.requestHost,
      requestLocales: candidate.requestLocales,
      backendLocales: candidate.backendLocales,
      deepwellArticlePageCacheKey,
      publicContentFence: fences?.publicContentFence,
      permissionFence: fences?.permissionFence
    })
    const cachedResponse = await readAnonymousArticleResponseCacheEntryWithSerialized({
      store: responseStore,
      metadata
    })
    const cachedEntry = cachedResponse?.entry

    if (cachedEntry?.status !== 200 || !cachedResponse) return null
    if (
      shouldRevalidateLocalFences &&
      !(await revalidateCapturedFences({
        store: tokenStore,
        fenceCache,
        siteId: candidate.siteId,
        fences
      }))
    ) {
      return null
    }

    if (
      tokenValue?.writtenAt !== undefined &&
      now() - tokenValue.writtenAt >= ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS
    ) {
      onExpiringCacheEntry?.({ request, tokenKey })
    }

    const prepared = preparedReplayCache.get(cachedResponse.serialized)
    if (prepared?.pathname === candidate.pathname) {
      localHotCache?.store(tokenKey, cachedEntry, {
        replay: prepared.replay as ReplayInput
      })
      return prepared.replay
    }

    const replay = await prepareSharedArticleResponseFastPathReplay({
      serialized: cachedResponse.serialized,
      pathname: candidate.pathname,
      entry: cachedEntry,
      preparedReplayCache
    })
    localHotCache?.store(tokenKey, cachedEntry, {
      replay: replay as ReplayInput
    })
    return replay
  } catch {
    return null
  }
}

export const writeArticleResponseFastPathHit = (
  request: IncomingMessage,
  response: ServerResponse,
  entry: FastPathEntry
): void => {
  entry = selectReplayVariant(request, entry)
  if (entry.finalHeaders === true && Array.isArray(entry.nodeRawHeaders)) {
    response.writeHead(entry.status, entry.nodeRawHeaders)
    response.end(request.method === "HEAD" ? undefined : (entry.bodyBuffer ?? entry.body))
    return
  }

  response.statusCode = entry.status
  for (const [name, value] of entry.headers) {
    response.setHeader(name, value)
  }
  if (entry.finalHeaders !== true) {
    const pathname = new URL(request.url ?? "", "http://localhost").pathname
    applyStaticSecurityHeadersToNodeResponse(response, pathname)
  }

  if (request.method === "HEAD") {
    response.end()
  } else {
    response.end(entry.bodyBuffer ?? entry.body)
  }
}

/**
 * Hash conversion makes ordinary article replays immutable. A response
 * whose cached markup cannot be converted still renews its CSP nonce for
 * every serve and rebuilds compressed variants against the renewed body.
 */
export const renewArticleResponseFastPathNonce = async (
  request: IncomingMessage,
  entry: FastPathEntry | null | undefined
): Promise<FastPathEntry | null | undefined> => {
  if (!entry || typeof entry.status !== "number" || !Array.isArray(entry.headers)) {
    return entry
  }
  if (!containsCspNonceSource(entry.headers as HeaderPair[])) return entry

  const bodyBuffer = Buffer.isBuffer(entry.bodyBuffer)
    ? entry.bodyBuffer
    : Buffer.from(entry.body ?? "", "utf8")
  const view = {
    status: entry.status,
    headers: entry.headers as HeaderPair[],
    body: bodyBuffer.toString("utf8")
  }

  const replaySource =
    replaceCspNonceWithScriptHashes(view) ??
    renewCspNonce(view, randomBytes(16).toString("base64"))
  const pathname = new URL(request.url ?? "", "http://localhost").pathname
  return prepareArticleResponseFastPathReplay(replaySource, pathname)
}

export const createArticleResponseFastPathHandler = ({
  responseStore,
  tokenStore,
  store,
  handler,
  localHotCache,
  localHotCacheOptions,
  fenceCache,
  preparedReplayCache = sharedPreparedReplayCache,
  refreshRequest
}: {
  responseStore?: ArticleResponseCacheStore | null
  tokenStore?: ArticleResponseTokenStore | null
  store?: (ArticleResponseCacheStore & ArticleResponseTokenStore) | null
  handler: FastPathFallbackHandler
  localHotCache?: FastPathLocalHotCache | null
  localHotCacheOptions?: Parameters<typeof createLocalArticleResponseHotCache>[0]
  fenceCache?: FastPathFenceCache | null
  preparedReplayCache?: FastPathPreparedReplayCache
  refreshRequest?: FastPathRefreshHandler
}): ArticleResponseFastPathHandler => {
  const resolvedResponseStore = responseStore ?? store
  const resolvedTokenStore = tokenStore ?? store
  const hotCache =
    localHotCache ??
    (localHotCacheOptions
      ? createLocalArticleResponseHotCache(localHotCacheOptions)
      : createLocalArticleResponseHotCache())
  const pendingCacheRefreshes = new Map<string, Promise<void>>()
  const onExpiringCacheEntry = refreshRequest
    ? ({ request, tokenKey }: { request: IncomingMessage; tokenKey: string }) => {
        if (pendingCacheRefreshes.has(tokenKey)) return
        const tracked = Promise.resolve()
          .then(() => refreshRequest(request))
          .then(
            () => undefined,
            () => undefined
          )
          .finally(() => {
            if (pendingCacheRefreshes.get(tokenKey) === tracked) {
              pendingCacheRefreshes.delete(tokenKey)
            }
          })
        pendingCacheRefreshes.set(tokenKey, tracked)
      }
    : undefined
  fenceCache?.attachHotCache?.(hotCache)

  return async (request, response) => {
    const cachedEntry = await readArticleResponseFastPathEntryFromStores({
      responseStore: resolvedResponseStore,
      tokenStore: resolvedTokenStore,
      request,
      localHotCache: hotCache,
      fenceCache,
      preparedReplayCache,
      onExpiringCacheEntry
    })
    if (cachedEntry) {
      try {
        const renewedEntry = await renewArticleResponseFastPathNonce(request, cachedEntry)
        if (renewedEntry) {
          writeArticleResponseFastPathHit(request, response, renewedEntry)
          return
        }
      } catch {
        if (response.headersSent || response.writableEnded) return
      }
    }

    if (getArticleResponseFastPathRequest(request)) {
      response.once("finish", () => {
        if (response.statusCode !== 200) return
        void readArticleResponseFastPathEntryFromStores({
          responseStore: resolvedResponseStore,
          tokenStore: resolvedTokenStore,
          request,
          localHotCache: hotCache,
          fenceCache,
          preparedReplayCache
        })
      })
    }

    return handler(request, response)
  }
}
