import type { SsrModuleExport } from "./test-types.ts"
import { strict as assert } from "node:assert"
import { ClientRequest, createServer } from "node:http"
import { Socket, type AddressInfo } from "node:net"
import { after, test, type TestContext } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const { XmlRpcFault } = await import("../src/lib/server/xmlrpc/protocol.ts")
const {
  MAX_XML_RPC_FILE_BYTES,
  decodeXmlRpcBase64,
  getFileOne,
  getFilesMeta,
  getPageOne,
  getPagesMeta,
  getPosts,
  saveFileOne,
  savePageOne,
  selectCategories,
  selectFiles,
  selectPages,
  selectPosts,
  selectTags
} = await import("../src/lib/server/xmlrpc/resource-methods.ts")
after(() => hooks.deregister())

type XmlRpcCall = Parameters<typeof selectCategories>[0]
type StubHandler = (
  method: string,
  params: SsrModuleExport,
  context?: SsrModuleExport
) => SsrModuleExport | Promise<SsrModuleExport>

const restoreEnv = (name: string, value: string | undefined) => {
  if (value === undefined) delete process.env[name]
  else process.env[name] = value
}

const installEnvironment = (
  t: TestContext,
  values: Record<string, string | undefined>
) => {
  const originals: Record<string, string | undefined> = {}
  for (const [name, value] of Object.entries(values)) {
    originals[name] = process.env[name]
    restoreEnv(name, value)
  }
  t.after(() => {
    for (const [name, value] of Object.entries(originals)) restoreEnv(name, value)
  })
}

const installWriteCredentials = (t: TestContext) => {
  installEnvironment(t, {
    XML_RPC_WRITE_USERNAME: "coverage-writer",
    XML_RPC_WRITE_PASSWORD: "coverage-password"
  })
}

const installClientStub = (
  t: TestContext,
  handler: StubHandler,
  options: { credentials?: boolean } = {}
) => {
  if (options.credentials !== false) installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  const originalError = console.error
  console.error = () => {}
  const calls: {
    method: string
    params: SsrModuleExport
    context: SsrModuleExport
  }[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    return handler(method, params, context)
  }
  t.after(() => {
    client.request = originalRequest
    console.error = originalError
  })
  return calls
}

const writeHandler = (
  overrides: Record<
    string,
    (
      params: SsrModuleExport,
      context?: SsrModuleExport
    ) => SsrModuleExport | Promise<SsrModuleExport>
  > = {}
): StubHandler => {
  return (method, params, context) => {
    if (Object.prototype.hasOwnProperty.call(overrides, method)) {
      return overrides[method](params, context)
    }
    if (method === "site_get") return { site_id: 17 }
    if (method === "login") return { session_token: "coverage-session" }
    if (method === "session_get") return { user_id: 37 }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }
}

const expectFault = async (
  promise: Promise<unknown>,
  faultCode: number,
  faultString: string | RegExp,
  httpStatus?: number
) => {
  await assert.rejects(promise, (error: unknown) => {
    assert.ok(error instanceof XmlRpcFault, `Expected XmlRpcFault, got ${String(error)}`)
    assert.equal(error.faultCode, faultCode)
    if (typeof faultString === "string") assert.equal(error.faultString, faultString)
    else assert.match(error.faultString, faultString)
    if (httpStatus !== undefined) assert.equal(error.httpStatus, httpStatus)
    return true
  })
}

const expectSyncFault = (
  callback: () => unknown,
  faultCode: number,
  faultString: string | RegExp,
  httpStatus?: number
) => {
  assert.throws(callback, (error: unknown) => {
    assert.ok(error instanceof XmlRpcFault, `Expected XmlRpcFault, got ${String(error)}`)
    assert.equal(error.faultCode, faultCode)
    if (typeof faultString === "string") assert.equal(error.faultString, faultString)
    else assert.match(error.faultString, faultString)
    if (httpStatus !== undefined) assert.equal(error.httpStatus, httpStatus)
    return true
  })
}

const call = (methodName: string, params: unknown[] = []): XmlRpcCall =>
  ({ methodName, params }) as XmlRpcCall

const basePage = {
  page_id: 11,
  revision_id: 12,
  page_created_at: "2026-01-01T00:00:00Z",
  page_updated_at: null as string | null,
  page_revision_count: 3,
  revision_created_at: "2026-01-02T00:00:00Z",
  revision_user_id: 13,
  title: "Page Title",
  slug: "page-slug",
  tags: ["tag"],
  rating: 1.6,
  wikitext: "Page source" as string | null,
  compiled_body_html: "<p>Page source</p>" as string | null,
  compiled_body_styles: [] as string[]
}

const baseFile = {
  file_id: 21,
  file_created_at: "2026-01-01T00:00:00Z",
  file_updated_at: null,
  revision_id: 22,
  revision_created_at: "2026-01-02T00:00:00Z",
  revision_user_id: 23,
  name: "file 1.txt",
  mime: "text/plain",
  size: 4,
  revision_comments: "file comment"
}

const pageViewFound = (slug: string) => ({
  type: "found",
  data: { page: { slug } }
})

const buildPageHandler = (
  extra: Record<
    string,
    (
      params: SsrModuleExport,
      context?: SsrModuleExport
    ) => SsrModuleExport | Promise<SsrModuleExport>
  > = {}
) =>
  writeHandler({
    page_get: () => basePage,
    page_view: (params) => pageViewFound(params.route.slug),
    page_lifecycle_identity: () => ({
      created_by: "Snapshot Creator",
      updated_by: "Native Updater"
    }),
    parent_get_direct_metadata: () => null,
    forum_post_page_summary: () => ({
      comments: 0,
      commented_at: null,
      commented_by: null
    }),
    page_select: () => [],
    ...extra
  })

const reserveClosedPort = async () => {
  const server = createServer()
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()))
  const address = server.address() as AddressInfo
  await new Promise<void>((resolve) => server.close(() => resolve()))
  return address.port
}

const startUploadServer = async (
  t: TestContext,
  respond?: (request: SsrModuleExport, response: SsrModuleExport, body: Buffer) => void
) => {
  const uploads: {
    method: string | undefined
    url: string | undefined
    headers: SsrModuleExport
    body: Buffer
  }[] = []
  const server = createServer((request, response) => {
    const chunks: Buffer[] = []
    request.on("data", (chunk: Buffer) => chunks.push(chunk))
    request.on("end", () => {
      const body = Buffer.concat(chunks)
      uploads.push({
        method: request.method,
        url: request.url,
        headers: request.headers,
        body
      })
      if (respond) respond(request, response, body)
      else response.writeHead(200).end()
    })
  })
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()))
  t.after(
    () =>
      new Promise<void>((resolve) => {
        server.close(() => resolve())
        server.closeAllConnections()
      })
  )
  const address = server.address() as AddressInfo
  return { port: address.port, uploads }
}

test("categories.select maps category slugs from Deepwell", async (t) => {
  const calls = installClientStub(
    t,
    writeHandler({
      category_get_all: () => [{ slug: "component" }, { slug: "creatures" }]
    }),
    { credentials: false }
  )

  const result = await selectCategories(call("categories.select", [{ site: "scp-wiki" }]))

  assert.deepEqual(result, ["component", "creatures"])
  assert.deepEqual(calls, [
    {
      method: "category_get_all",
      params: { site: "scp-wiki" },
      context: undefined
    }
  ])
})

test("tags.select forwards optional filters with the write principal", async (t) => {
  const calls = installClientStub(
    t,
    writeHandler({
      page_tags_select: () => ["alpha", "beta"]
    })
  )

  assert.deepEqual(
    await selectTags(call("tags.select", [{ site: "scp-wiki" }]), "192.0.2.1"),
    ["alpha", "beta"]
  )
  const firstTags = calls.find(({ method }) => method === "page_tags_select")
  assert.deepEqual(firstTags?.params, { site: "scp-wiki" })
  assert.deepEqual(firstTags?.context, { sessionToken: "coverage-session" })

  await selectTags(
    call("tags.select", [{ site: "scp-wiki", categories: ["scp", "tale"] }]),
    "192.0.2.1"
  )
  assert.deepEqual(calls.at(-1)?.params, {
    site: "scp-wiki",
    categories: ["scp", "tale"]
  })

  await selectTags(
    call("tags.select", [{ site: "scp-wiki", categories: [] }]),
    "192.0.2.1"
  )
  assert.deepEqual(calls.at(-1)?.params, { site: "scp-wiki", categories: [] })

  await selectTags(
    call("tags.select", [{ site: "scp-wiki", pages: ["scp-173"] }]),
    "192.0.2.1"
  )
  assert.deepEqual(calls.at(-1)?.params, { site: "scp-wiki", pages: ["scp-173"] })

  await selectTags(call("tags.select", [{ site: "scp-wiki", pages: [] }]), "192.0.2.1")
  assert.deepEqual(calls.at(-1)?.params, { site: "scp-wiki", pages: [] })
})

