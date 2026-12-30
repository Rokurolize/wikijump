import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import { strict as assert } from "node:assert"
import { after, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const { getPageOne, getPagesMeta, savePageOne } =
  await import("../src/lib/server/xmlrpc/resource-methods.ts")
const { serializeMethodResponse } = await import("../src/lib/server/xmlrpc/protocol.ts")
after(() => hooks.deregister())

const page = {
  page_id: 3000173,
  revision_id: 9000173,
  page_created_at: "2008-07-26T00:00:00Z",
  page_updated_at: null,
  page_revision_count: 3,
  revision_created_at: "2008-07-26T00:00:00Z",
  revision_user_id: 456,
  title: "SCP-173",
  slug: "scp-173",
  tags: ["scp", "euclid"],
  rating: 173
}

test("pages.get_meta publishes authoritative display names only after view authorization", async (t) => {
  const originalRequest = client.request.bind(client)
  const originalUsername = process.env.XML_RPC_WRITE_USERNAME
  const originalPassword = process.env.XML_RPC_WRITE_PASSWORD
  process.env.XML_RPC_WRITE_USERNAME = "xmlrpc-lifecycle-user"
  process.env.XML_RPC_WRITE_PASSWORD = "xmlrpc-lifecycle-password"
  t.after(() => {
    client.request = originalRequest
    restoreEnvironment("XML_RPC_WRITE_USERNAME", originalUsername)
    restoreEnvironment("XML_RPC_WRITE_PASSWORD", originalPassword)
  })

  const calls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_get") return page
    if (method === "page_view") {
      return { type: "found", data: { page: { slug: page.slug } } }
    }
    if (method === "page_lifecycle_identity") {
      return { created_by: "Snapshot Creator", updated_by: "Native Updater" }
    }
    if (method === "parent_get_direct_metadata") return null
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await getPagesMeta(
    {
      methodName: "pages.get_meta",
      params: [{ site: "scp-wiki", pages: [page.slug] }]
    },
    "192.0.2.73"
  )

  const entry = result[page.slug] as Record<string, unknown>
  assert.equal(entry.created_by, "Snapshot Creator")
  assert.equal(entry.updated_by, "Native Updater")
  assert.notEqual(entry.created_by, page.slug)
  const xml = serializeMethodResponse(result)
  assert.doesNotMatch(
    xml,
    /<name>(?:created_by|updated_by)<\/name><value><string>\d+<\/string>/u
  )
  assert.ok(
    calls.findIndex(({ method }) => method === "page_view") <
      calls.findIndex(({ method }) => method === "page_lifecycle_identity")
  )
})

test("pages.get_meta faults the whole call when a required display name is unavailable", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const secondPage = { ...page, page_id: 3000174, slug: "scp-174" }
  client.request = async (method, params) => {
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_get") {
      return params.page === secondPage.slug ? secondPage : page
    }
    if (method === "page_view") {
      return { type: "found", data: { page: { slug: params.route.slug } } }
    }
    if (method === "page_lifecycle_identity") {
      return params.page === secondPage.slug
        ? { created_by: null, updated_by: "Native Updater" }
        : { created_by: "Snapshot Creator", updated_by: "Native Updater" }
    }
    if (method === "parent_get_direct_metadata") return null
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    getPagesMeta(
      {
        methodName: "pages.get_meta",
        params: [{ site: "scp-wiki", pages: [page.slug, secondPage.slug] }]
      },
      "192.0.2.74"
    ),
    (error: SsrModuleExport) =>
      error.faultCode === -32603 &&
      error.faultString === "Page lifecycle identity unavailable"
  )
})

test("page lifecycle lookup is not attempted when view authorization fails", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const calls: JSONRPCParams[] = []
  client.request = async (method) => {
    calls.push(method)
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_get") return page
    if (method === "page_view") return { type: "missing" }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await getPagesMeta(
    {
      methodName: "pages.get_meta",
      params: [{ site: "scp-wiki", pages: [page.slug] }]
    },
    "192.0.2.78"
  )
  assert.deepEqual(result, {})
  assert.equal(calls.includes("page_lifecycle_identity"), false)
})

