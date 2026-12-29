import assert from "node:assert/strict"
import { describe, it } from "node:test"
import {
  OfflinePageOffsetStore,
  extractOffsetLinksFromHtml,
  extractPageContentFromDocumentHtml,
  parseOffsetFromPath,
  preloadPageOffsetsForOfflineReading,
  type OfflineOffsetStorageLike
} from "../src/lib/wikidot/offline-page-offsets.ts"

function createMemoryStorage(): OfflineOffsetStorageLike {
  const map = new Map<string, string>()
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value)
    },
    removeItem: (key) => {
      map.delete(key)
    }
  }
}

describe("offline page offsets", () => {
  it("parses only same-origin offset links for the current page slug", () => {
    const origin = "https://scp-wiki.wikijump.dev"
    assert.equal(parseOffsetFromPath("/scp-2998/offset/0", "scp-2998", origin), 0)
    assert.equal(parseOffsetFromPath("/SCP-2998/offset/3/", "scp-2998", origin), 3)
    assert.equal(
      parseOffsetFromPath(
        "https://scp-wiki.wikijump.dev/scp-2998/offset/2",
        "scp-2998",
        origin
      ),
      2
    )
    assert.equal(parseOffsetFromPath("/other-page/offset/1", "scp-2998", origin), null)
    assert.equal(parseOffsetFromPath("/scp-2998/offset/-1", "scp-2998", origin), null)
    assert.equal(parseOffsetFromPath("/scp-2998/offset/abc", "scp-2998", origin), null)
    assert.equal(parseOffsetFromPath("/scp-2998/offset/1", "scp-2998", "not a URL"), null)
    assert.equal(
      parseOffsetFromPath("https://evil.example/scp-2998/offset/1", "scp-2998", origin),
      null
    )
  })

  it("extracts deduplicated sorted offset numbers from rendered HTML", () => {
    const html = `
      <p><a href="/scp-2998/offset/2">Skip ahead</a></p>
      <p><a href="/scp-2998/offset/1">Next</a></p>
      <p><a href="/scp-2998/offset/2">Duplicate</a></p>
      <p><a href="/unrelated/offset/9">Other</a></p>
    `
    assert.deepEqual(
      extractOffsetLinksFromHtml(html, "scp-2998", "https://scp-wiki.wikijump.dev"),
      [1, 2]
    )
  })

  it("extracts page-content HTML with nested divs and document title", () => {
    const docHtml = `<!doctype html>
      <html>
        <head><title>SCP-2998 — Iteration 2</title></head>
        <body>
          <div id="page-content">
            <div class="blockquote"><p>Nested content</p></div>
            <a href="/scp-2998/offset/2">Continue</a>
          </div>
          <div id="footer">Footer</div>
        </body>
      </html>`

    const extracted = extractPageContentFromDocumentHtml(docHtml)
    assert.ok(extracted)
    assert.equal(extracted.title, "SCP-2998 — Iteration 2")
    assert.ok(extracted.html.includes("Nested content"))
    assert.ok(!extracted.html.includes("Footer"))
  })

  it("preloads chained offsets recursively and stores them for offline reading", async () => {
    const origin = "https://scp-wiki.wikijump.dev"
    const store = new OfflinePageOffsetStore(createMemoryStorage(), origin)
    const fetchedUrls: string[] = []

    const pagesByUrl: Record<string, string> = {
      "/scp-2998/offset/1": `<html><head><title>Iteration 1</title></head><body><div id="page-content"><p>Part 2</p><a href="/scp-2998/offset/2">Next</a></div></body></html>`,
      "/scp-2998/offset/2": `<html><head><title>Iteration 2</title></head><body><div id="page-content"><p>Part 3 (Final)</p><a href="/scp-2998/offset/0">Back to start</a></div></body></html>`
    }

    const mockFetch: typeof fetch = async (input) => {
      const url = typeof input === "string" ? input : input.toString()
      fetchedUrls.push(url)
      const body = pagesByUrl[url]
      if (!body) {
        return new Response("Not found", { status: 404 })
      }
      return new Response(body, { status: 200 })
    }

    const stored = await preloadPageOffsetsForOfflineReading({
      slug: "scp-2998",
      currentOffset: 0,
      currentTitle: "Iteration 0",
      currentHtml: `<p>Part 1</p><a href="/scp-2998/offset/1">Next</a>`,
      baseOrigin: origin,
      store,
      fetcher: mockFetch
    })

    assert.deepEqual(stored, [0, 1, 2])
    assert.deepEqual(fetchedUrls, ["/scp-2998/offset/1", "/scp-2998/offset/2"])
    assert.equal(store.get("scp-2998", 0)?.title, "Iteration 0")
    assert.equal(store.get("scp-2998", 1)?.title, "Iteration 1")
    assert.ok(store.get("scp-2998", 2)?.html.includes("Part 3 (Final)"))
  })
})
