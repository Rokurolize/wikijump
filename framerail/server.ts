import http from "node:http"
import { pathToFileURL } from "node:url"
import { createStartupReadiness, probeStartupDeepwell } from "./startup-readiness.ts"
import type { StartupReadiness } from "./startup-readiness.ts"

import { createArticleResponseFastPathHandler } from "./article-response-fast-path.ts"
import type {
  ArticleResponseFastPathHandler,
  FastPathFallbackHandler
} from "./article-response-fast-path.ts"
import type { ArticleResponseCacheStores } from "./src/lib/server/cache/article-response/stores.ts"
import { createMemoryArticleResponseFenceCache } from "./src/lib/server/cache/article-response/index.ts"
import { configureArticleResponseCacheStores } from "./src/lib/server/cache/article-response/runtime.ts"
import { createArticleResponseCacheStores } from "./src/lib/server/cache/article-response/stores.ts"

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
    fenceCache
  })
  const lifecycle = createFramerailHttpServer({
    readiness,
    fastPathHandler,
    fenceCache,
    closeResources: () => {
      resetRuntimeStores()
      tokenStore?.reset?.()
    }
  })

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