test("pages.get_meta resolves the bounded page batch concurrently", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const pages = Array.from({ length: 10 }, (_, index) => ({
    ...page,
    page_id: page.page_id! + index,
    slug: `scp-${173 + index}`
  }))
  let pageGets = 0
  let inFlight = 0
  let maxInFlight = 0
  let releasePageGets!: () => void
  const pageGetBarrier = new Promise<void>((resolve) => {
    releasePageGets = resolve
  })
  client.request = async (method, params) => {
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_get") {
      inFlight++
      maxInFlight = Math.max(maxInFlight, inFlight)
      pageGets++
      if (pageGets === 2) releasePageGets()
      if (pageGets <= 2) await pageGetBarrier
      inFlight--
      if (params.page === pages[4].slug) return null
      return pages.find((candidate) => candidate.slug === params.page) ?? null
    }
    if (method === "page_view") {
      return params.route.slug === pages[3].slug
        ? { type: "missing" }
        : { type: "found", data: { page: { slug: params.route.slug } } }
    }
    if (method === "page_lifecycle_identity") {
      return { created_by: "Snapshot Creator", updated_by: "Native Updater" }
    }
    if (method === "parent_get_direct_metadata") {
      return params.page === pages[0].slug
        ? { slug: "scp-series", title: "SCP Series" }
        : null
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await getPagesMeta(
    {
      methodName: "pages.get_meta",
      params: [{ site: "scp-wiki", pages: pages.map(({ slug }) => slug) }]
    },
    "192.0.2.79"
  )
  assert.equal(Object.keys(result).length, 8)
  const firstResult = result[pages[0].slug] as Record<string, unknown>
  assert.equal(firstResult.created_by, "Snapshot Creator")
  assert.equal(firstResult.parent_fullname, "scp-series")
  assert.equal(result[pages[3].slug], undefined)
  assert.ok(maxInFlight > 1)
})

test("pages.get_one serializes display names instead of lifecycle user IDs", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  client.request = async (method, params) => {
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_get") {
      return params.details.wikitext
        ? {
            ...page,
            wikitext: "**Item #:** SCP-173",
            compiled_body_html: "<p><strong>Item #:</strong> SCP-173</p>",
            compiled_body_styles: []
          }
        : page
    }
    if (method === "page_view") {
      return { type: "found", data: { page: { slug: page.slug } } }
    }
    if (method === "page_lifecycle_identity") {
      return { created_by: "Snapshot Creator", updated_by: "Native Updater" }
    }
    if (method === "parent_get_direct_metadata") return null
    if (method === "forum_post_page_summary") {
      return { comments: 0, commented_at: null, commented_by: null }
    }
    if (method === "page_select") return []
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await getPageOne(
    {
      methodName: "pages.get_one",
      params: [{ site: "scp-wiki", page: page.slug }]
    },
    "192.0.2.75"
  )
  assert.equal(result.created_by, "Snapshot Creator")
  assert.equal(result.updated_by, "Native Updater")
  assert.doesNotMatch(
    serializeMethodResponse(result),
    /<name>(?:created_by|updated_by)<\/name><value><string>\d+<\/string>/u
  )
})

test("pages.save_one performs no write when lifecycle identity preflight is unavailable", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push(method)
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "page_get") {
      return params.details.wikitext
        ? {
            ...page,
            wikitext: "old body",
            compiled_body_html: "<p>old body</p>",
            compiled_body_styles: []
          }
        : page
    }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_edit_permission") return { can_edit: true }
    if (method === "page_view") {
      return { type: "found", data: { page: { slug: page.slug } } }
    }
    if (method === "page_lifecycle_identity") {
      return { created_by: "Snapshot Creator", updated_by: null }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    savePageOne(
      {
        methodName: "pages.save_one",
        params: [
          {
            site: "scp-wiki",
            page: page.slug,
            content: "unsafe retry proof",
            save_mode: "update"
          }
        ]
      },
      "192.0.2.76"
    ),
    (error: SsrModuleExport) =>
      error.faultCode === -32603 &&
      error.faultString === "Page lifecycle identity unavailable"
  )
  assert.equal(calls.includes("page_create"), false)
  assert.equal(calls.includes("page_edit"), false)
  assert.equal(calls.includes("parent_update"), false)
  assert.equal(calls.includes("page_move"), false)
  assert.ok(calls.indexOf("page_view") < calls.indexOf("page_lifecycle_identity"))
})

test("pages.save_one denies a view-only actor before lifecycle identity lookup", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const calls: JSONRPCParams[] = []
  client.request = async (method) => {
    calls.push(method)
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "page_get") {
      return {
        ...page,
        wikitext: "old body",
        compiled_body_html: "<p>old body</p>",
        compiled_body_styles: []
      }
    }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_edit_permission") return { can_edit: false }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    savePageOne(
      {
        methodName: "pages.save_one",
        params: [
          {
            site: "scp-wiki",
            page: page.slug,
            content: "must not be written",
            save_mode: "update"
          }
        ]
      },
      "192.0.2.80"
    ),
    (error: SsrModuleExport) =>
      error.faultCode === 403 &&
      error.faultString === "XML-RPC user is not allowed to edit this page"
  )
  assert.equal(calls.includes("page_view"), false)
  assert.equal(calls.includes("page_lifecycle_identity"), false)
  assert.equal(calls.includes("page_edit"), false)
})