test("tags.select rejects combined and oversized filters before authentication", async (t) => {
  const calls = installClientStub(t, writeHandler(), { credentials: false })

  await expectFault(
    selectTags(
      call("tags.select", [{ site: "scp-wiki", categories: ["a"], pages: ["b"] }]),
      "192.0.2.1"
    ),
    -32602,
    "tags.select accepts categories or pages, not both"
  )
  await expectFault(
    selectTags(
      call("tags.select", [
        { site: "scp-wiki", categories: Array.from({ length: 101 }, (_, i) => `c${i}`) }
      ]),
      "192.0.2.1"
    ),
    -32602,
    "tags.select categories is limited to 100 entries"
  )
  await expectFault(
    selectTags(
      call("tags.select", [
        { site: "scp-wiki", pages: Array.from({ length: 11 }, (_, i) => `p${i}`) }
      ]),
      "192.0.2.1"
    ),
    -32602,
    "tags.select pages is limited to 10 entries"
  )
  assert.deepEqual(calls, [])
})

test("pages.select forwards every validated filter form", async (t) => {
  const calls = installClientStub(
    t,
    writeHandler({
      page_select: (params) => [String(params.site)]
    })
  )

  assert.deepEqual(
    await selectPages(call("pages.select", [{ site: "scp-wiki" }]), "192.0.2.2"),
    ["scp-wiki"]
  )
  assert.deepEqual(calls.at(-1)?.params, { site: "scp-wiki" })

  const maximal = {
    site: "scp-wiki",
    pagetype: " Hidden ",
    categories: ["scp", "tale"],
    tags_any: ["a"],
    tags_all: ["b"],
    tags_none: ["c"],
    parent: "scp-series",
    created_by: "author",
    rating: " >= 4.5 ",
    order: " Rating DESC "
  }
  await selectPages(call("pages.select", [maximal]), "192.0.2.2")
  assert.deepEqual(calls.at(-1)?.params, maximal)

  for (const pagetype of ["", "   ", "*", "ALL", "normal", "page", "pages", "hidden"]) {
    await selectPages(call("pages.select", [{ site: "scp-wiki", pagetype }]), "192.0.2.2")
  }

  for (const rating of [
    "",
    "   ",
    "5",
    "4.5",
    ".5",
    "5.",
    "-3",
    "+3",
    "1e2",
    "1E-2",
    ">=4.5",
    " <= 4 ",
    "!=0",
    "==1",
    ">2",
    "<3",
    "=4"
  ]) {
    await selectPages(call("pages.select", [{ site: "scp-wiki", rating }]), "192.0.2.2")
  }

  for (const order of [
    "",
    "   ",
    "created_at",
    "created",
    "updated_at",
    "updated",
    "fullname",
    "full_name",
    "slug",
    "name",
    "title",
    "rating",
    "score",
    "Title",
    "title asc",
    "title ASC",
    "title ascending",
    "title desc",
    "title DESCENDING",
    "  rating   desc  "
  ]) {
    await selectPages(call("pages.select", [{ site: "scp-wiki", order }]), "192.0.2.2")
  }

  assert.ok(calls.filter(({ method }) => method === "page_select").length >= 45)
})

test("pages.select rejects invalid filter values and oversized arrays", async (t) => {
  const calls = installClientStub(t, writeHandler(), { credentials: false })

  await expectFault(
    selectPages(
      call("pages.select", [{ site: "scp-wiki", pagetype: "forum" }]),
      "192.0.2.3"
    ),
    -32602,
    "Unsupported pages.select pagetype: forum"
  )
  for (const rating of ["abc", ">=", "1.2.3", "1e999", "-1e999"]) {
    await expectFault(
      selectPages(call("pages.select", [{ site: "scp-wiki", rating }]), "192.0.2.3"),
      -32602,
      `Invalid pages.select rating filter: ${rating}`
    )
  }
  await expectFault(
    selectPages(
      call("pages.select", [{ site: "scp-wiki", order: "title asc extra" }]),
      "192.0.2.3"
    ),
    -32602,
    "Invalid pages.select order expression: title asc extra"
  )
  await expectFault(
    selectPages(
      call("pages.select", [{ site: "scp-wiki", order: "Missing" }]),
      "192.0.2.3"
    ),
    -32602,
    "Unsupported pages.select order field: missing"
  )
  await expectFault(
    selectPages(
      call("pages.select", [{ site: "scp-wiki", order: "Title Sideways" }]),
      "192.0.2.3"
    ),
    -32602,
    "Unsupported pages.select order direction: sideways"
  )
  await expectFault(
    selectPages(
      call("pages.select", [
        {
          site: "scp-wiki",
          tags_any: Array.from({ length: 101 }, (_, i) => `t${i}`)
        }
      ]),
      "192.0.2.3"
    ),
    -32602,
    "pages.select tags_any is limited to 100 entries"
  )
  assert.deepEqual(calls, [])
})

test("pages.get_meta enforces limits and short-circuits an empty batch", async (t) => {
  const calls = installClientStub(t, writeHandler(), { credentials: false })

  await expectFault(
    getPagesMeta(
      call("pages.get_meta", [
        { site: "scp-wiki", pages: Array.from({ length: 11 }, (_, i) => `p${i}`) }
      ]),
      "192.0.2.4"
    ),
    -32602,
    "pages.get_meta pages is limited to 10 entries"
  )
  assert.deepEqual(calls, [])

  assert.deepEqual(
    await getPagesMeta(
      call("pages.get_meta", [{ site: "scp-wiki", pages: [] }]),
      "192.0.2.4"
    ),
    {}
  )
  assert.deepEqual(
    calls.map(({ method }) => method),
    ["site_get"]
  )
})

test("pages.get_meta returns authorized pages with parent and lifecycle metadata", async (t) => {
  const pagesBySlug: Record<string, SsrModuleExport> = {
    "with-parent": {
      ...basePage,
      slug: "with-parent",
      page_updated_at: null,
      revision_created_at: "2026-02-02T00:00:00Z",
      rating: 1.6
    },
    "hidden-view": { ...basePage, slug: "hidden-view" },
    "mismatch-view": { ...basePage, slug: "mismatch-view" },
    plain: {
      ...basePage,
      slug: "plain",
      page_updated_at: "2026-03-03T00:00:00Z",
      rating: 2.6
    }
  }
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: (params) => pagesBySlug[params.page] ?? null,
      page_view: (params) => {
        if (params.route.slug === "hidden-view") return { type: "missing" }
        if (params.route.slug === "mismatch-view") {
          return pageViewFound("different-slug")
        }
        return pageViewFound(params.route.slug)
      },
      parent_get_direct_metadata: (params) =>
        params.page === "with-parent"
          ? { slug: "parent-page", title: "Parent Title" }
          : null,
      page_lifecycle_identity: () => ({
        created_by: "Snapshot Creator",
        updated_by: "Native Updater"
      })
    })
  )

  const result = await getPagesMeta(
    call("pages.get_meta", [
      {
        site: "scp-wiki",
        pages: ["with-parent", "missing-page", "hidden-view", "mismatch-view", "plain"]
      }
    ]),
    "192.0.2.5"
  )

  assert.deepEqual(Object.keys(result).sort(), ["plain", "with-parent"])
  const withParent = result["with-parent"] as Record<string, SsrModuleExport>
  assert.equal(withParent.fullname, "with-parent")
  assert.equal(withParent.title, "Page Title")
  assert.equal(withParent.created_at, "2026-01-01T00:00:00Z")
  assert.equal(withParent.created_by, "Snapshot Creator")
  assert.equal(withParent.updated_at, "2026-02-02T00:00:00Z")
  assert.equal(withParent.updated_by, "Native Updater")
  assert.equal(withParent.parent_fullname, "parent-page")
  assert.deepEqual(withParent.tags, ["tag"])
  assert.equal(withParent.rating, 2)
  assert.equal(withParent.revisions, 3)

  const plain = result.plain as Record<string, SsrModuleExport>
  assert.equal(plain.updated_at, "2026-03-03T00:00:00Z")
  assert.equal(plain.parent_fullname, null)
  assert.equal(plain.rating, 3)

  const lifecycleCalls = calls.filter(
    ({ method }) => method === "page_lifecycle_identity"
  )
  assert.deepEqual(lifecycleCalls.map(({ params }) => params.page).sort(), [
    "plain",
    "with-parent"
  ])
})

test("pages.get_meta faults when page_view, page_get, or parent metadata are malformed", async (t) => {
  let pageResponse: SsrModuleExport = basePage
  let viewResponse: SsrModuleExport = pageViewFound(basePage.slug)
  let parentResponse: SsrModuleExport = null
  installClientStub(
    t,
    writeHandler({
      page_get: () => pageResponse,
      page_view: () => viewResponse,
      page_lifecycle_identity: () => ({
        created_by: "Creator",
        updated_by: "Updater"
      }),
      parent_get_direct_metadata: () => parentResponse
    })
  )

  viewResponse = {}
  await expectFault(
    getPagesMeta(
      call("pages.get_meta", [{ site: "scp-wiki", pages: [basePage.slug] }]),
      "192.0.2.6"
    ),
    -32603,
    "Malformed Deepwell response: page_view"
  )

  viewResponse = pageViewFound(basePage.slug)
  pageResponse = {}
  await expectFault(
    getPagesMeta(
      call("pages.get_meta", [{ site: "scp-wiki", pages: [basePage.slug] }]),
      "192.0.2.6"
    ),
    -32603,
    "Malformed Deepwell response: page_get"
  )

  pageResponse = basePage
  parentResponse = { slug: 1, title: "Parent" }
  await expectFault(
    getPagesMeta(
      call("pages.get_meta", [{ site: "scp-wiki", pages: [basePage.slug] }]),
      "192.0.2.6"
    ),
    -32603,
    "Malformed Deepwell response: parent_get_direct_metadata"
  )
})

