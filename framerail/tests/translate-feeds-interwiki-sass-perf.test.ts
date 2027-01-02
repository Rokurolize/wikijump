import assert from "node:assert/strict"
import test, { after, beforeEach } from "node:test"
import { fileURLToPath } from "node:url"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const framerailRoot = fileURLToPath(new URL("..", import.meta.url))
process.chdir(framerailRoot)
const hooks = registerNodeTestModuleHooks()

after(() => {
  hooks.deregister()
})

const { client } = await import("../src/lib/server/deepwell/index.ts")
const { load: loadCompare } =
  await import("../src/routes/translate/compare/+page.server.ts")
const { load: loadSourceDiff } =
  await import("../src/routes/translate/source-diff/+page.server.ts")
const { GET: getForumFeed } =
  await import("../src/routes/(app)/feed/forum/[feed]/+server.ts")
const { GET: getPagesFeed } =
  await import("../src/routes/(app)/feed/pages/[argument]/[...extra]/+server.ts")
const { GET: getInterwiki } =
  await import("../src/routes/(native)/[x+2d]/wikidot-interwiki/interwikiFrame.html/+server.ts")
const { wikidotFrameCache } = await import("../src/lib/server/wikidot-frame-cache.ts")
const { POST: postSass } =
  await import("../src/routes/(native)/[x+2d]/api/sass/+server.ts")

const originalClientRequest = client.request.bind(client)

after(() => {
  client.request = originalClientRequest
})

beforeEach(() => {
  client.request = originalClientRequest
  wikidotFrameCache.clear()
})

test("translate/compare load returns only params and origin without unused mirror URLs", () => {
  const result = loadCompare({
    url: new URL(
      "https://scp-wiki.wikijump.localhost/translate/compare?source_site=scp-wiki&source_slug=scp-8980&target_site=scp-jp&target_slug=scp-8980&offset=1&zoom=85"
    )
  })
  assert.deepEqual(Object.keys(result).sort(), ["origin", "params"])
  assert.equal(result.origin, "https://scp-wiki.wikijump.localhost")
  assert.equal(result.params.sourceSlug, "scp-8980")
  assert.equal(result.params.offset, 1)
  assert.equal(result.params.zoom, 85)
})

test("translate/source-diff returns early with trimmed params when no slug is supplied", async () => {
  let cookieReads = 0
  let rpcCalls = 0
  client.request = async () => {
    rpcCalls += 1
    return null
  }
  const url = new URL("https://scp-wiki.wikijump.localhost/translate/source-diff")
  const result = await loadSourceDiff({
    url,
    request: new Request(url),
    cookies: {
      get: () => {
        cookieReads += 1
        return undefined
      }
    }
  } as unknown as Parameters<typeof loadSourceDiff>[0])

  assert.equal(cookieReads, 0)
  assert.equal(rpcCalls, 0)
  assert.deepEqual(Object.keys(result.params).sort(), [
    "sourceSite",
    "sourceSlug",
    "targetSite",
    "targetSlug"
  ])
  assert.equal(result.source, null)
  assert.equal(result.target, null)
})

test("translate/source-diff deduplicates site_get and identical page_view RPCs", async () => {
  const calls: string[] = []
  client.request = async (method, params) => {
    const input = params as { site?: string; route?: { slug?: string } }
    calls.push(
      method === "site_get" ? `site_get:${input.site}` : `page_view:${input.route?.slug}`
    )
    if (method === "site_get") return { site_id: 7 }
    if (method === "page_view") {
      return { type: "found", data: { wikitext: `body:${input.route?.slug}` } }
    }
    throw new Error(`Unexpected RPC ${method}`)
  }

  const diffUrl = new URL(
    "https://scp-wiki.wikijump.localhost/translate/source-diff?source_site=scp-wiki&source_slug=scp-173&target_site=scp-wiki&target_slug=scp-174"
  )
  const diffResult = await loadSourceDiff({
    url: diffUrl,
    request: new Request(diffUrl, { headers: { "accept-language": "en" } }),
    cookies: { get: () => undefined }
  } as unknown as Parameters<typeof loadSourceDiff>[0])
  assert.deepEqual(calls.sort(), [
    "page_view:scp-173",
    "page_view:scp-174",
    "site_get:scp-wiki"
  ])
  assert.deepEqual(diffResult.source, { text: "body:scp-173" })
  assert.deepEqual(diffResult.target, { text: "body:scp-174" })

  calls.length = 0
  const sameUrl = new URL(
    "https://scp-wiki.wikijump.localhost/translate/source-diff?source_site=scp-wiki&source_slug=scp-173&target_site=scp-wiki&target_slug=scp-173"
  )
  const sameResult = await loadSourceDiff({
    url: sameUrl,
    request: new Request(sameUrl, { headers: { "accept-language": "en" } }),
    cookies: { get: () => undefined }
  } as unknown as Parameters<typeof loadSourceDiff>[0])
  assert.deepEqual(calls, ["site_get:scp-wiki", "page_view:scp-173"])
  assert.deepEqual(sameResult.source, { text: "body:scp-173" })
  assert.deepEqual(sameResult.target, { text: "body:scp-173" })
})

