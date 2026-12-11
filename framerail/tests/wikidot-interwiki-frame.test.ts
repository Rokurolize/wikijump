import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { after, before, beforeEach, test } from "node:test"
import { fileURLToPath } from "node:url"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const CACHE_CONTROL = "public, max-age=300, stale-while-revalidate=600"
const INTERWIKI_ROUTE =
  "/src/routes/(native)/[x+2d]/wikidot-interwiki/interwikiFrame.html/+server.ts"
const STYLE_ROUTE =
  "/src/routes/(native)/[x+2d]/wikidot-interwiki/styleFrame.html/+server.ts"
const CACHE_MODULE = "/src/lib/server/wikidot-frame-cache.ts"

const cromPage = {
  translations: [{ url: "https://scp-jp.wikidot.com/scp-173" }],
  translationOf: null
}

const frameUrl = (query: string) =>
  new URL(
    `https://scp-wiki.wikijump.localhost/-/wikidot-interwiki/interwikiFrame.html${query}`
  )

const recordingFetch = (calls: string[]) => async (input: RequestInfo | URL) => {
  calls.push(String(input))
  return new Response(JSON.stringify({ data: { page: cromPage } }), {
    status: 200,
    headers: { "content-type": "application/json" }
  })
}

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let routes: Record<string, JSONRPCParams>
let cache: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  routes = {
    interwiki: await vite.ssrLoadModule(INTERWIKI_ROUTE),
    style: await vite.ssrLoadModule(STYLE_ROUTE)
  }
  cache = await vite.ssrLoadModule(CACHE_MODULE)
})

after(async () => {
  if (vite) await vite.close()
  process.chdir(previousWorkingDirectory)
})

beforeEach(() => {
  cache.wikidotFrameCache.clear()
})

test("interwiki frame GET and HEAD carry the public revalidating cache policy", async () => {
  const get = await routes.interwiki.GET({
    url: frameUrl("?lang=en&community=scp&pagename=scp-173"),
    fetch: recordingFetch([])
  })

  assert.equal(get.status, 200)
  assert.equal(get.headers.get("content-type"), "text/html; charset=utf-8")
  assert.equal(get.headers.get("cache-control"), CACHE_CONTROL)

  const head = routes.interwiki.HEAD({})
  assert.equal(head.status, 200)
  assert.equal(head.headers.get("cache-control"), CACHE_CONTROL)
  assert.equal(await head.text(), "")
})

test("repeat interwiki frame requests render once and then serve the cache", async () => {
  const url = frameUrl("?lang=en&community=scp&pagename=scp-173")
  const calls: string[] = []
  const first = await routes.interwiki.GET({ url, fetch: recordingFetch(calls) })
  const firstBody = await first.text()

  const second = await routes.interwiki.GET({
    url,
    fetch: async () => {
      throw new Error("the cache hit must not reach Crom")
    }
  })

  assert.equal(await second.text(), firstBody)
  assert.equal(calls.length, 1)
  assert.equal(cache.wikidotFrameCache.size(), 1)
})

test("session and personalization headers never enter the frame cache", async () => {
  const url = frameUrl("?lang=en&community=scp&pagename=scp-173")
  const calls: string[] = []
  const signedIn = new Request(url, {
    headers: {
      cookie: "__Secure-wikijump.session=private-session-value",
      authorization: "Bearer private-token"
    }
  })

  const first = await routes.interwiki.GET({
    url,
    request: signedIn,
    fetch: recordingFetch(calls)
  })
  const firstBody = await first.text()
  assert.doesNotMatch(firstBody, /private-session-value|private-token/u)

  const second = await routes.interwiki.GET({
    url,
    fetch: async () => {
      throw new Error("the anonymous reader must reuse the same cached body")
    }
  })

  assert.equal(await second.text(), firstBody)
  assert.equal(calls.length, 1)
  assert.equal(cache.wikidotFrameCache.size(), 1)
})

test("the frame cache keys every parameter that changes the rendered body", async () => {
  const calls: string[] = []
  const fetch = recordingFetch(calls)

  for (const query of [
    "?lang=en&community=scp&pagename=scp-173",
    "?lang=jp&community=scp&pagename=scp-173",
    "?lang=en&community=wl&pagename=scp-173",
    "?lang=en&community=scp&pagename=scp-174",
    "?lang=en&community=scp&pagename=scp-173&preventWikidotBaseStyle=true"
  ]) {
    await routes.interwiki.GET({ url: frameUrl(query), fetch })
  }

  assert.equal(calls.length, 5)
  assert.equal(cache.wikidotFrameCache.size(), 5)
})

test("a failed Crom fetch does not pin an empty frame for the TTL", async () => {
  const url = frameUrl("?lang=en&community=scp&pagename=scp-173")
  const failed = await routes.interwiki.GET({
    url,
    fetch: async () => new Response("unavailable", { status: 503 })
  })
  assert.equal(failed.status, 200)
  assert.equal(cache.wikidotFrameCache.size(), 0)

  const calls: string[] = []
  const recovered = await routes.interwiki.GET({
    url,
    fetch: recordingFetch(calls)
  })
  assert.match(await recovered.text(), /scp-jp\.wikidot\.com/u)
  assert.equal(calls.length, 1)
})

test("style frame GET and HEAD carry the same cache policy and bounded body", async () => {
  const get = await routes.style.GET({})
  assert.equal(get.status, 200)
  assert.equal(get.headers.get("cache-control"), CACHE_CONTROL)
  assert.equal(get.headers.get("content-type"), "text/html; charset=utf-8")
  assert.match(await get.text(), /window\.isStyleFrame = true;/u)
  assert.equal(cache.wikidotFrameCache.size(), 1)

  const head = routes.style.HEAD({})
  assert.equal(head.headers.get("cache-control"), CACHE_CONTROL)
  assert.equal(await head.text(), "")
})