test("pages.get_meta faults when lifecycle identity is unavailable", async (t) => {
  let lifecycle: SsrModuleExport = { created_by: "Creator", updated_by: "Updater" }
  let lifecycleThrows = false
  installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      page_view: () => pageViewFound(basePage.slug),
      page_lifecycle_identity: () => {
        if (lifecycleThrows) throw new Error("lifecycle unavailable")
        return lifecycle
      },
      parent_get_direct_metadata: () => null
    })
  )

  const cases: { value?: SsrModuleExport; throws?: boolean }[] = [
    { value: null },
    { value: { created_by: 1, updated_by: null } },
    { value: { created_by: null, updated_by: "Updater" } },
    { value: { created_by: "Creator", updated_by: null } },
    { throws: true }
  ]
  for (const testCase of cases) {
    lifecycleThrows = testCase.throws === true
    lifecycle = testCase.value
    await expectFault(
      getPagesMeta(
        call("pages.get_meta", [{ site: "scp-wiki", pages: [basePage.slug] }]),
        "192.0.2.7"
      ),
      -32603,
      "Page lifecycle identity unavailable"
    )
  }
})

test("pages.get_one returns the complete page payload and handles null body fields", async (t) => {
  let bodyResponse: SsrModuleExport = basePage
  let parentResponse: SsrModuleExport = { slug: "parent-page", title: "Parent Title" }
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_get: (params) => (params.details?.wikitext ? bodyResponse : basePage),
      parent_get_direct_metadata: () => parentResponse,
      forum_post_page_summary: () => ({
        comments: 3,
        commented_at: "2026-04-04T00:00:00Z",
        commented_by: "Commenter"
      }),
      page_select: () => ["child-1", "child-2"]
    })
  )

  const result = (await getPageOne(
    call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
    "192.0.2.8"
  )) as Record<string, SsrModuleExport>
  assert.deepEqual(result, {
    fullname: "page-slug",
    title: "Page Title",
    created_at: "2026-01-01T00:00:00Z",
    created_by: "Snapshot Creator",
    updated_at: "2026-01-02T00:00:00Z",
    updated_by: "Native Updater",
    parent_fullname: "parent-page",
    tags: ["tag"],
    rating: 2,
    revisions: 3,
    comments: 3,
    commented_at: "2026-04-04T00:00:00Z",
    commented_by: "Commenter",
    parent_title: "Parent Title",
    children: 2,
    content: "Page source",
    html: "<p>Page source</p>"
  })
  const childQuery = calls.find(({ method }) => method === "page_select")
  assert.deepEqual(childQuery?.params, { site: "scp-wiki", parent: basePage.slug })

  bodyResponse = {
    ...basePage,
    wikitext: null,
    compiled_body_html: null
  }
  parentResponse = null
  const nullBody = (await getPageOne(
    call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
    "192.0.2.8"
  )) as Record<string, SsrModuleExport>
  assert.equal(nullBody.content, "")
  assert.equal(nullBody.html, "")
  assert.equal(nullBody.parent_fullname, null)
  assert.equal(nullBody.parent_title, null)
})

test("pages.get_one faults on missing, unauthorized, or malformed records", async (t) => {
  let mode = "missing-page"
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: (params) => {
        if (mode === "missing-page") return null
        if (mode === "missing-body") return params.details?.wikitext ? null : basePage
        if (mode === "malformed-page") return {}
        return basePage
      },
      page_view: (params) => {
        if (mode === "unauthorized") return { type: "missing" }
        if (mode === "malformed-view") return {}
        return pageViewFound(params.route.slug)
      },
      page_lifecycle_identity: () => ({
        created_by: "Creator",
        updated_by: "Updater"
      }),
      parent_get_direct_metadata: () => null,
      forum_post_page_summary: () =>
        mode === "malformed-summary"
          ? {}
          : { comments: 0, commented_at: null, commented_by: null },
      page_select: () => []
    })
  )

  await expectFault(
    getPageOne(
      call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
      "192.0.2.9"
    ),
    406,
    "Argument page invalid: page does not exist"
  )

  mode = "missing-body"
  await expectFault(
    getPageOne(
      call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
      "192.0.2.9"
    ),
    406,
    "Argument page invalid: page does not exist"
  )

  mode = "unauthorized"
  await expectFault(
    getPageOne(
      call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
      "192.0.2.9"
    ),
    403,
    "XML-RPC user is not allowed to view this page",
    403
  )

  mode = "malformed-view"
  await expectFault(
    getPageOne(
      call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
      "192.0.2.9"
    ),
    -32603,
    "Malformed Deepwell response: page_view"
  )

  mode = "malformed-page"
  await expectFault(
    getPageOne(
      call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
      "192.0.2.9"
    ),
    -32603,
    "Malformed Deepwell response: page_get"
  )

  mode = "malformed-summary"
  await expectFault(
    getPageOne(
      call("pages.get_one", [{ site: "scp-wiki", page: basePage.slug }]),
      "192.0.2.9"
    ),
    -32603,
    "Malformed Deepwell response: forum_post_page_summary"
  )
  assert.ok(calls.length > 0)
})

test("pages.save_one rejects unsupported modes and watcher notifications", async (t) => {
  const calls = installClientStub(t, writeHandler(), { credentials: false })

  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: basePage.slug, save_mode: "bogus" }
      ]),
      "192.0.2.10"
    ),
    -32602,
    "Unsupported pages.save_one save_mode: bogus"
  )
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: basePage.slug, notify_watchers: true }
      ]),
      "192.0.2.10"
    ),
    -32602,
    "pages.save_one notify_watchers is not implemented"
  )
  assert.deepEqual(calls, [])
})

test("pages.save_one enforces create, update, parent, and rename guards", async (t) => {
  const pageLookups: string[] = []
  installClientStub(
    t,
    writeHandler({
      page_get: (params) => {
        pageLookups.push(params.page)
        if (params.page === "existing") return basePage
        if (params.page === "existing-parent") {
          return { ...basePage, slug: "existing-parent", title: "Parent" }
        }
        if (params.page === "rename-target") {
          return { ...basePage, slug: "rename-target" }
        }
        return null
      }
    })
  )

  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: "existing", save_mode: "create" }
      ]),
      "192.0.2.11"
    ),
    409,
    "Argument page invalid: page already exists"
  )
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: "missing", save_mode: "update" }
      ]),
      "192.0.2.11"
    ),
    406,
    "Argument page invalid: page does not exist"
  )
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        {
          site: "scp-wiki",
          page: "existing",
          save_mode: "update",
          parent_fullname: "no-parent"
        }
      ]),
      "192.0.2.11"
    ),
    406,
    "Argument parent_fullname invalid: parent page does not exist"
  )
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        {
          site: "scp-wiki",
          page: "existing",
          save_mode: "update",
          rename_as: "rename-target"
        }
      ]),
      "192.0.2.11"
    ),
    409,
    "Argument rename_as invalid: page already exists"
  )
  assert.deepEqual(pageLookups, [
    "existing",
    "missing",
    "existing",
    "no-parent",
    "existing",
    "rename-target"
  ])
})

test("pages.save_one rejects unavailable edit permission and view authorization", async (t) => {
  let permissionResponse: SsrModuleExport = { can_edit: true }
  let viewResponse: SsrModuleExport = pageViewFound(basePage.slug)
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_edit_permission: () => permissionResponse,
      page_view: () => viewResponse
    })
  )

  for (const permission of [null, [], { can_edit: "yes" }]) {
    permissionResponse = permission
    await expectFault(
      savePageOne(
        call("pages.save_one", [
          { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
        ]),
        "192.0.2.12"
      ),
      -32603,
      "Malformed Deepwell response: page_edit_permission"
    )
  }

  permissionResponse = { can_edit: false }
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
      ]),
      "192.0.2.12"
    ),
    403,
    "XML-RPC user is not allowed to edit this page",
    403
  )
  assert.equal(
    calls.some(({ method }) => method === "page_view"),
    false
  )
  assert.equal(
    calls.some(({ method }) => method === "page_lifecycle_identity"),
    false
  )

  permissionResponse = { can_edit: true }
  viewResponse = { type: "missing" }
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
      ]),
      "192.0.2.12"
    ),
    403,
    "XML-RPC user is not allowed to view this page",
    403
  )
  assert.equal(
    calls.some(({ method }) => method === "page_lifecycle_identity"),
    false
  )
})

test("pages.save_one validates actor display names for existing and new pages", async (t) => {
  let userResponse: SsrModuleExport = { user_id: 37, name: " Actor ", slug: "actor" }
  let userThrows = false
  let pageExists = true
  installClientStub(
    t,
    buildPageHandler({
      page_get: () => (pageExists ? basePage : null),
      page_edit_permission: () => ({ can_edit: true }),
      user_get: () => {
        if (userThrows) throw new Error("user unavailable")
        return userResponse
      }
    })
  )

  const existingCases: { value?: SsrModuleExport; throws?: boolean }[] = [
    { throws: true },
    { value: null },
    { value: { user_id: 99, name: "Other", slug: "other" } },
    { value: { user_id: 37, name: 1, slug: "actor" } },
    { value: { user_id: 37, name: "   ", slug: "actor" } }
  ]
  for (const testCase of existingCases) {
    userThrows = testCase.throws === true
    userResponse = testCase.value
    await expectFault(
      savePageOne(
        call("pages.save_one", [
          { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
        ]),
        "192.0.2.13"
      ),
      -32603,
      "Page lifecycle identity unavailable"
    )
  }

  userThrows = false
  userResponse = null
  pageExists = false
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: "new-page", content: "next", save_mode: "create" }
      ]),
      "192.0.2.13"
    ),
    -32603,
    "Page lifecycle identity unavailable"
  )
})

