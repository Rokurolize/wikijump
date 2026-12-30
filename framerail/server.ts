import { randomBytes } from "node:crypto"
import http from "node:http"
import { pathToFileURL } from "node:url"
import { createStartupReadiness, probeStartupDeepwell } from "./startup-readiness.ts"
import type { StartupReadiness } from "./startup-readiness.ts"

import { createArticleResponseFastPathHandler } from "./article-response-fast-path.ts"
import type {
  ArticleResponseFastPathHandler,
  FastPathFallbackHandler,
  FastPathRefreshHandler
} from "./article-response-fast-path.ts"
import type { ArticleResponseCacheStores } from "./src/lib/server/cache/article-response/stores.ts"
import {
  ARTICLE_RESPONSE_REFRESH_HEADER,
  configureArticleResponseRefreshSecret,
  createMemoryArticleResponseFenceCache
} from "./src/lib/server/cache/article-response/index.ts"
import { configureArticleResponseCacheStores } from "./src/lib/server/cache/article-response/runtime.ts"
import { createArticleResponseCacheStores } from "./src/lib/server/cache/article-response/stores.ts"

export const ARTICLE_RESPONSE_REFRESH_SECRET = randomBytes(32).toString("base64url")

configureArticleResponseRefreshSecret(ARTICLE_RESPONSE_REFRESH_SECRET)

const CONTENT_HASHED_STATIC = /-[0-9a-f]{8,}\.[a-z0-9]+$/i

export const staticAssetCacheControl = (url: string | undefined): string | null => {
  if (!url) return null
  const [pathname, search = ""] = url.split("?", 2)
  if (pathname.startsWith("/_app/immutable/")) return null
  if (pathname.startsWith("/fonts/")) {
    return search.includes("v=")
      ? "public, max-age=31536000, immutable"
      : "public, max-age=0, must-revalidate"
  }
  if (
    pathname.startsWith("/wikidot/") ||
    pathname.startsWith("/common--misc/") ||
    pathname.startsWith("/common--theme/")
  ) {
    return CONTENT_HASHED_STATIC.test(pathname)
      ? "public, max-age=31536000, immutable"
      : "public, max-age=0, must-revalidate"
  }
  return null
}

const withStaticAssetCacheControl = (
  request: http.IncomingMessage,
  response: http.ServerResponse
): http.ServerResponse => {
  const policy = staticAssetCacheControl(request.url)
  if (!policy) return response

  const originalWriteHead = response.writeHead.bind(response)
  response.writeHead = ((statusCode: number, ...args: unknown[]) => {
    if (statusCode === 200 || statusCode === 206 || statusCode === 304) {
      const hasCacheControl =
        response.getHeader("cache-control") !== undefined ||
        response.getHeader("Cache-Control") !== undefined
      if (!hasCacheControl) {
        const headers = args.length === 1 ? args[0] : args[1]
        if (headers && typeof headers === "object" && !Array.isArray(headers)) {
          const record = headers as Record<string, unknown>
          const existing = Object.keys(record).find(
            (name) => name.toLowerCase() === "cache-control"
          )
          if (!existing) record["cache-control"] = policy
        } else {
          response.setHeader("Cache-Control", policy)
        }
      }
    }
    return (originalWriteHead as (...a: unknown[]) => http.ServerResponse)(
      statusCode,
      ...args
    )
  }) as typeof response.writeHead

  return response
}

const ARTICLE_REFRESH_COPIED_HEADERS = [
  "accept",
  "accept-language",
  "forwarded",
  "host",
  "user-agent",
  "x-forwarded-for",
  "x-forwarded-host",
  "x-forwarded-port",
  "x-forwarded-proto",
  "x-wikijump-site-id",
  "x-wikijump-site-slug"
]

const IPV4_MAPPED_REMOTE_PREFIX = "::ffff:"

export const isLoopbackRemoteAddress = (address: string | undefined) => {
  if (address === undefined) return false
  const normalized = address.startsWith(IPV4_MAPPED_REMOTE_PREFIX)
    ? address.slice(IPV4_MAPPED_REMOTE_PREFIX.length)
    : address
  return normalized === "::1" || normalized.startsWith("127.")
}

export const stripUntrustedArticleResponseRefreshHeader = (
  request: http.IncomingMessage
) => {
  if (!isLoopbackRemoteAddress(request.socket.remoteAddress)) {
    delete request.headers[ARTICLE_RESPONSE_REFRESH_HEADER]
  }
}

const refreshConnectHost = (host: string) => {
  if (host === "::") return "::1"
  if (host === "0.0.0.0") return "127.0.0.1"
  return host
}

const consumeArticleResponseRequest = async ({
  hostname,
  port,
  path,
  headers,
  method = "GET",
  timeoutMs
}: {
  hostname: string
  port: number
  path: string
  headers: Record<string, string>
  method?: "GET" | "HEAD"
  timeoutMs: number
}) => {
  return new Promise<number>((resolve, reject) => {
    const request = http.request(
      { hostname, port, path, method, headers, timeout: timeoutMs },
      (response) => {
        response.resume()
        response.on("end", () => resolve(response.statusCode as number))
        response.on("error", reject)
      }
    )
    request.on("timeout", () => {
      request.destroy(new Error("article response refresh timed out"))
    })
    request.on("error", reject)
    request.end()
  })
}