test("translate/source-diff preserves site, permission, missing, and transport errors", async () => {
  client.request = async (method, params) => {
    const input = params as { site?: string; route?: { slug?: string } }
    if (method === "site_get") {
      if (input.site === "missing-site") return null
      if (input.site === "error-site") throw new Error("boom")
      return { site_id: input.site === "denied-site" ? 2 : 3 }
    }
    if (method === "page_view") {
      if (input.route?.slug === "secret") return { type: "permissions" }
      return { type: "missing" }
    }
    throw new Error(`Unexpected RPC ${method}`)
  }

  const run = async (query: string) => {
    const url = new URL(
      `https://scp-wiki.wikijump.localhost/translate/source-diff${query}`
    )
    return loadSourceDiff({
      url,
      request: new Request(url),
      cookies: { get: () => undefined }
    } as unknown as Parameters<typeof loadSourceDiff>[0])
  }

  const first = await run(
    "?source_site=missing-site&source_slug=a&target_site=error-site&target_slug=b"
  )
  assert.deepEqual(first.source, { error: "Site not found." })
  assert.deepEqual(first.target, { error: "Could not load wikitext. Try again." })

  const second = await run(
    "?source_site=denied-site&source_slug=secret&target_site=ok-site&target_slug=gone"
  )
  assert.deepEqual(second.source, { error: "Permission denied." })
  assert.deepEqual(second.target, { error: "Page not found." })
})

test("interwiki frame coalesces concurrent cold misses and clears failed in-flight entries", async () => {
  const url = new URL(
    "https://scp-wiki.wikijump.localhost/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-173"
  )
  let calls = 0
  let release!: () => void
  const gate = new Promise<void>((resolve) => {
    release = resolve
  })
  const cromFetch: typeof fetch = async () => {
    calls += 1
    await gate
    return new Response(
      JSON.stringify({
        data: { page: { translations: [{ url: "https://scp-jp.wikidot.com/scp-173" }] } }
      }),
      { status: 200, headers: { "content-type": "application/json" } }
    )
  }

  const pending = Array.from({ length: 5 }, () =>
    getInterwiki({ url, fetch: cromFetch } as Parameters<typeof getInterwiki>[0])
  )
  release()
  const responses = await Promise.all(pending)
  const bodies = await Promise.all(responses.map((response) => response.text()))

  assert.equal(calls, 1)
  assert.equal(wikidotFrameCache.size(), 1)
  for (const body of bodies) assert.equal(body, bodies[0])

  wikidotFrameCache.clear()
  let failedCalls = 0
  const failingFetch: typeof fetch = async () => {
    failedCalls += 1
    return new Response("down", { status: 503 })
  }
  const failed = await getInterwiki({
    url,
    fetch: failingFetch
  } as Parameters<typeof getInterwiki>[0])
  assert.equal(failed.status, 200)
  assert.equal(failedCalls, 1)
  assert.equal(wikidotFrameCache.size(), 0)

  const recovered = await getInterwiki({
    url,
    fetch: cromFetch
  } as Parameters<typeof getInterwiki>[0])
  assert.match(await recovered.text(), /scp-jp\.wikidot\.com/u)
  assert.equal(calls, 2)
  assert.equal(wikidotFrameCache.size(), 1)

  const unknownUrl = new URL(
    "https://scp-wiki.wikijump.localhost/-/wikidot-interwiki/interwikiFrame.html?lang=xx&community=unknown&pagename=scp-173"
  )
  const unknown = await getInterwiki({
    url: unknownUrl,
    fetch: async () => {
      throw new Error("unknown community must not call Crom")
    }
  } as unknown as Parameters<typeof getInterwiki>[0])
  assert.equal(unknown.status, 200)
  assert.match(await unknown.text(), /style="display: none"/u)
  assert.equal(wikidotFrameCache.size(), 2)
})