test("pages.save_one reuses lifecycle identity and treats same-slug renames as no-ops", async (t) => {
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_edit_permission: () => ({ can_edit: true }),
      page_lifecycle_identity: () => ({
        created_by: "Snapshot Creator",
        updated_by: "Native Updater"
      })
    })
  )

  const unchanged = (await savePageOne(
    call("pages.save_one", [
      { site: "scp-wiki", page: basePage.slug, save_mode: "update" }
    ]),
    "192.0.2.14"
  )) as Record<string, SsrModuleExport>
  assert.equal(unchanged.created_by, "Snapshot Creator")
  assert.equal(unchanged.updated_by, "Native Updater")
  assert.equal(
    calls.some(({ method }) => method === "user_get"),
    false
  )
  assert.equal(
    calls.some(({ method }) => method === "page_edit"),
    false
  )
  assert.equal(
    calls.some(({ method }) => method === "page_move"),
    false
  )

  const sameSlug = (await savePageOne(
    call("pages.save_one", [
      {
        site: "scp-wiki",
        page: basePage.slug,
        save_mode: "update",
        rename_as: basePage.slug
      }
    ]),
    "192.0.2.14"
  )) as Record<string, SsrModuleExport>
  assert.equal(sameSlug.fullname, basePage.slug)
  assert.equal(
    calls.some(({ method }) => method === "page_move"),
    false
  )
  assert.equal(calls.filter(({ method }) => method === "page_move").length, 0)
  assert.equal(
    calls.filter(({ method }) => method === "page_lifecycle_identity").length,
    2
  )
})

test("pages.save_one writes content through an edit lease and trims actor name", async (t) => {
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_edit_permission: () => ({ can_edit: true }),
      page_lifecycle_identity: () => ({
        created_by: "Original Creator",
        updated_by: "Old Updater"
      }),
      user_get: () => ({ user_id: 37, name: "  Actor Display  ", slug: "actor" }),
      page_edit_lock_acquire: () => ({
        grant: {
          lock_id: 7001,
          lock_secret: "lease-secret",
          base_revision_id: 12,
          expires_at: "2999-01-01T00:00:00Z"
        },
        conflicts: []
      }),
      page_edit_lock_release: () => true,
      page_edit: () => ({ revision_id: 13 })
    })
  )

  const result = (await savePageOne(
    call("pages.save_one", [
      { site: "scp-wiki", page: basePage.slug, content: "New body", save_mode: "update" }
    ]),
    "192.0.2.15"
  )) as Record<string, SsrModuleExport>

  assert.equal(result.created_by, "Original Creator")
  assert.equal(result.updated_by, "Actor Display")
  const methods = calls.map(({ method }) => method)
  const acquireIndex = methods.indexOf("page_edit_lock_acquire")
  const editIndex = methods.indexOf("page_edit")
  const releaseIndex = methods.indexOf("page_edit_lock_release")
  assert.ok(acquireIndex !== -1 && acquireIndex < editIndex && editIndex < releaseIndex)
  const acquire = calls[acquireIndex]
  assert.deepEqual(acquire.params, { page: basePage.slug, mode: "page" })
  const edit = calls[editIndex]
  assert.deepEqual(edit.params.lease, {
    lock_id: 7001,
    lock_secret: "lease-secret",
    mode: "page"
  })
  assert.equal(edit.params.wikitext, "New body")
  assert.equal(edit.params.revision_comments, "XML-RPC page save")
  const release = calls[releaseIndex]
  assert.deepEqual(release.params, {
    page: basePage.slug,
    lock_id: 7001,
    lock_secret: "lease-secret"
  })
  assert.equal(
    calls.filter(({ method }) => method === "page_lifecycle_identity").length,
    1
  )
  assert.equal(calls.filter(({ method }) => method === "user_get").length, 1)
})

test("pages.save_one writes titles and tags without an edit lease", async (t) => {
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_edit_permission: () => ({ can_edit: true }),
      user_get: () => ({ user_id: 37, name: "Actor", slug: "actor" }),
      page_edit: () => ({ revision_id: 13 })
    })
  )

  await savePageOne(
    call("pages.save_one", [
      {
        site: "scp-wiki",
        page: basePage.slug,
        title: "Retitled",
        revision_comment: "Retitle note",
        save_mode: "update"
      }
    ]),
    "192.0.2.16"
  )
  assert.equal(
    calls.some(({ method }) => method === "page_edit_lock_acquire"),
    false
  )
  const titleEdit = calls.find(({ method }) => method === "page_edit")
  assert.equal(titleEdit?.params.title, "Retitled")
  assert.equal(titleEdit?.params.wikitext, undefined)
  assert.equal(titleEdit?.params.revision_comments, "Retitle note")

  await savePageOne(
    call("pages.save_one", [
      {
        site: "scp-wiki",
        page: basePage.slug,
        tags: ["scp", "tale"],
        save_mode: "update"
      }
    ]),
    "192.0.2.16"
  )
  assert.equal(calls.filter(({ method }) => method === "page_edit").length, 2)
  const tagEdit = calls.filter(({ method }) => method === "page_edit").at(-1)
  assert.deepEqual(tagEdit?.params.tags, ["scp", "tale"])
  assert.equal(tagEdit?.params.title, undefined)
  assert.equal(tagEdit?.params.wikitext, undefined)
})

test("pages.save_one creates pages with defaults and validates reload failures", async (t) => {
  let behavior = "success"
  let creates = 0
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_get: (params) => {
        if (params.page === "new-page") return null
        if (params.page === "created-page") {
          if (behavior === "missing-after-create") return null
          return { ...basePage, slug: "created-page" }
        }
        return { ...basePage, slug: params.page }
      },
      page_create: (params) => {
        creates += 1
        if (behavior === "malformed-create") return {}
        return { slug: params.slug === "new-page" ? "created-page" : "minimal-page" }
      },
      page_edit: () => ({ revision_id: 13 }),
      user_get: () => ({ user_id: 37, name: "Creator", slug: "creator" })
    })
  )

  const created = (await savePageOne(
    call("pages.save_one", [
      {
        site: "scp-wiki",
        page: "new-page",
        content: "Created body",
        title: "Created Title",
        tags: ["tag-a"],
        save_mode: "create"
      }
    ]),
    "192.0.2.17"
  )) as Record<string, SsrModuleExport>
  assert.equal(created.fullname, "created-page")
  assert.equal(created.created_by, "Creator")
  assert.equal(created.updated_by, "Creator")
  const createCall = calls.find(({ method }) => method === "page_create")
  assert.deepEqual(createCall?.params, {
    site_id: 17,
    wikitext: "Created body",
    title: "Created Title",
    alt_title: null,
    slug: "new-page",
    layout: "wikidot",
    revision_comments: "XML-RPC page save",
    user_id: 37,
    ip_address: "192.0.2.17"
  })
  assert.equal(
    calls.some(({ method }) => method === "page_edit_lock_acquire"),
    false
  )
  const createdTagEdit = calls.find(({ method }) => method === "page_edit")
  assert.deepEqual(createdTagEdit?.params.tags, ["tag-a"])
  assert.equal(createdTagEdit?.params.title, undefined)
  assert.equal(createdTagEdit?.params.wikitext, undefined)

  const minimal = (await savePageOne(
    call("pages.save_one", [{ site: "scp-wiki", page: "new-page" }]),
    "192.0.2.17"
  )) as Record<string, SsrModuleExport>
  assert.equal(minimal.fullname, "created-page")
  const minimalCreate = calls.filter(({ method }) => method === "page_create").at(-1)
  assert.equal(minimalCreate?.params.wikitext, "")
  assert.equal(minimalCreate?.params.title, "new-page")
  assert.equal(minimalCreate?.params.slug, "new-page")

  behavior = "missing-after-create"
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: "new-page", save_mode: "create" }
      ]),
      "192.0.2.17"
    ),
    406,
    "Argument page invalid: page does not exist"
  )

  behavior = "malformed-create"
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: "new-page", save_mode: "create" }
      ]),
      "192.0.2.17"
    ),
    -32603,
    "Malformed Deepwell response: page_create"
  )
  assert.equal(creates, 4)
})

