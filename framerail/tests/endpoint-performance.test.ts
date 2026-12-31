import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { after, test } from "node:test"

import {
  createPreviewImageCache as createIsolatedPreviewImageCache,
  previewImageCache,
  previewImageCacheKey
} from "../src/lib/server/preview-image-cache.ts"
import { buildApiV1Index } from "../src/lib/server/wikijump-api-v1.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const moduleHooks = registerNodeTestModuleHooks()

const { client } = await import("../src/lib/server/deepwell/index.ts")
const { siteBackupExport } = await import("../src/lib/server/deepwell/site-backup.ts")
const { siteSettingsExport, siteSettingsImport } =
  await import("../src/lib/server/deepwell/site-settings-transfer.ts")
const apiIndexGetRoute: SsrModuleExport = (
  await import("../src/routes/api/v1/+server.ts")
).GET
const teapotFallbackRoute: SsrModuleExport = (
  await import("../src/routes/api/v1/teapot/+server.ts")
).fallback
const previewImageGetRoute: SsrModuleExport = (
  await import("../src/routes/(app)/[slug]/preview-image.svg/+server.ts")
).GET
const sitemapIndexGetRoute: SsrModuleExport = (
  await import("../src/routes/(app)/sitemap.xml/+server.ts")
).GET
const sitemapShardGetRoute: SsrModuleExport = (
  await import("../src/routes/(app)/sitemap_page_[n].xml/+server.ts")
).GET
const settingsExportGetRoute: SsrModuleExport = (
  await import("../src/routes/(native)/[x+2d]/admin/site-settings-export/+server.ts")
).GET
const settingsImportPostRoute: SsrModuleExport = (
  await import("../src/routes/(native)/[x+2d]/admin/site-settings-import/+server.ts")
).POST

const siteId = 29
const sessionToken = "endpoint-performance-session"
const clientIp = "192.0.2.55"
const siteHeaders = {
  "X-Wikijump-Site-Id": String(siteId),
  "X-Wikijump-Site-Slug": "test"
}

const siteRequest = (url: string, init: RequestInit = {}) =>
  new Request(url, { ...init, headers: { ...siteHeaders, ...(init.headers ?? {}) } })

const endpointTest = (name: string, run: () => Promise<void> | void) =>
  test(name, async () => {
    const previousClientRequest = Reflect.get(client, "request") as typeof client.request
    try {
      await run()
    } finally {
      client.request = previousClientRequest
    }
  })

after(() => {
  moduleHooks.deregister()
})

endpointTest(
  "API index and teapot responses reuse deterministic serialized bodies",
  async () => {
    const indexResponse = (await apiIndexGetRoute({})) as Response
    assert.equal(indexResponse.status, 200)
    assert.equal(indexResponse.headers.get("content-type"), "application/json")
    const indexBody = await indexResponse.text()
    assert.equal(indexBody, JSON.stringify(buildApiV1Index()))
    assert.equal(
      indexResponse.headers.get("content-length"),
      Buffer.byteLength(indexBody).toString()
    )

    const secondIndexResponse = (await apiIndexGetRoute({})) as Response
    assert.notEqual(secondIndexResponse, indexResponse)
    assert.equal(await secondIndexResponse.text(), indexBody)

    const teapotResponse = (await teapotFallbackRoute({})) as Response
    assert.equal(teapotResponse.status, 418)
    assert.equal(
      teapotResponse.headers.get("content-type"),
      "application/json; charset=utf-8"
    )
    assert.deepEqual(await teapotResponse.json(), {
      status: 418,
      error: "I'm a teapot",
      message: "Short and stout."
    })
  }
)

endpointTest(
  "preview image cache keys store and return bounded serialized SVG entries",
  () => {
    const cache = createIsolatedPreviewImageCache()
    const key = previewImageCacheKey({
      slug: "scp-173",
      title: "SCP-173",
      siteName: "SCP Wiki",
      author: "Moto42",
      rating: 900,
      tags: ["euclid", "scp"],
      backgroundColor: "#16181d",
      accentColor: "#2288ff",
      badgeLabel: "Series I"
    })
    assert.equal(cache.get(key), null)
    cache.set(key, "<svg>cached</svg>")
    assert.equal(cache.get(key), "<svg>cached</svg>")
  }
)

