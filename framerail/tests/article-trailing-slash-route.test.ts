import assert from "node:assert/strict"
import {
  createServer as createHttpServer,
  request as httpRequest,
  type IncomingMessage,
  type Server,
  type ServerResponse
} from "node:http"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { resetDevelopmentArticleResponseCacheStores } from "../src/lib/server/cache/article-response/runtime.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const siteHeaders = {
  "Accept-Language": "en",
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

const viewer = {
  site: {
    site_id: 17,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: null,
    deleted_at: null,
    from_wikidot: true,
    slug: "scp-wiki",
    name: "SCP Foundation",
    tagline: "",
    description: "",
    locale: "en",
    default_page: "main",
    top_bar_page: null,
    side_bar_page: null,
    preferred_domain: null,
    layout: "wikidot",
    license: "cc-by-sa-3.0"
  },
  site_settings: {},
  promoted_sites: [],
  site_file_domain: "scp-wiki.wjfiles.localhost",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  license_kind: "standard",
  license_html: null,
  user_session: null
}

const foundPage = (slug: string, title: string, redirectPage: string | null = null) => ({
  type: "found",
  data: {
    options: {},
    redirect_page: redirectPage,
    redirect_kind: redirectPage === null ? null : "wikidot_module",
    wikitext: "",
    compiled_body_html: `<p>${slug} body</p>`,
    compiled_body_styles: [],
    compiled_top_bar_html: null,
    compiled_side_bar_html: null,
    theme: { type: "default" },
    page: {
      page_id: 23,
      page_category_id: 5,
      slug,
      from_wikidot: true,
      layout: null,
      created_at: "2026-01-01T00:00:00Z",
      updated_at: null,
      discussion_thread_id: null
    },
    page_revision: { revision_number: 1, from_wikidot: true, title },
    wikidot_snapshot: null,
    wikidot_breadcrumbs: [],
    attributions: [],
    page_rating: { enabled: false },
    page_discussion: { enabled: false },
    data_form: null,
    legacy_actions: [],
    rate_actions: null,
    membership_actions: [],
    meta_tags: []
  }
})

const articleViews: {
  method: string
  route: { slug?: string; extra?: string } | null
}[] = []

const rpcResult = (
  method: string,
  params: { route?: { slug?: string; extra?: string } }
) => {
  if (method === "article_view") {
    articleViews.push({ method, route: params.route ?? null })
    const slug = params.route?.slug
    if (slug === "about") {
      return {
        ...viewer,
        article_page_cache_key: null,
        public_content_cache_fence: null,
        anonymous_permission_cache_fence: null,
        page: foundPage("about", "About", "/about-the-scp-foundation")
      }
    }
    return {
      ...viewer,
      article_page_cache_key: null,
      public_content_cache_fence: null,
      anonymous_permission_cache_fence: null,
      page: foundPage(slug ?? "scp-002", "SCP-002")
    }
  }
  if (method === "article_view_cache_metadata") {
    return {
      article_page_cache_key: null,
      public_content_cache_fence: null,
      anonymous_permission_cache_fence: null
    }
  }
  if (method === "translate") return {}
  throw new Error(`Unexpected Deepwell method ${method}`)
}

const readBody = async (request: IncomingMessage) => {
  const chunks: Buffer[] = []
  for await (const chunk of request) chunks.push(Buffer.from(chunk))
  return Buffer.concat(chunks).toString("utf8")
}

const deepwellHandler = async (request: IncomingMessage, response: ServerResponse) => {
  let rpcRequest:
    | {
        id?: unknown
        method?: string
        params?: { route?: { slug?: string; extra?: string } }
      }
    | undefined
  try {
    rpcRequest = JSON.parse(await readBody(request))
    response.writeHead(200, { "content-type": "application/json" }).end(
      JSON.stringify({
        jsonrpc: "2.0",
        id: rpcRequest?.id ?? null,
        result: rpcResult(rpcRequest?.method ?? "", rpcRequest?.params ?? {})
      })
    )
  } catch (error) {
    response.writeHead(200, { "content-type": "application/json" }).end(
      JSON.stringify({
        jsonrpc: "2.0",
        id: rpcRequest?.id ?? null,
        error: {
          code: -32603,
          message: error instanceof Error ? error.message : String(error)
        }
      })
    )
  }
}

const listen = async (server: Server) => {
  await new Promise<void>((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      resolve()
    })
  })
  const address = server.address() as import("node:net").AddressInfo
  if (address === null || typeof address === "string") {
    throw new Error("expected the test server to listen on a TCP port")
  }
  return address.port
}

const closeServer = async (server: Server) => {
  await new Promise<void>((resolve, reject) => {
    server.close((error) => (error ? reject(error) : resolve()))
  })
}