test("pages.save_one preflights a new page actor before page creation", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const calls: JSONRPCParams[] = []
  client.request = async (method) => {
    calls.push(method)
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "page_get") return null
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "user_get") return null
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  await assert.rejects(
    savePageOne(
      {
        methodName: "pages.save_one",
        params: [
          {
            site: "scp-wiki",
            page: "new-page-with-unavailable-actor",
            content: "must not be written",
            save_mode: "create"
          }
        ]
      },
      "192.0.2.79"
    ),
    (error: SsrModuleExport) =>
      error.faultCode === -32603 &&
      error.faultString === "Page lifecycle identity unavailable"
  )
  assert.equal(calls.includes("page_create"), false)
  assert.ok(calls.indexOf("user_get") > calls.indexOf("session_get"))
})

test("pages.save_one reuses preflight names after mutation", async (t) => {
  installWriteCredentials(t)
  const originalRequest = client.request.bind(client)
  t.after(() => {
    client.request = originalRequest
  })

  const calls: JSONRPCParams[] = []
  client.request = async (method, params) => {
    calls.push(method)
    if (method === "site_get") return { site_id: 6000005 }
    if (method === "page_get") {
      return params.details.wikitext
        ? {
            ...page,
            wikitext: "updated body",
            compiled_body_html: "<p>updated body</p>",
            compiled_body_styles: []
          }
        : page
    }
    if (method === "login") return { session_token: "fixture-session-token" }
    if (method === "session_get") return { user_id: 123 }
    if (method === "page_edit_permission") return { can_edit: true }
    if (method === "page_view") {
      return { type: "found", data: { page: { slug: page.slug } } }
    }
    if (method === "page_lifecycle_identity") {
      return { created_by: "Snapshot Creator", updated_by: "Prior Updater" }
    }
    if (method === "user_get") {
      return { user_id: 123, name: "Actor Display", slug: "actor-account" }
    }
    if (method === "page_edit_lock_acquire") {
      return {
        grant: {
          lock_id: 7001,
          "lock_secret": "lifecycle-fixture-secret",
          base_revision_id: page.revision_id,
          expires_at: "2999-01-01T00:00:00Z"
        },
        conflicts: []
      }
    }
    if (method === "page_edit_lock_release") return true
    if (method === "page_edit") return { revision_id: 9000174 }
    if (method === "parent_get_direct_metadata") return null
    if (method === "forum_post_page_summary") {
      return { comments: 0, commented_at: null, commented_by: null }
    }
    if (method === "page_select") return []
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const result = await savePageOne(
    {
      methodName: "pages.save_one",
      params: [
        {
          site: "scp-wiki",
          page: page.slug,
          content: "updated body",
          save_mode: "update"
        }
      ]
    },
    "192.0.2.77"
  )
  assert.equal(result.created_by, "Snapshot Creator")
  assert.equal(result.updated_by, "Actor Display")
  assert.notEqual(result.updated_by, "actor-account")
  assert.equal(calls.filter((method) => method === "page_lifecycle_identity").length, 1)
  assert.ok(calls.indexOf("page_lifecycle_identity") < calls.indexOf("page_edit"))
  assert.ok(calls.indexOf("user_get") < calls.indexOf("page_edit"))
  assert.ok(calls.indexOf("page_edit_lock_acquire") < calls.indexOf("page_edit"))
  assert.ok(calls.indexOf("page_edit") < calls.indexOf("page_edit_lock_release"))
  assert.doesNotMatch(
    serializeMethodResponse(result),
    /<name>(?:created_by|updated_by)<\/name><value><string>\d+<\/string>/u
  )
})

const installWriteCredentials = (t: SsrModuleExport) => {
  const originalUsername = process.env.XML_RPC_WRITE_USERNAME
  const originalPassword = process.env.XML_RPC_WRITE_PASSWORD
  process.env.XML_RPC_WRITE_USERNAME = "xmlrpc-lifecycle-user"
  process.env.XML_RPC_WRITE_PASSWORD = "xmlrpc-lifecycle-password"
  t.after(() => {
    restoreEnvironment("XML_RPC_WRITE_USERNAME", originalUsername)
    restoreEnvironment("XML_RPC_WRITE_PASSWORD", originalPassword)
  })
}

const restoreEnvironment = (name: SsrModuleExport, value: SsrModuleExport) => {
  if (value === undefined) delete process.env[name]
  else process.env[name] = value
}