test("pages.save_one applies parent additions, removals, and no-ops", async (t) => {
  let currentParents: string[] = []
  const parentUpdates: SsrModuleExport[] = []
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_get: (params) => {
        if (params.page === basePage.slug) return basePage
        return { ...basePage, slug: params.page, title: `Title ${params.page}` }
      },
      page_edit_permission: () => ({ can_edit: true }),
      parent_get_all: () => currentParents,
      parent_update: (params) => {
        parentUpdates.push(params)
        return {}
      }
    })
  )

  const cases: {
    parentFullname: string
    parents: string[]
    expected: SsrModuleExport | null
  }[] = [
    {
      parentFullname: "-",
      parents: ["a", "b"],
      expected: {
        site_id: 17,
        child: basePage.slug,
        add: undefined,
        remove: ["a", "b"]
      }
    },
    { parentFullname: "-", parents: [], expected: null },
    {
      parentFullname: "parent-b",
      parents: [],
      expected: {
        site_id: 17,
        child: basePage.slug,
        add: ["parent-b"],
        remove: undefined
      }
    },
    {
      parentFullname: "parent-b",
      parents: ["parent-a", "parent-b"],
      expected: {
        site_id: 17,
        child: basePage.slug,
        add: undefined,
        remove: ["parent-a"]
      }
    },
    {
      parentFullname: "parent-c",
      parents: ["parent-a"],
      expected: {
        site_id: 17,
        child: basePage.slug,
        add: ["parent-c"],
        remove: ["parent-a"]
      }
    },
    { parentFullname: "parent-a", parents: ["parent-a"], expected: null }
  ]

  for (const testCase of cases) {
    currentParents = testCase.parents
    const before = parentUpdates.length
    await savePageOne(
      call("pages.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          parent_fullname: testCase.parentFullname,
          save_mode: "update"
        }
      ]),
      "192.0.2.18"
    )
    const created = parentUpdates.slice(before)
    if (testCase.expected === null) {
      assert.equal(created.length, 0)
    } else {
      assert.equal(created.length, 1)
      assert.deepEqual(created[0], testCase.expected)
    }
  }
  const parentQuery = calls.find(({ method }) => method === "parent_get_all")
  assert.deepEqual(parentQuery?.params, { site_id: 17, page: basePage.slug })
})

test("pages.save_one renames pages and reports lifecycle actor changes", async (t) => {
  let moved = false
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_get: (params) => {
        if (params.page === basePage.slug) return basePage
        if (params.page === "renamed-slug") {
          return moved ? { ...basePage, slug: "renamed-slug" } : null
        }
        return null
      },
      page_edit_permission: () => ({ can_edit: true }),
      page_lifecycle_identity: () => ({
        created_by: "Snapshot Creator",
        updated_by: "Old Updater"
      }),
      user_get: () => ({ user_id: 37, name: "Actor", slug: "actor" }),
      page_move: (params) => {
        moved = true
        return { new_slug: params.new_slug }
      }
    })
  )

  const result = (await savePageOne(
    call("pages.save_one", [
      {
        site: "scp-wiki",
        page: basePage.slug,
        rename_as: "renamed-slug",
        save_mode: "update"
      }
    ]),
    "192.0.2.19"
  )) as Record<string, SsrModuleExport>

  assert.equal(result.fullname, "renamed-slug")
  assert.equal(result.created_by, "Snapshot Creator")
  assert.equal(result.updated_by, "Actor")
  const move = calls.find(({ method }) => method === "page_move")
  assert.deepEqual(move?.params, {
    site_id: 17,
    page: basePage.slug,
    last_revision_id: basePage.revision_id,
    new_slug: "renamed-slug",
    revision_comments: "XML-RPC page save",
    user_id: 37,
    ip_address: "192.0.2.19"
  })
  assert.ok(
    calls.some(
      ({ method, params }) => method === "page_get" && params.page === "renamed-slug"
    )
  )
})

test("pages.save_one reports edit lease conflicts with section details", async (t) => {
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_edit_permission: () => ({ can_edit: true }),
      user_get: () => ({ user_id: 37, name: "Actor", slug: "actor" }),
      page_edit_lock_acquire: () => ({
        grant: null,
        conflicts: [
          { user_id: 456, mode: "page", section_index: null, seconds_remaining: 812 },
          { user_id: 789, mode: "section", section_index: 2, seconds_remaining: 12 }
        ]
      })
    })
  )

  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
      ]),
      "192.0.2.20"
    ),
    4304,
    "pages.save_one cannot edit page-slug: edit lock conflict (user_id 456, mode page, 812 seconds remaining; user_id 789, mode section, section 2, 12 seconds remaining)"
  )
  assert.equal(
    calls.some(({ method }) => method === "page_edit"),
    false
  )
  assert.equal(
    calls.some(({ method }) => method === "page_edit_lock_release"),
    false
  )
})

test("pages.save_one maps leased edit failures and always releases the lease", async (t) => {
  let editFailure: unknown = null
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_edit_permission: () => ({ can_edit: true }),
      user_get: () => ({ user_id: 37, name: "Actor", slug: "actor" }),
      page_edit_lock_acquire: () => ({
        grant: {
          lock_id: 7001,
          lock_secret: "lease-secret",
          base_revision_id: 12,
          expires_at: "2999-01-01T00:00:00Z"
        },
        conflicts: []
      }),
      page_edit_lock_release: () => true,
      page_edit: () => {
        if (editFailure !== null) throw editFailure
        return { revision_id: 13 }
      }
    })
  )

  const failures: {
    error: unknown
    code: number
    message: string
  }[] = [
    {
      error: Object.assign(new Error("edit lock conflict"), { code: 4304 }),
      code: 4304,
      message: "pages.save_one edit rejected: edit lock conflict (Deepwell 4304)"
    },
    {
      error: Object.assign(new Error("not latest revision"), { code: 4303 }),
      code: 4303,
      message: "pages.save_one edit rejected: the page changed (Deepwell 4303)"
    },
    {
      error: new Error("unexpected bridge failure"),
      code: -32603,
      message: "XML-RPC Deepwell request failed: page_edit"
    }
  ]
  for (const failure of failures) {
    editFailure = failure.error
    const before = calls.filter(
      ({ method }) => method === "page_edit_lock_release"
    ).length
    await expectFault(
      savePageOne(
        call("pages.save_one", [
          { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
        ]),
        "192.0.2.21"
      ),
      failure.code,
      failure.message
    )
    assert.equal(
      calls.filter(({ method }) => method === "page_edit_lock_release").length,
      before + 1
    )
  }
})

test("pages.save_one tolerates release failures and faults when the page vanishes after edit", async (t) => {
  let releaseFails = true
  let bodyGets = 0
  let vanishAfterEdit = false
  const calls = installClientStub(
    t,
    buildPageHandler({
      page_get: (params) => {
        if (!params.details?.wikitext) return basePage
        bodyGets += 1
        if (vanishAfterEdit && bodyGets > 1) return null
        return basePage
      },
      page_edit_permission: () => ({ can_edit: true }),
      user_get: () => ({ user_id: 37, name: "Actor", slug: "actor" }),
      page_edit_lock_acquire: () => ({
        grant: {
          lock_id: 7001,
          lock_secret: "lease-secret",
          base_revision_id: 12,
          expires_at: "2999-01-01T00:00:00Z"
        },
        conflicts: []
      }),
      page_edit_lock_release: () => {
        if (releaseFails) throw new Error("release failed")
        return true
      },
      page_edit: () => ({ revision_id: 13 })
    })
  )

  const saved = (await savePageOne(
    call("pages.save_one", [
      { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
    ]),
    "192.0.2.22"
  )) as Record<string, SsrModuleExport>
  assert.equal(saved.fullname, basePage.slug)
  assert.equal(
    calls.some(({ method }) => method === "page_edit_lock_release"),
    true
  )

  releaseFails = false
  vanishAfterEdit = true
  bodyGets = 0
  await expectFault(
    savePageOne(
      call("pages.save_one", [
        { site: "scp-wiki", page: basePage.slug, content: "next", save_mode: "update" }
      ]),
      "192.0.2.22"
    ),
    406,
    "Argument page invalid: page does not exist"
  )
})

test("files.select returns page file names and validates page ids", async (t) => {
  let pageResponse: SsrModuleExport = basePage
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: () => pageResponse,
      page_get_files: () => [
        { ...baseFile, name: "first.txt" },
        { ...baseFile, name: "second.txt" }
      ]
    }),
    { credentials: false }
  )

  assert.deepEqual(
    await selectFiles(call("files.select", [{ site: "scp-wiki", page: basePage.slug }])),
    ["first.txt", "second.txt"]
  )
  const filesCall = calls.find(({ method }) => method === "page_get_files")
  assert.deepEqual(filesCall?.params, { site_id: 17, page_id: 11, deleted: false })

  pageResponse = null
  await expectFault(
    selectFiles(call("files.select", [{ site: "scp-wiki", page: basePage.slug }])),
    406,
    "Argument page invalid: page does not exist"
  )

  for (const malformedPage of [
    { ...basePage, page_id: undefined },
    { ...basePage, page_id: 1.5 }
  ]) {
    pageResponse = malformedPage
    await expectFault(
      selectFiles(call("files.select", [{ site: "scp-wiki", page: basePage.slug }])),
      -32603,
      "Malformed Deepwell response: page_get"
    )
  }

  pageResponse = basePage
})

test("files.select faults on malformed page and file list responses", async (t) => {
  let pageResponse: SsrModuleExport = {}
  installClientStub(
    t,
    writeHandler({
      page_get: () => pageResponse,
      page_get_files: () => ({})
    }),
    { credentials: false }
  )

  await expectFault(
    selectFiles(call("files.select", [{ site: "scp-wiki", page: basePage.slug }])),
    -32603,
    "Malformed Deepwell response: page_get"
  )
  pageResponse = basePage
  await expectFault(
    selectFiles(call("files.select", [{ site: "scp-wiki", page: basePage.slug }])),
    -32603,
    "Malformed Deepwell response: page_get_files"
  )
})

