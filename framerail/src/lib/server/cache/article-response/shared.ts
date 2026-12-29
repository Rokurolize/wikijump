import { createHash } from "node:crypto"

export const ARTICLE_RESPONSE_CACHE_MAX_ENTRIES = 1024
export const ARTICLE_RESPONSE_CACHE_MAX_BYTES = 32 * 1024 * 1024
export const ARTICLE_RESPONSE_CACHE_MAX_SERIALIZED_BYTES = 1024 * 1024
export const ARTICLE_RESPONSE_CACHE_TTL_SECONDS = 3600
export const ARTICLE_RESPONSE_CACHE_REFRESH_AFTER_MS = 45000
export const ARTICLE_RESPONSE_REFRESH_HEADER = "x-wikijump-article-response-refresh"
export const ARTICLE_RESPONSE_LOCAL_HOT_CACHE_TTL_MS = 5000
export const ARTICLE_RESPONSE_LOCAL_HOT_CACHE_MAX_ENTRIES = 1024
export const ARTICLE_RESPONSE_LOCAL_HOT_CACHE_MAX_BYTES = 8 * 1024 * 1024
export const PUBLIC_CONTENT_FENCE_PREFIX = "deepwell:public-content:site"
export const ARTICLE_RESPONSE_FENCE_INVALIDATION_CHANNEL =
  "wikijump:article-response-fence-invalidation:v1"
const SESSION_COOKIE = "wikijump_token"

type GlobalArticleResponseRefreshSecret = typeof globalThis &
  Record<symbol, string | undefined>

const ARTICLE_RESPONSE_REFRESH_SECRET_SYMBOL = Symbol.for(
  "wikijump.framerail.article-response-refresh-secret"
)

export const configureArticleResponseRefreshSecret = (secret: string) => {
  const global = globalThis as GlobalArticleResponseRefreshSecret
  const previous = global[ARTICLE_RESPONSE_REFRESH_SECRET_SYMBOL]
  global[ARTICLE_RESPONSE_REFRESH_SECRET_SYMBOL] = secret

  return () => {
    global[ARTICLE_RESPONSE_REFRESH_SECRET_SYMBOL] = previous
  }
}

export const isArticleResponseRefreshHeader = (value: string | null) => {
  const secret = (globalThis as GlobalArticleResponseRefreshSecret)[
    ARTICLE_RESPONSE_REFRESH_SECRET_SYMBOL
  ]
  return value !== null && value === secret
}

export const hasValidArticleResponseCacheIdentity = ({
  siteId,
  siteSlug,
  requestHost,
  requestLocales,
  backendLocales
}: {
  siteId: number
  siteSlug: string
  requestHost: string
  requestLocales: string[]
  backendLocales: string[]
}) => {
  return (
    Number.isInteger(siteId) &&
    siteId > 0 &&
    Boolean(siteSlug) &&
    typeof requestHost === "string" &&
    requestHost.length > 0 &&
    Array.isArray(requestLocales) &&
    Array.isArray(backendLocales)
  )
}

export const hasSessionCookie = (cookieHeader: string | null | undefined) => {
  if (!cookieHeader) return false

  return cookieHeader
    .split(";")
    .map((cookie) => cookie.trim())
    .some(
      (cookie) => cookie === SESSION_COOKIE || cookie.startsWith(`${SESSION_COOKIE}=`)
    )
}

export const utf8Hex = (value: string) => {
  return Buffer.from(value, "utf8").toString("hex")
}

export const sha256Hex = (value: string) => {
  return createHash("sha256").update(value).digest("hex")
}

export const serializedByteLength = (value: string) => {
  return Buffer.byteLength(value, "utf8")
}