endpointTest(
  "preview-image responses use a byte-bounded deterministic SVG cache",
  async () => {
    const query = new URLSearchParams({
      title: "SCP-173",
      site: "SCP Wiki",
      author: "Moto42",
      rating: "900",
      tags: "euclid, scp,,horror",
      bg: "#16181d",
      accent: "#2288ff",
      badge: "Series I"
    })
    const keyInput = {
      slug: "scp-173",
      title: "SCP-173",
      siteName: "SCP Wiki",
      author: "Moto42",
      rating: 900,
      tags: ["euclid", "scp", "horror"],
      backgroundColor: "#16181d",
      accentColor: "#2288ff",
      badgeLabel: "Series I"
    }
    const firstResponse = (await previewImageGetRoute({
      params: { slug: "scp-173" },
      url: new URL(`https://wikijump.test/scp-173/preview-image.svg?${query}`)
    })) as Response
    assert.equal(firstResponse.status, 200)
    assert.equal(firstResponse.headers.get("cache-control"), "public, max-age=300")
    const firstBody = await firstResponse.text()
    assert.match(firstBody, /<svg/u)
    assert.match(firstBody, /SCP-173/u)
    assert.equal(previewImageCache.get(previewImageCacheKey(keyInput)), firstBody)

    const sentinel = "<svg>cached</svg>"
    const cachedKeyInput = { ...keyInput, slug: "scp-2747" }
    previewImageCache.set(previewImageCacheKey(cachedKeyInput), sentinel)
    const cachedResponse = (await previewImageGetRoute({
      params: { slug: "scp-2747" },
      url: new URL(`https://wikijump.test/scp-2747/preview-image.svg?${query}`)
    })) as Response
    assert.equal(await cachedResponse.text(), sentinel)
  }
)

