import { strict as assert } from "node:assert"
import test from "node:test"

import type { Server } from "node:http"
import type { AddressInfo } from "node:net"

import {
  createFramerailHttpServer,
  resolveFramerailListenHost,
  staticAssetCacheControl
} from "../server.ts"
import { createStartupReadiness } from "../startup-readiness.ts"

const listen = async (server: Server) => {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve as () => void))
  const address = server.address() as import("node:net").AddressInfo
  assert.equal(typeof address, "object")
  return `http://127.0.0.1:${(address as AddressInfo).port}`
}

test("built-mode listen host defaults to dual-stack and respects explicit HOST", () => {
  assert.equal(resolveFramerailListenHost(undefined), "::")
  assert.equal(resolveFramerailListenHost("127.0.0.1"), "127.0.0.1")
})

test("Framerail HTTP server delegates requests and closes its fence cache", async () => {
  let fenceCacheCloseCount = 0
  let resourceCloseCount = 0
  const lifecycle = createFramerailHttpServer({
    fastPathHandler: async (_request, response) => {
      response.statusCode = 204
      response.end()
    },
    fenceCache: {
      close: () => {
        fenceCacheCloseCount += 1
      }
    },
    closeResources: () => {
      resourceCloseCount += 1
    }
  })
  const baseUrl = await listen(lifecycle.server)

  const response = await fetch(baseUrl)
  assert.equal(response.status, 204)

  lifecycle.closeServer()
  assert.equal(fenceCacheCloseCount, 1)
  assert.equal(resourceCloseCount, 1)
})

test("Framerail HTTP server turns handler failures into 500 responses", async (t) => {
  const lifecycle = createFramerailHttpServer({
    fastPathHandler: async () => {
      throw new Error("fast path failed")
    },
    fenceCache: { close: () => {} }
  })
  t.after(lifecycle.closeServer)
  const baseUrl = await listen(lifecycle.server)

  const response = await fetch(baseUrl)
  assert.equal(response.status, 500)
  assert.equal(await response.text(), "fast path failed")
})

test("startup blocks even a warm response cache until the dependency is ready", async (t) => {
  let allow = false
  let calls = 0
  const readiness = createStartupReadiness({ probe: async () => allow })
  const lifecycle = createFramerailHttpServer({
    readiness,
    fenceCache: { close: () => {} },
    fastPathHandler: async (_request, response) => {
      calls += 1
      response.end("application")
    }
  })
  t.after(lifecycle.closeServer)
  const url = await listen(lifecycle.server)
  for (const path of ["/", "/-/startup-ready"]) {
    const response = await fetch(url + path)
    assert.equal(response.status, 503)
    assert.equal(response.headers.get("cache-control"), "no-store")
    assert.equal(await response.text(), "Wikijump is starting\n")
  }
  assert.equal(calls, 0)
  allow = true
  await readiness.start()
  assert.equal((await fetch(`${url}/-/startup-ready`)).status, 200)
  assert.equal(calls, 0)
  assert.equal(await (await fetch(url)).text(), "application")
  assert.equal(calls, 1)
})

test("startup retries unavailable dependencies with capped backoff without exiting", async () => {
  let attempts = 0
  const delays: number[] = []
  const readiness = createStartupReadiness({
    probe: async () => {
      attempts += 1
      if (attempts < 8) throw new Error("unavailable")
      return true
    },
    sleep: (async (duration: number) => delays.push(duration)) as NonNullable<
      Parameters<typeof createStartupReadiness>[0]["sleep"]
    >,
    random: () => 0
  })
  await readiness.start()
  assert.equal(readiness.isReady(), true)
  assert.deepEqual(delays, [50, 100, 200, 400, 500, 500, 500])
  readiness.close()
})

test("shutdown cannot promote a pending startup probe to ready", async () => {
  let release!: (value: boolean) => void
  const readiness = createStartupReadiness({
    probe: () =>
      new Promise((resolve) => {
        release = resolve
      })
  })
  const pending = readiness.start()
  readiness.close()
  release(true)
  await pending
  assert.equal(readiness.isReady(), false)
})

test("staticAssetCacheControl returns immutable for versioned fonts and hashed wikidot assets", () => {
  assert.equal(
    staticAssetCacheControl("/fonts/variable/PublicSans-VariableFont.woff2?v=abc123"),
    "public, max-age=31536000, immutable"
  )
  assert.equal(
    staticAssetCacheControl("/fonts/NotoSansMonoCJKjp-Regular.woff2?v=abc123"),
    "public, max-age=31536000, immutable"
  )
  assert.equal(
    staticAssetCacheControl("/wikidot/styles/wikidot-base-165bc434fd1d.css"),
    "public, max-age=31536000, immutable"
  )
  assert.equal(
    staticAssetCacheControl("/wikidot/styles/sigma-076b14dcd8d4.css"),
    "public, max-age=31536000, immutable"
  )
})

test("staticAssetCacheControl requires revalidation for unhashed static assets", () => {
  assert.equal(
    staticAssetCacheControl("/fonts/variable/PublicSans-VariableFont.woff2"),
    "public, max-age=0, must-revalidate"
  )
  assert.equal(
    staticAssetCacheControl("/wikidot/scripts/tabview-compat.js"),
    "public, max-age=0, must-revalidate"
  )
  assert.equal(
    staticAssetCacheControl("/common--misc/blank.html"),
    "public, max-age=0, must-revalidate"
  )
})

test("staticAssetCacheControl ignores app and immutable paths", () => {
  assert.equal(staticAssetCacheControl("/"), null)
  assert.equal(staticAssetCacheControl("/-/login"), null)
  assert.equal(staticAssetCacheControl("/_app/immutable/entry/app.abc.js"), null)
  assert.equal(staticAssetCacheControl(undefined), null)
})

test("Framerail HTTP server applies static cache control to fallback responses", async (t) => {
  const lifecycle = createFramerailHttpServer({
    fastPathHandler: async (request, response) => {
      if (request.url?.startsWith("/fonts/")) {
        response.statusCode = 200
        response.setHeader("Content-Type", "font/woff2")
        response.end("font")
        return
      }
      response.statusCode = 200
      response.end("page")
    },
    fenceCache: { close: () => {} }
  })
  t.after(lifecycle.closeServer)
  const baseUrl = await listen(lifecycle.server)

  const versioned = await fetch(
    `${baseUrl}/fonts/variable/PublicSans-VariableFont.woff2?v=abc123`
  )
  assert.equal(versioned.status, 200)
  assert.equal(
    versioned.headers.get("cache-control"),
    "public, max-age=31536000, immutable"
  )

  const unversioned = await fetch(
    `${baseUrl}/fonts/variable/PublicSans-VariableFont.woff2`
  )
  assert.equal(unversioned.status, 200)
  assert.equal(
    unversioned.headers.get("cache-control"),
    "public, max-age=0, must-revalidate"
  )

  const page = await fetch(`${baseUrl}/-/login`)
  assert.equal(page.status, 200)
  assert.equal(page.headers.get("cache-control"), null)
})
