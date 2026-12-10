import { createServer } from "vite"
import type { RunnableDevEnvironment, ViteDevServer } from "vite"

let sharedServerPromise: Promise<ViteDevServer> | null = null

const createRawTestViteServer = async (): Promise<ViteDevServer> => {
  const server = await createServer({
    appType: "custom",
    logLevel: "silent",
    server: {
      middlewareMode: true,
      watch: null,
      ws: false
    }
  })

  server.ssrLoadModule = (url) =>
    (server.environments.ssr as RunnableDevEnvironment).runner.import(url)
  await server.watcher.close()
  return server
}

const resetSsrEvaluatedModules = (server: ViteDevServer) => {
  ;(server.environments.ssr as RunnableDevEnvironment).runner.evaluatedModules.clear()
}

export const createTestViteServer = async (): Promise<ViteDevServer> => {
  if (process.env.FRAMERAIL_SHARED_VITE_SERVER !== "1") {
    return createRawTestViteServer()
  }

  if (!sharedServerPromise) {
    sharedServerPromise = createRawTestViteServer()
  }

  const server = await sharedServerPromise
  resetSsrEvaluatedModules(server)

  return new Proxy(server, {
    get(target, property, receiver) {
      if (property === "close") {
        return async () => {
          resetSsrEvaluatedModules(target)
        }
      }
      return Reflect.get(target, property, receiver)
    }
  })
}

export const closeSharedTestViteServer = async (): Promise<void> => {
  if (!sharedServerPromise) return
  const server = await sharedServerPromise
  sharedServerPromise = null
  await server.close()
}