test("files.get_meta returns metadata for existing files only", async (t) => {
  let fileResponse: SsrModuleExport = baseFile
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: (params) => {
        if (fileResponse === "missing") return null
        return params.file === baseFile.name ? fileResponse : null
      }
    }),
    { credentials: false }
  )

  await expectFault(
    getFilesMeta(
      call("files.get_meta", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          files: Array.from({ length: 11 }, (_, i) => `f${i}`)
        }
      ])
    ),
    -32602,
    "files.get_meta files is limited to 10 entries"
  )
  assert.deepEqual(calls, [])

  fileResponse = { ...baseFile, name: "empty.txt" }
  assert.deepEqual(
    await getFilesMeta(
      call("files.get_meta", [{ site: "scp-wiki", page: basePage.slug, files: [] }])
    ),
    {}
  )
  assert.equal(
    calls.some(({ method }) => method === "file_get"),
    false
  )

  fileResponse = baseFile
  const result = await getFilesMeta(
    call("files.get_meta", [
      {
        site: "scp-wiki",
        page: basePage.slug,
        files: [baseFile.name, "missing.txt"]
      }
    ])
  )
  assert.deepEqual(Object.keys(result), [baseFile.name])
  assert.deepEqual(result[baseFile.name], {
    filename: baseFile.name,
    size: baseFile.size,
    comment: baseFile.revision_comments,
    mime_type: baseFile.mime,
    mime_description: baseFile.mime,
    uploaded_by: "23",
    uploaded_at: baseFile.revision_created_at,
    download_url: `/local--files/scp-wiki/${basePage.slug}/file%201.txt`
  })

  fileResponse = {}
  await expectFault(
    getFilesMeta(
      call("files.get_meta", [
        { site: "scp-wiki", page: basePage.slug, files: [baseFile.name] }
      ])
    ),
    -32603,
    "Malformed Deepwell response: file_get"
  )
})

test("files.get_one returns metadata with base64 content for each data shape", async (t) => {
  let detail: SsrModuleExport = { ...baseFile, data: [1, 2, 3] }
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: (params) => (params.details?.data ? detail : { ...baseFile, size: 3 })
    }),
    { credentials: false }
  )

  const arrayResult = (await getFileOne(
    call("files.get_one", [
      { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
    ])
  )) as Record<string, SsrModuleExport>
  assert.equal(arrayResult.filename, baseFile.name)
  assert.equal(arrayResult.content, Buffer.from([1, 2, 3]).toString("base64"))
  assert.equal(
    arrayResult.download_url,
    `/local--files/scp-wiki/${basePage.slug}/file%201.txt`
  )

  detail = { ...baseFile, size: 3, data: "616263" }
  const hexResult = (await getFileOne(
    call("files.get_one", [
      { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
    ])
  )) as Record<string, SsrModuleExport>
  assert.equal(hexResult.content, Buffer.from("616263", "hex").toString("base64"))

  detail = { ...baseFile, size: 3, data: null }
  const nullData = (await getFileOne(
    call("files.get_one", [
      { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
    ])
  )) as Record<string, SsrModuleExport>
  assert.equal(nullData.content, "")

  detail = { ...baseFile, size: 3 }
  const undefinedData = (await getFileOne(
    call("files.get_one", [
      { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
    ])
  )) as Record<string, SsrModuleExport>
  assert.equal(undefinedData.content, "")
  assert.equal(calls.filter(({ method }) => method === "file_get").length, 8)
})

test("files.get_one faults for missing, oversized, or malformed files", async (t) => {
  let metadataResponse: SsrModuleExport = baseFile
  let detailResponse: SsrModuleExport = { ...baseFile, data: [] }
  installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: (params) => (params.details?.data ? detailResponse : metadataResponse)
    }),
    { credentials: false }
  )

  metadataResponse = null
  await expectFault(
    getFileOne(
      call("files.get_one", [
        { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
      ])
    ),
    406,
    "Argument file invalid: file does not exist"
  )

  metadataResponse = { ...baseFile, size: 6_000_001 }
  await expectFault(
    getFileOne(
      call("files.get_one", [
        { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
      ])
    ),
    413,
    "files.get_one file exceeds local 6 MB read limit",
    413
  )

  metadataResponse = baseFile
  detailResponse = null
  await expectFault(
    getFileOne(
      call("files.get_one", [
        { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
      ])
    ),
    406,
    "Argument file invalid: file does not exist"
  )

  detailResponse = { ...baseFile, size: 6_000_001, data: [] }
  await expectFault(
    getFileOne(
      call("files.get_one", [
        { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
      ])
    ),
    413,
    "files.get_one file exceeds local 6 MB read limit",
    413
  )

  metadataResponse = {}
  detailResponse = { ...baseFile, data: [] }
  await expectFault(
    getFileOne(
      call("files.get_one", [
        { site: "scp-wiki", page: basePage.slug, file: baseFile.name }
      ])
    ),
    -32603,
    "Malformed Deepwell response: file_get"
  )
})

test("files.save_one validates modes, file existence, content, and blob upload responses", async (t) => {
  let existing: SsrModuleExport = null
  let saved: SsrModuleExport = null
  let uploadResponse: SsrModuleExport = {
    pending_blob_id: "pending-1",
    presign_url: "not a url"
  }
  let committed = false
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: () => {
        if (committed) return saved
        return existing
      },
      blob_upload: () => uploadResponse,
      file_create: () => {
        committed = true
        return {}
      },
      file_edit: () => {
        committed = true
        return {}
      },
      blob_cancel: () => true
    })
  )

  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: baseFile.name,
          content: "aGVsbG8=",
          save_mode: "bogus"
        }
      ]),
      "192.0.2.23"
    ),
    -32602,
    "Unsupported files.save_one save_mode: bogus"
  )
  assert.equal(
    calls.some(({ method }) => method === "login"),
    false
  )

  existing = baseFile
  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: baseFile.name,
          content: "aGVsbG8=",
          save_mode: "create"
        }
      ]),
      "192.0.2.23"
    ),
    409,
    "Argument file invalid: file already exists"
  )

  existing = null
  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: baseFile.name,
          content: "aGVsbG8=",
          save_mode: "update"
        }
      ]),
      "192.0.2.23"
    ),
    406,
    "Argument file invalid: file does not exist"
  )

  for (const content of ["abc", "!!!!", "AA=A"]) {
    await expectFault(
      saveFileOne(
        call("files.save_one", [
          {
            site: "scp-wiki",
            page: basePage.slug,
            file: baseFile.name,
            content,
            save_mode: "create"
          }
        ]),
        "192.0.2.23"
      ),
      -32602,
      "Argument content invalid: malformed base64"
    )
  }
  assert.equal(
    calls.some(({ method }) => method === "blob_upload"),
    false
  )

  uploadResponse = {}
  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: baseFile.name,
          content: "aGVsbG8=",
          save_mode: "create"
        }
      ]),
      "192.0.2.23"
    ),
    -32603,
    "Malformed Deepwell response: blob_upload"
  )
  assert.equal(
    calls.some(({ method }) => method === "blob_cancel"),
    false
  )

  uploadResponse = { pending_blob_id: "pending-1", presign_url: "not a url" }
  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: baseFile.name,
          content: "aGVsbG8=",
          save_mode: "create"
        }
      ]),
      "192.0.2.23"
    ),
    -32603,
    "Malformed Deepwell response: blob_upload presign_url"
  )
  assert.equal(calls.filter(({ method }) => method === "blob_cancel").length, 1)

  committed = false
  existing = null
  saved = null
  uploadResponse = {
    pending_blob_id: "pending-1",
    presign_url: "ftp://files.example/upload"
  }
  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: baseFile.name,
          content: "aGVsbG8=",
          save_mode: "create"
        }
      ]),
      "192.0.2.23"
    ),
    -32603,
    "Unsupported blob upload protocol: ftp:"
  )
  assert.equal(calls.filter(({ method }) => method === "blob_cancel").length, 2)
})