const deferred = <T>() => {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

endpointTest("the sitemap index overlaps inventory and origin lookups", async () => {
  const inventory = deferred<unknown>()
  const domain = deferred<string>()
  const methods: string[] = []
  client.request = (method) => {
    methods.push(method)
    if (method === "wikidot_sitemap") return inventory.promise
    if (method === "site_domain") return domain.promise
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const responsePromise = sitemapIndexGetRoute({
    request: siteRequest("https://wikijump.test/sitemap.xml")
  }) as Promise<Response>
  await new Promise<void>((resolve) => setImmediate(resolve))
  assert.deepEqual(new Set(methods), new Set(["site_domain", "wikidot_sitemap"]))

  domain.resolve("scp-wiki.example")
  inventory.resolve({ entries: [], shard_count: 2 })
  const response = await responsePromise
  assert.equal(response.status, 200)
  const body = await response.text()
  assert.match(body, /sitemap_page_1\.xml/u)
  assert.match(body, /sitemap_page_2\.xml/u)
})

endpointTest(
  "the sitemap shard route awaits the overlapped origin lookup for valid output",
  async () => {
    client.request = async (method) => {
      if (method === "wikidot_sitemap") {
        return {
          entries: [{ slug: "scp-173", last_modified: "2026-05-22T00:00:00+00:00" }],
          shard_count: null
        }
      }
      if (method === "site_domain") return "scp-wiki.example"
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const response = (await sitemapShardGetRoute({
      params: { n: "1" },
      request: siteRequest("https://wikijump.test/sitemap_page_1.xml")
    })) as Response
    assert.equal(response.status, 200)
    const body = await response.text()
    assert.match(body, /https:\/\/scp-wiki\.example\/scp-173/u)
    assert.match(body, /<lastmod>2026-05-22<\/lastmod>/u)
  }
)

endpointTest(
  "sitemap routes preserve inventory-first status behavior when origin resolution fails",
  async () => {
    const originError = new Error("domain lookup failed")
    client.request = async (method) => {
      if (method === "site_domain") throw originError
      if (method === "wikidot_sitemap") return null
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const missingIndex = (await sitemapIndexGetRoute({
      request: siteRequest("https://wikijump.test/sitemap.xml")
    })) as Response
    assert.equal(missingIndex.status, 404)

    const missingShard = (await sitemapShardGetRoute({
      params: { n: "1" },
      request: siteRequest("https://wikijump.test/sitemap_page_1.xml")
    })) as Response
    assert.equal(missingShard.status, 404)
  }
)

endpointTest(
  "sitemap routes rethrow origin failures after valid inventory output",
  async () => {
    const originError = new Error("domain lookup failed")
    client.request = async (method, params) => {
      if (method === "site_domain") throw originError
      if (method === "wikidot_sitemap") {
        return params?.shard === 0
          ? { entries: [], shard_count: 1 }
          : {
              entries: [{ slug: "scp-173", last_modified: "2026-05-22T00:00:00+00:00" }],
              shard_count: null
            }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    await assert.rejects(
      sitemapIndexGetRoute({
        request: siteRequest("https://wikijump.test/sitemap.xml")
      }),
      originError
    )
    await assert.rejects(
      sitemapShardGetRoute({
        params: { n: "1" },
        request: siteRequest("https://wikijump.test/sitemap_page_1.xml")
      }),
      originError
    )
  }
)

endpointTest(
  "admin settings transfer endpoints keep category filtering and hexadecimal payload encoding",
  async () => {
    const exportDocument = "[general]\n"
    const calls: { method: string; params: Record<string, unknown> }[] = []
    client.request = async (method, params) => {
      calls.push({ method, params: params as Record<string, unknown> })
      if (method === "site_settings_export") {
        return {
          document: Buffer.from(exportDocument, "utf8").toString("hex"),
          categories: ["general"]
        }
      }
      if (method === "site_settings_import") {
        return {
          snapshot: "00ff",
          applied_categories: ["general"],
          failed_category: null,
          failed_field: null,
          error: null
        }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const exportUrl = new URL(
      "https://wikijump.test/-/admin/site-settings-export?category=general&category=&category=security"
    )
    const exportResponse = (await settingsExportGetRoute({
      url: exportUrl,
      request: siteRequest(exportUrl.href),
      locals: { requestContext: { sessionToken, siteId } },
      getClientAddress: () => clientIp
    })) as Response
    assert.equal(exportResponse.status, 200)
    assert.equal(await exportResponse.text(), exportDocument)
    assert.deepEqual(calls[0].params.categories, ["general", "security"])

    const formData = new FormData()
    formData.set(
      "document",
      new File(["[general]\n"], "settings.toml", { type: "application/toml" })
    )
    formData.append("category", "general")
    formData.append("category", "")
    const importResponse = (await settingsImportPostRoute({
      request: siteRequest("https://wikijump.test/-/admin/site-settings-import", {
        method: "POST",
        body: formData
      }),
      locals: { requestContext: { sessionToken, siteId } },
      getClientAddress: () => clientIp
    })) as Response
    assert.equal(importResponse.status, 200)
    const importBody = (await importResponse.json()) as { snapshot: string }
    assert.equal(importBody.snapshot, Buffer.from("00ff", "hex").toString("base64"))
    assert.deepEqual(calls[1].params.categories, ["general"])
    assert.equal(
      calls[1].params.document,
      Buffer.from("[general]\n", "utf8").toString("hex")
    )
  }
)

endpointTest(
  "site transfer helpers encode binary payloads and validate hexadecimal responses",
  async () => {
    const calls: { method: string; params: Record<string, unknown> }[] = []
    client.request = async (method, params) => {
      calls.push({ method, params: params as Record<string, unknown> })
      if (method === "site_backup_export") return "000102ff"
      if (method === "site_settings_export") {
        return {
          document: Buffer.from("[general]\n", "utf8").toString("hex"),
          categories: []
        }
      }
      if (method === "site_settings_import") {
        return {
          snapshot: "00ff",
          applied_categories: [],
          failed_category: null,
          failed_field: null,
          error: null
        }
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const backup = await siteBackupExport(siteId, { siteId, sessionToken })
    assert.deepEqual([...backup], [0, 1, 2, 255])

    const exported = await siteSettingsExport(siteId, undefined, clientIp, {
      siteId,
      sessionToken
    })
    assert.equal(exported.document.toString("utf8"), "[general]\n")

    const bufferImport = await siteSettingsImport(
      siteId,
      Buffer.from([1, 2]),
      ["general"],
      clientIp,
      { siteId, sessionToken }
    )
    assert.equal(bufferImport.snapshot.toString("hex"), "00ff")
    assert.equal(calls[2].params.document, "0102")

    const bytesImport = await siteSettingsImport(
      siteId,
      new Uint8Array([3, 4]),
      undefined,
      clientIp,
      { siteId, sessionToken }
    )
    assert.equal(bytesImport.snapshot.toString("hex"), "00ff")
    assert.equal(calls[3].params.document, "0304")
  }
)