export const createLoopbackArticleResponseRefreshRequest = ({
  host,
  port,
  timeoutMs = 15000
}: {
  host: string
  port: number
  timeoutMs?: number
}): FastPathRefreshHandler => {
  const hostname = refreshConnectHost(host)

  return async (request) => {
    const path = request.url ?? "/"
    const headers: Record<string, string> = {}
    for (const name of ARTICLE_REFRESH_COPIED_HEADERS) {
      const value = request.headers[name]
      if (typeof value === "string") headers[name] = value
      else if (Array.isArray(value)) headers[name] = value.join(", ")
    }
    headers["accept-encoding"] = "br"
    headers[ARTICLE_RESPONSE_REFRESH_HEADER] = ARTICLE_RESPONSE_REFRESH_SECRET

    const status = await consumeArticleResponseRequest({
      hostname,
      port,
      path,
      headers,
      timeoutMs
    })
    if (status !== 200) return

    delete headers[ARTICLE_RESPONSE_REFRESH_HEADER]
    await consumeArticleResponseRequest({
      hostname,
      port,
      path,
      headers,
      method: "HEAD",
      timeoutMs
    })
  }
}

export const refreshArticleResponseThroughServer = (
  server: http.Server | null,
  request: http.IncomingMessage,
  { timeoutMs = 15000 }: { timeoutMs?: number } = {}
): Promise<unknown> => {
  const address = server?.listening ? server.address() : null
  if (!address || typeof address === "string") return Promise.resolve()
  return createLoopbackArticleResponseRefreshRequest({
    host: address.address,
    port: address.port,
    timeoutMs
  })(request)
}

export const createFramerailHttpServer = ({
  fastPathHandler,
  fenceCache,
  closeResources = () => {},
  readiness
}: {
  fastPathHandler: ArticleResponseFastPathHandler
  fenceCache: { close: () => void }
  closeResources?: () => void
  readiness?: StartupReadiness
}) => {
  const server = http.createServer((request, response) => {
    stripUntrustedArticleResponseRefreshHeader(request)
    if (readiness && (!readiness.isReady() || request.url === "/-/startup-ready")) {
      response.statusCode = readiness.isReady() ? 200 : 503
      response.setHeader("Cache-Control", "no-store")
      response.setHeader("Content-Type", "text/plain; charset=utf-8")
      response.end(readiness.isReady() ? "Ready\n" : "Wikijump is starting\n")
      return
    }
    const handledResponse = withStaticAssetCacheControl(request, response)
    void fastPathHandler(request, handledResponse).catch((error) => {
      if (!handledResponse.headersSent) {
        handledResponse.statusCode = 500
        handledResponse.end(
          error instanceof Error ? error.message : "Internal Server Error"
        )
      }
    })
  })

  const closeServer = () => {
    readiness?.close()
    fenceCache.close()
    closeResources()
    server.close()
  }

  return { server, closeServer }
}

export const createFramerailServerRuntime = ({
  handler,
  cacheStores = createArticleResponseCacheStores(),
  readiness
}: {
  handler: FastPathFallbackHandler
  cacheStores?: ArticleResponseCacheStores
  readiness?: StartupReadiness
}) => {
  const runtimeServer: { current: http.Server | null } = { current: null }
  const refreshRequest: FastPathRefreshHandler = (request) =>
    refreshArticleResponseThroughServer(runtimeServer.current, request)
  const { responseStore, tokenStore } = cacheStores
  const resetRuntimeStores = configureArticleResponseCacheStores(cacheStores)
  const fenceCache = createMemoryArticleResponseFenceCache({
    store: tokenStore,
    subscriber: tokenStore
  })
  const fastPathHandler = createArticleResponseFastPathHandler({
    responseStore,
    tokenStore,
    handler,
    fenceCache,
    refreshRequest
  })
  const lifecycle = createFramerailHttpServer({
    readiness,
    fastPathHandler,
    fenceCache,
    closeResources: () => {
      resetRuntimeStores()
      responseStore?.reset?.()
      tokenStore?.reset?.()
    }
  })
  runtimeServer.current = lifecycle.server

  return { ...lifecycle, cacheStores, fenceCache }
}

export const resolveFramerailListenHost = (host: string | undefined) => host ?? "::"

export const startFramerailServer = async () => {
  const handlerSpecifier = "./build/handler.js"
  const { handler } = (await import(handlerSpecifier)) as {
    handler: FastPathFallbackHandler
  }
  const path = process.env.SOCKET_PATH
  const host = resolveFramerailListenHost(process.env.HOST)
  const port = process.env.PORT ?? "3000"
  const readiness =
    process.env.WIKIJUMP_STARTUP_READINESS === "true"
      ? createStartupReadiness({ probe: probeStartupDeepwell })
      : undefined
  const lifecycle = createFramerailServerRuntime({ handler, readiness })

  lifecycle.server.listen(path ? { path } : { host, port: Number(port) }, () => {
    console.log(`Listening on ${path || `http://${host}:${port}`}`)
    void readiness?.start()
  })
  process.on("SIGTERM", lifecycle.closeServer)
  process.on("SIGINT", lifecycle.closeServer)

  return lifecycle
}

const entryPoint = process.argv[1]
if (entryPoint && import.meta.url === pathToFileURL(entryPoint).href) {
  void startFramerailServer().catch((error) => {
    console.error(error)
    process.exitCode = 1
  })
}