test("api/sass handles validation errors, compilation errors, and cached success responses", async () => {
  const invoke = (body: string, address = "192.0.2.80") =>
    postSass({
      request: new Request("https://scp-wiki.wikijump.localhost/-/api/sass", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body
      }),
      getClientAddress: () => address
    } as Parameters<typeof postSass>[0])

  const badJson = await invoke("{")
  assert.equal(badJson.status, 400)
  assert.deepEqual(await badJson.json(), {
    ok: false,
    error: "Invalid JSON request body."
  })

  const badType = await invoke("[]")
  assert.equal(badType.status, 400)
  assert.deepEqual(await badType.json(), {
    ok: false,
    error: "Request body must be a JSON object."
  })

  const missingSource = await invoke("{}")
  assert.equal(missingSource.status, 400)
  assert.deepEqual(await missingSource.json(), {
    ok: false,
    error: "Missing required 'source' string."
  })

  const syntaxError = await invoke(JSON.stringify({ source: ".bad { color: ; }" }))
  assert.equal(syntaxError.status, 400)
  const syntaxPayload = await syntaxError.json()
  assert.equal(syntaxPayload.ok, false)
  assert.equal(typeof syntaxPayload.line, "number")

  const first = await invoke(
    JSON.stringify({
      source: "$c: #123\n.item\n  color: $c\n",
      syntax: "indented",
      style: "compressed"
    })
  )
  assert.equal(first.status, 200)
  const expected = {
    ok: true,
    css: ".item{color:#123}",
    syntax: "indented",
    style: "compressed"
  }
  assert.deepEqual(await first.json(), expected)

  const cached = await invoke(
    JSON.stringify({
      source: "$c: #123\n.item\n  color: $c\n",
      syntax: "indented",
      style: "compressed"
    })
  )
  assert.equal(cached.status, 200)
  assert.deepEqual(await cached.json(), expected)
  const body = JSON.stringify({
    source: "$c: #123\n.item\n  color: $c\n",
    syntax: "indented",
    style: "compressed"
  })
  for (let i = 3; i < 6; i++) assert.equal((await invoke(body)).status, 200)
  const limited = await invoke(body)
  assert.equal(limited.status, 429)
  assert.deepEqual(await limited.json(), {
    ok: false,
    error: "Sass compilation rate limit exceeded. Please retry shortly."
  })
  assert.equal((await invoke(body, "192.0.2.81")).status, 200)
})

test("feed route handlers use static headers and pre-parsed URL instances", async () => {
  client.request = async (method) => {
    if (method === "wikidot_forum_feed") {
      return {
        scope: "site",
        site_name: "Direct Site",
        site_description: "Desc",
        items: []
      }
    }
    if (method === "wikidot_list_pages_feed") {
      return { items: [] }
    }
    throw new Error(`Unexpected RPC ${method}`)
  }

  const forumUrl = new URL("https://scp-wiki.wikijump.localhost/feed/forum/threads.xml")
  const forumRes = await getForumFeed({
    request: new Request(forumUrl, {
      headers: { "X-Wikijump-Site-Id": "17", "X-Wikijump-Site-Slug": "test" }
    }),
    params: { feed: "threads.xml" },
    cookies: { get: () => undefined }
  } as unknown as Parameters<typeof getForumFeed>[0])
  assert.equal(forumRes.status, 200)
  assert.equal(forumRes.headers.get("content-type"), "text/xml;charset=utf-8")
  assert.equal(forumRes.headers.get("cache-control"), "no-cache, must-revalidate")
  assert.match(await forumRes.text(), /Direct Site - new forum threads/u)

  const pagesUrl = new URL(
    "https://scp-wiki.wikijump.localhost/feed/pages/category/news/t/News"
  )
  const pagesRes = await getPagesFeed({
    request: new Request(pagesUrl, {
      headers: { "X-Wikijump-Site-Id": "17", "X-Wikijump-Site-Slug": "test" }
    }),
    url: pagesUrl
  } as Parameters<typeof getPagesFeed>[0])
  assert.equal(pagesRes.status, 200)
  assert.equal(pagesRes.headers.get("content-type"), "text/xml;charset=utf-8")
  assert.match(await pagesRes.text(), /<title>News<\/title>/u)
})