test("files.save_one creates and updates files with pending uploads", async (t) => {
  const { port, uploads } = await startUploadServer(t)
  let existing: SsrModuleExport = null
  let saved: SsrModuleExport = {
    ...baseFile,
    name: "upload.txt",
    size: 5,
    revision_comments: "Comment text"
  }
  let committed = false
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: () => (committed ? saved : existing),
      blob_upload: () => ({
        pending_blob_id: "pending-1",
        presign_url: `http://127.0.0.1:${port}/upload`
      }),
      file_create: () => {
        committed = true
        return {}
      },
      file_edit: () => {
        committed = true
        return {}
      }
    })
  )

  const created = (await saveFileOne(
    call("files.save_one", [
      {
        site: "scp-wiki",
        page: basePage.slug,
        file: "upload.txt",
        content: Buffer.from("hello").toString("base64"),
        comment: "Comment text",
        save_mode: "create"
      }
    ]),
    "192.0.2.24"
  )) as Record<string, SsrModuleExport>

  assert.equal(created.filename, "upload.txt")
  assert.equal(created.size, 5)
  assert.equal(created.comment, "Comment text")
  const blobCall = calls.find(({ method }) => method === "blob_upload")
  assert.deepEqual(blobCall?.params, { user_id: 37, blob_size: 5, scope: "page" })
  const createCall = calls.find(({ method }) => method === "file_create")
  assert.deepEqual(createCall?.params, {
    site_id: 17,
    page_id: 11,
    name: "upload.txt",
    uploaded_blob_id: "pending-1",
    revision_comments: "Comment text",
    user_id: 37,
    ip_address: "192.0.2.24",
    bypass_filter: true
  })
  assert.equal(uploads.length, 1)
  assert.equal(uploads[0].method, "PUT")
  assert.equal(uploads[0].url, "/upload")
  assert.equal(uploads[0].headers.host, `127.0.0.1:${port}`)
  assert.equal(uploads[0].headers["content-length"], "5")
  assert.deepEqual(uploads[0].body, Buffer.from("hello"))

  existing = {
    ...baseFile,
    file_id: 31,
    revision_id: 32,
    name: "upload.txt"
  }
  const updateCases: { extra: Record<string, string>; expected: string }[] = [
    { extra: {}, expected: "XML-RPC file save" },
    { extra: { comment: "Comment only" }, expected: "Comment only" },
    {
      extra: { comment: "Ignored comment", revision_comment: "Explicit revision" },
      expected: "Explicit revision"
    }
  ]
  for (const updateCase of updateCases) {
    committed = false
    saved = {
      ...baseFile,
      name: "upload.txt",
      size: 6,
      revision_comments: updateCase.expected
    }
    await saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: "upload.txt",
          content: Buffer.from("update").toString("base64"),
          ...updateCase.extra
        }
      ]),
      "192.0.2.24"
    )
    const edit = calls.filter(({ method }) => method === "file_edit").at(-1)
    assert.equal(edit?.params.file_id, 31)
    assert.equal(edit?.params.last_revision_id, 32)
    assert.equal(edit?.params.uploaded_blob_id, "pending-1")
    assert.equal(edit?.params.revision_comments, updateCase.expected)
    assert.equal(edit?.params.bypass_filter, true)
  }
})

test("files.save_one faults when the saved file cannot be reloaded", async (t) => {
  const { port } = await startUploadServer(t)
  installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: () => null,
      blob_upload: () => ({
        pending_blob_id: "pending-1",
        presign_url: `http://127.0.0.1:${port}/upload`
      }),
      file_create: () => ({})
    })
  )

  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: "missing.txt",
          content: Buffer.from("data").toString("base64"),
          save_mode: "create"
        }
      ]),
      "192.0.2.25"
    ),
    406,
    "Argument file invalid: file does not exist"
  )
})

test("files.save_one handles upload transport errors and response statuses", async (t) => {
  const { port, uploads } = await startUploadServer(t, (request, response) => {
    if (request.url === "/fail") {
      response.writeHead(500).end("blob failed")
      return
    }
    if (request.url === "/large") {
      response.writeHead(503).end("x".repeat(600))
      return
    }
    response.writeHead(200).end()
  })
  const closedPort = await reserveClosedPort()
  let presignUrl = `http://127.0.0.1:${closedPort}/upload`
  let committed = false
  let cancels = 0
  const calls = installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: () => (committed ? { ...baseFile, name: "upload.bin" } : null),
      blob_upload: () => ({
        pending_blob_id: "pending-1",
        presign_url: presignUrl
      }),
      file_create: () => {
        committed = true
        return {}
      },
      blob_cancel: () => {
        cancels += 1
        return true
      }
    })
  )

  const save = () =>
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: "upload.bin",
          content: Buffer.from("payload").toString("base64"),
          save_mode: "create"
        }
      ]),
      "192.0.2.26"
    )

  await expectFault(
    save(),
    -32603,
    new RegExp(`connect ECONNREFUSED 127\\.0\\.0\\.1:${closedPort}`)
  )
  assert.equal(cancels, 1)

  committed = false
  presignUrl = `https://127.0.0.1:${closedPort}/upload`
  await expectFault(
    save(),
    -32603,
    new RegExp(`connect ECONNREFUSED 127\\.0\\.0\\.1:${closedPort}`)
  )
  assert.equal(cancels, 2)

  committed = false
  presignUrl = `http://127.0.0.1:${port}/fail`
  await expectFault(
    save(),
    -32603,
    `Blob upload failed: HTTP 500 connect=http://127.0.0.1:${port} signed_host=127.0.0.1:${port} blob failed`
  )
  assert.equal(cancels, 3)

  committed = false
  presignUrl = `http://127.0.0.1:${port}/large`
  await expectFault(
    save(),
    -32603,
    `Blob upload failed: HTTP 503 connect=http://127.0.0.1:${port} signed_host=127.0.0.1:${port} ${"x".repeat(500)}`
  )
  assert.equal(cancels, 4)

  committed = false
  presignUrl = `http://127.0.0.1:${port}/ok?x=1`
  const saved = (await save()) as Record<string, SsrModuleExport>
  assert.equal(saved.filename, "upload.bin")
  assert.equal(cancels, 4)
  const okUpload = uploads.at(-1)
  assert.equal(okUpload?.url, "/ok?x=1")
  assert.deepEqual(okUpload?.body, Buffer.from("payload"))
  assert.ok(calls.some(({ method }) => method === "file_create"))
})

test("files.save_one rewrites local presigned URLs only in local environments", async (t) => {
  const { port, uploads } = await startUploadServer(t)
  installEnvironment(t, {
    WIKIJUMP_XMLRPC_LOCAL_FILE_UPLOAD: undefined,
    FRAMERAIL_ENV: undefined,
    NODE_ENV: undefined,
    DEEPWELL_HOST: undefined
  })

  let presignUrl = ""
  let committed = false
  let cancels = 0
  installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: () => (committed ? { ...baseFile, name: "upload.bin" } : null),
      blob_upload: () => ({
        pending_blob_id: "pending-local",
        presign_url: presignUrl
      }),
      file_create: () => {
        committed = true
        return {}
      },
      blob_cancel: () => {
        cancels += 1
        return true
      }
    })
  )

  const save = () =>
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: "upload.bin",
          content: Buffer.from("local").toString("base64"),
          save_mode: "create"
        }
      ]),
      "192.0.2.27"
    )

  const connectionAttempts: { host?: string; port: number }[] = []
  const originalConnect = Reflect.get(
    Socket.prototype,
    "connect"
  ) as typeof Socket.prototype.connect
  Socket.prototype.connect = function (
    this: SsrModuleExport,
    ...args: SsrModuleExport[]
  ) {
    const first = args[0]
    const options = Array.isArray(first) ? first[0] : first
    if (typeof options === "object" && options !== null) {
      const host = options.hostname ?? options.host
      const attemptedPort = Number(options.port)
      if (host === "files" || (host === "127.0.0.1" && attemptedPort === 9000)) {
        connectionAttempts.push({ host, port: attemptedPort })
        const rewrittenPort = host === "files" ? attemptedPort : port
        options.host = "127.0.0.1"
        options.hostname = "127.0.0.1"
        options.port = rewrittenPort
      }
    }
    return Reflect.apply(originalConnect, this, args)
  } as unknown as typeof originalConnect
  t.after(() => {
    Socket.prototype.connect = originalConnect
  })

  const setEnv = (name: string, value: string | undefined) => restoreEnv(name, value)

  const clearLocalEnvironment = () => {
    setEnv("WIKIJUMP_XMLRPC_LOCAL_FILE_UPLOAD", undefined)
    setEnv("FRAMERAIL_ENV", undefined)
    setEnv("NODE_ENV", undefined)
    setEnv("DEEPWELL_HOST", undefined)
  }

  clearLocalEnvironment()
  committed = false
  presignUrl = `http://127.0.0.1:${port}/plain?x=1`
  await save()
  assert.equal(uploads.at(-1)?.url, "/plain?x=1")
  assert.equal(uploads.at(-1)?.headers.host, `127.0.0.1:${port}`)

  clearLocalEnvironment()
  setEnv("WIKIJUMP_XMLRPC_LOCAL_FILE_UPLOAD", "1")
  committed = false
  presignUrl = `http://127.0.0.1:${port}/not-files`
  await save()
  assert.equal(uploads.at(-1)?.url, "/not-files")

  clearLocalEnvironment()
  setEnv("FRAMERAIL_ENV", "local")
  committed = false
  presignUrl = `http://127.0.0.1:${port}/frame-env`
  await save()
  assert.equal(uploads.at(-1)?.url, "/frame-env")

  clearLocalEnvironment()
  setEnv("NODE_ENV", "development")
  committed = false
  presignUrl = `http://127.0.0.1:${port}/dev-env`
  await save()
  assert.equal(uploads.at(-1)?.url, "/dev-env")

  clearLocalEnvironment()
  setEnv("WIKIJUMP_XMLRPC_LOCAL_FILE_UPLOAD", "1")
  committed = false
  presignUrl = `http://files:${port}/rewrite?x=1`
  await save()
  assert.equal(uploads.at(-1)?.url, "/rewrite?x=1")
  assert.equal(uploads.at(-1)?.headers.host, `files:${port}`)

  clearLocalEnvironment()
  setEnv("WIKIJUMP_XMLRPC_LOCAL_FILE_UPLOAD", "1")
  setEnv("DEEPWELL_HOST", "deepwell")
  committed = false
  presignUrl = `http://files:${port}/deepwell`
  const deepwellResult = (await save()) as Record<string, SsrModuleExport>
  assert.equal(deepwellResult.filename, "upload.bin")
  assert.equal(uploads.at(-1)?.url, "/deepwell")
  assert.equal(uploads.at(-1)?.headers.host, `files:${port}`)
  assert.ok(
    connectionAttempts.some(
      (attempt) => attempt.host === "files" && attempt.port === port
    )
  )

  clearLocalEnvironment()
  setEnv("WIKIJUMP_XMLRPC_LOCAL_FILE_UPLOAD", "1")
  committed = false
  presignUrl = "http://files/upload"
  const defaultPortResult = (await save()) as Record<string, SsrModuleExport>
  assert.equal(defaultPortResult.filename, "upload.bin")
  assert.equal(uploads.at(-1)?.url, "/upload")
  assert.equal(uploads.at(-1)?.headers.host, "files")
  assert.ok(
    connectionAttempts.some(
      (attempt) => attempt.host === "127.0.0.1" && attempt.port === 9000
    )
  )
  assert.equal(cancels, 0)
})