const get = (
  url: string
): Promise<{
  status: number
  location: string | null
  body: string
  normalize: string | null
}> =>
  new Promise((resolve, reject) => {
    const target = new URL(url)
    const request = httpRequest(
      {
        hostname: target.hostname,
        port: target.port,
        path: `${target.pathname}${target.search}`,
        method: "GET",
        headers: siteHeaders
      },
      (response) => {
        const chunks: Buffer[] = []
        response.on("data", (chunk) => chunks.push(Buffer.from(chunk)))
        response.on("end", () => {
          const location = response.headers.location
          const normalize = response.headers["x-sveltekit-normalize"]
          resolve({
            status: response.statusCode ?? 0,
            location: Array.isArray(location) ? location[0] : (location ?? null),
            normalize: Array.isArray(normalize) ? normalize[0] : (normalize ?? null),
            body: Buffer.concat(chunks).toString("utf8")
          })
        })
      }
    )
    request.on("error", reject)
    request.end()
  })

let previousWorkingDirectory = ""
let previousEnvironment: Record<string, string | undefined> = {}
let deepwellServer: Server | undefined
let vite: Awaited<ReturnType<typeof createTestViteServer>> | undefined
let framerailServer: Server | undefined
let baseUrl = ""

before(async () => {
  previousWorkingDirectory = process.cwd()
  previousEnvironment = {
    DEEPWELL_HOST: process.env.DEEPWELL_HOST,
    DEEPWELL_PORT: process.env.DEEPWELL_PORT,
    DEEPWELL_RPC_TOKEN: process.env.DEEPWELL_RPC_TOKEN
  }

  deepwellServer = createHttpServer((request, response) => {
    void deepwellHandler(request, response)
  })
  const deepwellPort = await listen(deepwellServer)
  process.env.DEEPWELL_HOST = "127.0.0.1"
  process.env.DEEPWELL_PORT = String(deepwellPort)
  process.env.DEEPWELL_RPC_TOKEN = "a".repeat(64)

  process.chdir(root)
  vite = await createTestViteServer()
  if (!vite) throw new Error("vite did not start")
  const server = vite
  const pageRoute = (await server.ssrLoadModule(
    "/src/routes/(app)/[slug]/[...extra]/+page.server.ts"
  )) as { trailingSlash?: string }
  const platformRoute = (await server.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/+page.server.ts"
  )) as { trailingSlash?: string }
  assert.equal(pageRoute.trailingSlash, "ignore")
  assert.equal(platformRoute.trailingSlash, undefined)

  framerailServer = createHttpServer((request, response) =>
    server.middlewares(request, response)
  )
  const framerailPort = await listen(framerailServer)
  baseUrl = `http://127.0.0.1:${framerailPort}`
})

after(async () => {
  const framerail = framerailServer
  if (framerail) await closeServer(framerail)
  if (vite) await vite.close()
  resetDevelopmentArticleResponseCacheStores()
  const deepwell = deepwellServer
  if (deepwell) await closeServer(deepwell)
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
  for (const [name, value] of Object.entries(previousEnvironment)) {
    if (value === undefined) delete process.env[name]
    else process.env[name] = value
  }
})

test("a trailing article slash loads the page instead of emitting a prior 308", async () => {
  articleViews.length = 0
  const slashed = await get(`${baseUrl}/scp-002/`)
  const unslashed = await get(`${baseUrl}/scp-002`)

  assert.equal(slashed.status, 200)
  assert.equal(slashed.normalize, null)
  assert.match(slashed.body, /<title>SCP-002 - SCP Foundation<\/title>/u)
  assert.match(slashed.body, /<p>scp-002 body<\/p>/u)
  assert.equal(unslashed.status, 200)
  assert.match(unslashed.body, /<title>SCP-002 - SCP Foundation<\/title>/u)
  assert.deepEqual(
    articleViews.map((call) => call.route),
    [
      { slug: "scp-002", extra: "" },
      { slug: "scp-002", extra: "" }
    ]
  )
})

test("a trailing slash on a Redirect-module page reaches the module 301", async () => {
  articleViews.length = 0
  const slashed = await get(`${baseUrl}/about/`)
  const unslashed = await get(`${baseUrl}/about`)

  for (const response of [slashed, unslashed]) {
    assert.equal(response.status, 301)
    assert.equal(response.normalize, null)
    assert.equal(response.location, "/about-the-scp-foundation")
  }
  assert.deepEqual(
    articleViews.map((call) => call.route),
    [
      { slug: "about", extra: "" },
      { slug: "about", extra: "" }
    ]
  )
})

test("the platform /-/ prefix keeps its trailing-slash 308", async () => {
  articleViews.length = 0
  const response = await get(`${baseUrl}/-/`)

  assert.equal(response.status, 308)
  assert.equal(response.normalize, "1")
  assert.equal(new URL(response.location ?? "", `${baseUrl}/-/`).pathname, "/-")
  assert.deepEqual(articleViews, [])
})