test("posts.select forwards filters and validates Deepwell post id lists", async (t) => {
  let postsResponse: SsrModuleExport = [1, 2]
  const calls = installClientStub(
    t,
    writeHandler({
      forum_post_select: () => postsResponse
    }),
    { credentials: false }
  )

  assert.deepEqual(
    await selectPosts(call("posts.select", [{ site: "scp-wiki", thread: null }])),
    [1, 2]
  )
  assert.deepEqual(calls.at(-1)?.params, {
    site_id: 17,
    page: undefined,
    reply_to: undefined,
    created_by: undefined
  })

  assert.deepEqual(
    await selectPosts(
      call("posts.select", [
        {
          site: "scp-wiki",
          page: "scp-173",
          reply_to: 42,
          created_by: "author"
        }
      ])
    ),
    [1, 2]
  )
  assert.deepEqual(calls.at(-1)?.params, {
    site_id: 17,
    page: "scp-173",
    reply_to: "42",
    created_by: "author"
  })

  await selectPosts(
    call("posts.select", [{ site: "scp-wiki", page: "scp-173", reply_to: "post-1" }])
  )
  assert.equal(calls.at(-1)?.params.reply_to, "post-1")

  await expectFault(
    selectPosts(call("posts.select", [{ site: "scp-wiki", thread: "thread-1" }])),
    -32602,
    "posts.select thread is not implemented"
  )

  for (const malformed of [{}, "x", ["1"], [1.5], [true], [1, "2"]]) {
    postsResponse = malformed
    await expectFault(
      selectPosts(call("posts.select", [{ site: "scp-wiki" }])),
      -32603,
      "Malformed Deepwell response: forum_post_select"
    )
  }
})

test("files.save_one times out stalled uploads", async (t) => {
  const { port } = await startUploadServer(t, () => {})
  const originalSetTimeout = Reflect.get(
    ClientRequest.prototype,
    "setTimeout"
  ) as typeof ClientRequest.prototype.setTimeout
  ClientRequest.prototype.setTimeout = function (
    this: SsrModuleExport,
    _timeout: number,
    callback?: () => void
  ) {
    return Reflect.apply(originalSetTimeout, this, [10, callback])
  } as unknown as typeof originalSetTimeout
  t.after(() => {
    ClientRequest.prototype.setTimeout = originalSetTimeout
  })

  let cancels = 0
  installClientStub(
    t,
    writeHandler({
      page_get: () => basePage,
      file_get: () => null,
      blob_upload: () => ({
        pending_blob_id: "pending-timeout",
        presign_url: `http://127.0.0.1:${port}/stalled`
      }),
      blob_cancel: () => {
        cancels += 1
        return true
      }
    })
  )

  await expectFault(
    saveFileOne(
      call("files.save_one", [
        {
          site: "scp-wiki",
          page: basePage.slug,
          file: "stalled.txt",
          content: Buffer.from("stalled").toString("base64"),
          save_mode: "create"
        }
      ]),
      "192.0.2.28"
    ),
    -32603,
    `Blob upload timed out: connect=http://127.0.0.1:${port} signed_host=127.0.0.1:${port}`
  )
  assert.equal(cancels, 1)
})

test("posts.get maps forum posts and rejects invalid id lists", async (t) => {
  let deepwellResponse: SsrModuleExport = [
    {
      id: 1,
      fullname: "thread/post",
      reply_to: null,
      title: "Post",
      content: "body",
      html: "<p>body</p>",
      created_by: "user",
      created_at: "2026-01-01T00:00:00Z"
    },
    {
      id: 2,
      fullname: "thread/reply",
      reply_to: 1,
      title: "Reply",
      content: "reply",
      html: "<p>reply</p>",
      created_by: "other",
      created_at: "2026-01-02T00:00:00Z"
    }
  ]
  const calls = installClientStub(
    t,
    writeHandler({
      forum_post_get: () => deepwellResponse
    }),
    { credentials: false }
  )

  for (const invalidPosts of [undefined, "1", {}, [true], [1.5], [null], ["ok", false]]) {
    const params =
      invalidPosts === undefined
        ? { site: "scp-wiki" }
        : { site: "scp-wiki", posts: invalidPosts }
    await expectFault(
      getPosts(call("posts.get", [params])),
      -32602,
      "Argument posts should be a list of strings or integers"
    )
  }
  assert.equal(calls.length, 0)

  await expectFault(
    getPosts(
      call("posts.get", [
        {
          site: "scp-wiki",
          posts: Array.from({ length: 11 }, (_, i) => i)
        }
      ])
    ),
    -32602,
    "posts.get posts is limited to 10 entries"
  )
  assert.equal(calls.length, 0)

  const result = await getPosts(
    call("posts.get", [{ site: "scp-wiki", posts: ["1", 2] }])
  )
  assert.deepEqual(result, {
    "1": {
      id: 1,
      fullname: "thread/post",
      reply_to: null,
      title: "Post",
      content: "body",
      html: "<p>body</p>",
      created_by: "user",
      created_at: "2026-01-01T00:00:00Z"
    },
    "2": {
      id: 2,
      fullname: "thread/reply",
      reply_to: 1,
      title: "Reply",
      content: "reply",
      html: "<p>reply</p>",
      created_by: "other",
      created_at: "2026-01-02T00:00:00Z"
    }
  })
  const postGet = calls.find(({ method }) => method === "forum_post_get")
  assert.deepEqual(postGet?.params, { site_id: 17, posts: ["1", "2"] })

  deepwellResponse = [{}]
  await expectFault(
    getPosts(call("posts.get", [{ site: "scp-wiki", posts: [1] }])),
    -32603,
    "Malformed Deepwell response: forum_post_get"
  )
})

test("site lookup faults on missing and malformed sites", async (t) => {
  let siteResponse: SsrModuleExport = null
  const calls = installClientStub(
    t,
    writeHandler({
      site_get: () => siteResponse,
      forum_post_get: () => []
    }),
    { credentials: false }
  )

  await expectFault(
    getPosts(call("posts.get", [{ site: "scp-wiki", posts: [] }])),
    406,
    "Argument site invalid: site does not exist"
  )
  for (const malformed of [[], { site_id: "17" }, { site_id: 1.5 }, null]) {
    siteResponse = malformed
    if (malformed === null) {
      await expectFault(
        getPosts(call("posts.get", [{ site: "scp-wiki", posts: [] }])),
        406,
        "Argument site invalid: site does not exist"
      )
    } else {
      await expectFault(
        getPosts(call("posts.get", [{ site: "scp-wiki", posts: [] }])),
        -32603,
        "Malformed Deepwell response: site_get"
      )
    }
  }
  siteResponse = { site_id: 17 }
  assert.deepEqual(
    await getPosts(call("posts.get", [{ site: "scp-wiki", posts: [] }])),
    {}
  )
  assert.ok(calls.some(({ method }) => method === "site_get"))
})

test("decodeXmlRpcBase64 validates padding, whitespace, characters, and limits", () => {
  assert.equal(MAX_XML_RPC_FILE_BYTES, 50_000_000)
  assert.equal(decodeXmlRpcBase64("TWFu").toString("utf8"), "Man")
  assert.equal(decodeXmlRpcBase64("TWE=").toString("utf8"), "Ma")
  assert.equal(decodeXmlRpcBase64("TQ==").toString("utf8"), "M")
  assert.equal(decodeXmlRpcBase64(" SGVs\n\tbG8= ").toString("utf8"), "Hello")
  assert.deepEqual(decodeXmlRpcBase64("TWFu", 3), Buffer.from("Man"))
  assert.deepEqual(decodeXmlRpcBase64("TWFu", 4), Buffer.from("Man"))
  assert.equal(decodeXmlRpcBase64("").length, 0)

  for (const invalid of ["abc", "!!!!", "AA=A", "A==="]) {
    expectSyncFault(
      () => decodeXmlRpcBase64(invalid),
      -32602,
      "Argument content invalid: malformed base64"
    )
  }
  expectSyncFault(
    () => decodeXmlRpcBase64("TWFu", 2),
    413,
    "files.save_one content is too large",
    413
  )
})
