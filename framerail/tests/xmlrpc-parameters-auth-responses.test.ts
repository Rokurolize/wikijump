import { strict as assert } from "node:assert"
import { after, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const parameters = await import("../src/lib/server/xmlrpc/parameters.ts")
const responses = await import("../src/lib/server/xmlrpc/deepwell-responses.ts")
const authentication = await import("../src/lib/server/xmlrpc/authentication.ts")
const { XmlRpcFault } = await import("../src/lib/server/xmlrpc/protocol.ts")
after(() => hooks.deregister())

type Call = { methodName: string; params: unknown[] }

test("parameter count and users.get_me accept only the documented shapes", () => {
  parameters.expectParamCount({ methodName: "m", params: [] }, 0)
  parameters.expectParamCount({ methodName: "m", params: ["x"] }, 1)
  assert.throws(
    () => parameters.expectParamCount({ methodName: "m", params: [] }, 1),
    (error: unknown) =>
      error instanceof XmlRpcFault &&
      error.faultCode === -32602 &&
      error.faultString === "m expects 1 parameter"
  )
  assert.throws(
    () => parameters.expectParamCount({ methodName: "m", params: [] }, 2),
    (error: unknown) =>
      error instanceof XmlRpcFault && error.faultString === "m expects 2 parameters"
  )

  for (const call of [
    { methodName: "users.get_me", params: [] },
    { methodName: "users.get_me", params: [[]] },
    { methodName: "users.get_me", params: [{}] },
    { methodName: "users.get_me", params: [Object.create(null)] }
  ]) {
    parameters.expectUsersGetMeParams(call)
  }
  for (const params of [["unexpected"], [["unexpected"]], [{ key: "value" }], [null]]) {
    assert.throws(
      () => parameters.expectUsersGetMeParams({ methodName: "users.get_me", params }),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultCode === -32602 &&
        error.faultString ===
          "users.get_me expects no parameters or one empty struct/array parameter"
    )
  }
})

test("parameter accessors enforce XML-RPC types and preserve valid values", () => {
  const call: Call = {
    methodName: "m",
    params: ["text", { field: "value" }, ["a", 2], 0]
  }
  assert.equal(parameters.getStringParam(call as never, 0, "name"), "text")
  assert.deepEqual(parameters.getStructParam(call as never, 1, "options"), {
    field: "value"
  })
  assert.deepEqual(parameters.getArrayParam(call as never, 2, "items"), ["a", 2])

  for (const [fn, index, name, message] of [
    [parameters.getStringParam, 1, "name", "Expected string parameter: name"],
    [parameters.getStructParam, 0, "options", "Expected struct parameter: options"],
    [parameters.getArrayParam, 0, "items", "Expected array parameter: items"]
  ] as const) {
    assert.throws(
      () => fn(call as never, index, name),
      (error: unknown) => error instanceof XmlRpcFault && error.faultString === message
    )
  }

  assert.equal(parameters.getRequiredStructString({ key: "value" }, "key"), "value")
  for (const value of [undefined, null, "", 1, false]) {
    assert.throws(
      () => parameters.getRequiredStructString({ key: value } as never, "key"),
      (error: unknown) =>
        error instanceof XmlRpcFault && error.faultString === "Expected string field: key"
    )
  }

  assert.deepEqual(parameters.getRequiredStructStringArray({ key: [] }, "key"), [])
  assert.deepEqual(parameters.getRequiredStructStringArray({ key: ["a", "b"] }, "key"), [
    "a",
    "b"
  ])
  for (const value of [undefined, null, "a", ["a", 1]]) {
    assert.throws(
      () => parameters.getRequiredStructStringArray({ key: value } as never, "key"),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultString === "Expected string array field: key"
    )
  }
})

test("optional struct accessors distinguish absent values from invalid values", () => {
  for (const value of [undefined, null]) {
    assert.equal(
      parameters.getOptionalStructStringArray({ key: value } as never, "key"),
      null
    )
    assert.equal(parameters.getOptionalStructString({ key: value } as never, "key"), null)
    assert.equal(
      parameters.getOptionalStructBoolean({ key: value } as never, "key"),
      null
    )
    assert.equal(
      parameters.getOptionalStructStringOrInt({ key: value } as never, "key"),
      null
    )
  }
  assert.deepEqual(
    parameters.getOptionalStructStringArray({ key: ["one", "two"] }, "key"),
    ["one", "two"]
  )
  assert.equal(parameters.getOptionalStructString({ key: "value" }, "key"), "value")
  assert.equal(parameters.getOptionalStructBoolean({ key: true }, "key"), true)
  assert.equal(parameters.getOptionalStructBoolean({ key: false }, "key"), false)
  assert.equal(parameters.getOptionalStructStringOrInt({ key: "value" }, "key"), "value")
  assert.equal(parameters.getOptionalStructStringOrInt({ key: 42 }, "key"), "42")
  assert.equal(
    parameters.getOptionalStructStringOrInt({ key: -Number.MAX_SAFE_INTEGER }, "key"),
    String(-Number.MAX_SAFE_INTEGER)
  )

  for (const [fn, value, message] of [
    [
      parameters.getOptionalStructStringArray,
      ["ok", 1],
      "Expected string array field: key"
    ],
    [parameters.getOptionalStructString, 1, "Expected string field: key"],
    [parameters.getOptionalStructBoolean, "true", "Expected boolean field: key"],
    [
      parameters.getOptionalStructStringOrInt,
      1.5,
      "Expected string or integer field: key"
    ],
    [
      parameters.getOptionalStructStringOrInt,
      Number.MAX_SAFE_INTEGER + 1,
      "Expected string or integer field: key"
    ],
    [
      parameters.getOptionalStructStringOrInt,
      true,
      "Expected string or integer field: key"
    ]
  ] as const) {
    assert.throws(
      () => fn({ key: value } as never, "key"),
      (error: unknown) => error instanceof XmlRpcFault && error.faultString === message
    )
  }
})

test("isXmlRpcStruct recognizes records but excludes null and arrays", () => {
  assert.equal(parameters.isXmlRpcStruct({}), true)
  assert.equal(parameters.isXmlRpcStruct(Object.create(null)), true)
  assert.equal(parameters.isXmlRpcStruct(new Date()), true)
  assert.equal(parameters.isXmlRpcStruct(null), false)
  assert.equal(parameters.isXmlRpcStruct([]), false)
  assert.equal(parameters.isXmlRpcStruct("text"), false)
})

const validPage = {
  page_id: 11,
  revision_id: 12,
  page_created_at: "2026-01-01T00:00:00Z",
  page_updated_at: null,
  page_revision_count: 3,
  revision_created_at: "2026-01-02T00:00:00Z",
  revision_user_id: 13,
  title: "Title",
  slug: "title",
  tags: ["tag"],
  rating: 1.5
}

const validFile = {
  file_id: 21,
  file_created_at: "2026-01-01T00:00:00Z",
  file_updated_at: null,
  revision_id: 22,
  revision_created_at: "2026-01-02T00:00:00Z",
  revision_user_id: 23,
  name: "file.txt",
  mime: "text/plain",
  size: 4,
  revision_comments: "added"
}

const validPost = {
  id: 31,
  fullname: "thread/post",
  reply_to: null,
  title: "Post",
  content: "body",
  html: "<p>body</p>",
  created_by: "user",
  created_at: "2026-01-01T00:00:00Z"
}

test("Deepwell page validators cover summary, body, view, and lifecycle shapes", () => {
  assert.equal(responses.isDeepwellPage(validPage, false), true)
  assert.equal(
    responses.isDeepwellPage(
      {
        ...validPage,
        page_updated_at: "2026-01-03T00:00:00Z",
        wikitext: "wiki",
        compiled_body_html: null,
        compiled_body_styles: []
      },
      true
    ),
    true
  )
  for (const [field, value] of [
    ["revision_id", 1.5],
    ["page_created_at", 1],
    ["page_updated_at", 1],
    ["page_revision_count", 1.5],
    ["revision_created_at", 1],
    ["revision_user_id", 1.5],
    ["title", 1],
    ["slug", 1],
    ["tags", [1]],
    ["rating", Number.NaN],
    ["rating", Number.POSITIVE_INFINITY]
  ] as const) {
    assert.equal(responses.isDeepwellPage({ ...validPage, [field]: value }, false), false)
  }
  for (const body of [
    { wikitext: 1, compiled_body_html: null, compiled_body_styles: [] },
    { wikitext: null, compiled_body_html: 1, compiled_body_styles: [] },
    { wikitext: null, compiled_body_html: null, compiled_body_styles: [1] },
    { wikitext: null, compiled_body_html: null },
    { wikitext: null, compiled_body_html: null, compiled_body_styles: null }
  ]) {
    assert.equal(responses.isDeepwellPage({ ...validPage, ...body }, true), false)
  }
  assert.equal(responses.isDeepwellPage(null, false), false)

  assert.equal(responses.isDeepwellPageView({ type: "missing" }), true)
  assert.equal(
    responses.isDeepwellPageView({ type: "found", data: { page: { slug: "title" } } }),
    true
  )
  for (const value of [
    {},
    { type: 1 },
    { type: "found" },
    { type: "found", data: {} },
    { type: "found", data: { page: {} } },
    { type: "found", data: { page: { slug: 1 } } }
  ]) {
    assert.equal(responses.isDeepwellPageView(value), false)
  }

  assert.equal(
    responses.isDeepwellPageLifecycleIdentity({
      created_by: "Creator",
      updated_by: null
    }),
    true
  )
  assert.equal(
    responses.isDeepwellPageLifecycleIdentity({
      created_by: null,
      updated_by: "Updater"
    }),
    true
  )
  for (const value of [
    { created_by: " ", updated_by: null },
    { created_by: null, updated_by: "" },
    { created_by: 1, updated_by: null },
    { created_by: null, updated_by: false },
    null
  ]) {
    assert.equal(responses.isDeepwellPageLifecycleIdentity(value), false)
  }
})

test("Deepwell scalar and page mutation response expectations return values or faults", () => {
  assert.deepEqual(responses.expectDeepwellCategories([{ slug: "one" }], "categories"), [
    { slug: "one" }
  ])
  assert.deepEqual(responses.expectDeepwellStringArray(["one", "two"], "tags"), [
    "one",
    "two"
  ])
  for (const [fn, value, method] of [
    [responses.expectDeepwellCategories, [{ slug: "" }], "categories"],
    [responses.expectDeepwellCategories, [{ slug: 1 }], "categories"],
    [responses.expectDeepwellStringArray, ["ok", 1], "tags"],
    [responses.expectDeepwellStringArray, {}, "tags"]
  ] as const) {
    assert.throws(
      () => fn(value as never, method),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultCode === -32603 &&
        error.faultString === `Malformed Deepwell response: ${method}`
    )
  }

  assert.deepEqual(responses.expectDeepwellPageCreateOutput({ slug: "created" }), {
    slug: "created"
  })
  assert.deepEqual(responses.expectDeepwellPageMoveOutput({ new_slug: "moved" }), {
    new_slug: "moved"
  })
  for (const [fn, value, method] of [
    [responses.expectDeepwellPageCreateOutput, {}, "page_create"],
    [responses.expectDeepwellPageCreateOutput, { slug: "" }, "page_create"],
    [responses.expectDeepwellPageCreateOutput, { slug: 1 }, "page_create"],
    [responses.expectDeepwellPageMoveOutput, {}, "page_move"],
    [responses.expectDeepwellPageMoveOutput, { new_slug: "" }, "page_move"],
    [responses.expectDeepwellPageMoveOutput, { new_slug: 1 }, "page_move"]
  ] as const) {
    assert.throws(
      () => fn(value as never),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultString === `Malformed Deepwell response: ${method}`
    )
  }
})

test("Deepwell edit locks, uploads, files, and forum records validate recursively", () => {
  const grant = {
    lock_id: 1,
    lock_secret: "secret",
    base_revision_id: null,
    expires_at: "2026-01-01T00:00:00Z"
  }
  const conflict = {
    user_id: 2,
    mode: "page",
    section_index: 0,
    seconds_remaining: 3.5
  }
  assert.deepEqual(
    responses.expectDeepwellPageEditLockAcquireOutput({ grant, conflicts: [conflict] }),
    { grant, conflicts: [conflict] }
  )
  assert.deepEqual(
    responses.expectDeepwellPageEditLockAcquireOutput({ grant: null, conflicts: [] }),
    { grant: null, conflicts: [] }
  )
  for (const value of [
    { grant: { ...grant, lock_id: 1.5 }, conflicts: [] },
    { grant: { ...grant, lock_secret: "" }, conflicts: [] },
    { grant: { ...grant, base_revision_id: "1" }, conflicts: [] },
    { grant: { ...grant, expires_at: 1 }, conflicts: [] },
    { grant, conflicts: [{ ...conflict, section_index: "0" }] },
    { grant, conflicts: [{ ...conflict, seconds_remaining: Number.NaN }] },
    { grant, conflicts: {} },
    {}
  ]) {
    assert.throws(
      () => responses.expectDeepwellPageEditLockAcquireOutput(value),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultString === "Malformed Deepwell response: page_edit_lock_acquire"
    )
  }

  assert.equal(
    responses.isDeepwellBlobUpload({
      pending_blob_id: "pending",
      presign_url: "https://upload"
    }),
    true
  )
  for (const value of [
    {},
    { pending_blob_id: "", presign_url: "https://upload" },
    { pending_blob_id: 1, presign_url: "https://upload" },
    { pending_blob_id: "pending", presign_url: "" },
    { pending_blob_id: "pending", presign_url: 1 },
    null
  ]) {
    assert.equal(responses.isDeepwellBlobUpload(value), false)
  }

  assert.equal(responses.isDeepwellFile(validFile, false), true)
  for (const data of [undefined, null, "encoded", [0, 1, 255]]) {
    assert.equal(responses.isDeepwellFile({ ...validFile, data }, true), true)
  }
  for (const [field, value] of [
    ["file_id", 1.5],
    ["file_created_at", 1],
    ["file_updated_at", 1],
    ["revision_id", 1.5],
    ["revision_created_at", 1],
    ["revision_user_id", 1.5],
    ["name", 1],
    ["mime", 1],
    ["size", 1.5],
    ["revision_comments", 1]
  ] as const) {
    assert.equal(responses.isDeepwellFile({ ...validFile, [field]: value }, false), false)
  }
  for (const data of [[-1], [256], [1.5], ["1"], {}]) {
    assert.equal(responses.isDeepwellFile({ ...validFile, data }, true), false)
  }

  assert.equal(
    responses.isDeepwellForumPostSummary({
      comments: 1,
      commented_at: null,
      commented_by: "u"
    }),
    true
  )
  assert.equal(
    responses.isDeepwellDirectParentMetadata({ slug: "parent", title: "Parent" }),
    true
  )
  assert.equal(responses.isDeepwellForumPost(validPost), true)
  assert.equal(responses.isDeepwellForumPost({ ...validPost, reply_to: 4 }), true)
  for (const value of [
    { comments: 1.5, commented_at: null, commented_by: null },
    { comments: 1, commented_at: 1, commented_by: null },
    { comments: 1, commented_at: null, commented_by: 1 },
    { slug: 1, title: "Parent" },
    { slug: "parent", title: 1 },
    { ...validPost, id: 1.5 },
    { ...validPost, reply_to: "1" },
    { ...validPost, content: 1 },
    null
  ]) {
    assert.equal(
      "comments" in (value ?? {})
        ? responses.isDeepwellForumPostSummary(value)
        : "reply_to" in (value ?? {})
          ? responses.isDeepwellForumPost(value)
          : responses.isDeepwellDirectParentMetadata(value),
      false
    )
  }

  assert.deepEqual(
    responses.expectDeepwellFiles([{ ...validFile, data: "x" }], "files", true),
    [{ ...validFile, data: "x" }]
  )
  assert.deepEqual(responses.expectDeepwellForumPosts([validPost], "posts"), [validPost])
  for (const [fn, value, method, extra] of [
    [responses.expectDeepwellFiles, [{ ...validFile, file_id: 1.5 }], "files", true],
    [responses.expectDeepwellFiles, {}, "files", false],
    [responses.expectDeepwellForumPosts, [{ ...validPost, id: 1.5 }], "posts", undefined]
  ] as const) {
    assert.throws(
      () =>
        extra === undefined
          ? fn(value as never, method)
          : fn(value as never, method, extra),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultString === `Malformed Deepwell response: ${method}`
    )
  }
})

const restoreEnv = (name: string, value: string | undefined) => {
  if (value === undefined) delete process.env[name]
  else process.env[name] = value
}

const withRequestStub = (handler: (...args: unknown[]) => Promise<unknown>) => {
  const original = client.request.bind(client)
  client.request = handler as typeof client.request
  return () => {
    client.request = original
  }
}

test("write authentication rejects missing credentials and wraps login failures", async (t) => {
  const originalUsername = process.env.XML_RPC_WRITE_USERNAME
  const originalPassword = process.env.XML_RPC_WRITE_PASSWORD
  delete process.env.XML_RPC_WRITE_USERNAME
  delete process.env.XML_RPC_WRITE_PASSWORD
  t.after(() => {
    restoreEnv("XML_RPC_WRITE_USERNAME", originalUsername)
    restoreEnv("XML_RPC_WRITE_PASSWORD", originalPassword)
  })
  await assert.rejects(
    authentication.getXmlRpcWritePrincipal("192.0.2.1"),
    (error: unknown) =>
      error instanceof XmlRpcFault &&
      error.faultCode === 403 &&
      error.httpStatus === 403 &&
      error.faultString === "XML-RPC write actor authentication is not configured"
  )

  process.env.XML_RPC_WRITE_USERNAME = "writer"
  process.env.XML_RPC_WRITE_PASSWORD = "password"
  const restore = withRequestStub(async (method) => {
    assert.equal(method, "login")
    throw new Error("login unavailable")
  })
  t.after(restore)
  await assert.rejects(
    authentication.getXmlRpcWritePrincipal("192.0.2.1"),
    (error: unknown) =>
      error instanceof XmlRpcFault &&
      error.faultCode === 403 &&
      error.httpStatus === 403 &&
      error.faultString === "Invalid XML-RPC write actor authentication"
  )
})

test("write authentication validates login and session responses and creates write context", async (t) => {
  const originalUsername = process.env.XML_RPC_WRITE_USERNAME
  const originalPassword = process.env.XML_RPC_WRITE_PASSWORD
  process.env.XML_RPC_WRITE_USERNAME = "writer"
  process.env.XML_RPC_WRITE_PASSWORD = "password"
  t.after(() => {
    restoreEnv("XML_RPC_WRITE_USERNAME", originalUsername)
    restoreEnv("XML_RPC_WRITE_PASSWORD", originalPassword)
  })

  const calls: unknown[][] = []
  const restore = withRequestStub(async (...args) => {
    calls.push(args)
    if (args[0] === "login") return { session_token: "session" }
    if (args[0] === "session_get") return { user_id: 7 }
    throw new Error(`unexpected method ${String(args[0])}`)
  })
  t.after(restore)
  assert.deepEqual(await authentication.getXmlRpcWritePrincipal("192.0.2.2"), {
    sessionToken: "session",
    userId: 7
  })
  assert.deepEqual(calls[0], [
    "login",
    {
      name_or_email: "writer",
      password: "password",
      ip_address: "192.0.2.2",
      user_agent: "wikijump-xmlrpc-api/0.1"
    }
  ])
  assert.deepEqual(calls[1], ["session_get", ["session"], undefined])
  assert.deepEqual(await authentication.getXmlRpcWriteContext(7, "page", "192.0.2.2"), {
    sessionToken: "session",
    siteId: 7,
    page: "page",
    userId: 7,
    ipAddress: "192.0.2.2"
  })

  for (const login of [{}, { session_token: "" }, { session_token: 1 }]) {
    const malformedRestore = withRequestStub(async (method) => {
      assert.equal(method, "login")
      return login
    })
    await assert.rejects(
      authentication.getXmlRpcWritePrincipal("192.0.2.2"),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultCode === -32603 &&
        error.faultString === "Malformed Deepwell response: login"
    )
    malformedRestore()
  }
  for (const session of [{}, { user_id: 1.5 }, { user_id: "7" }]) {
    const malformedRestore = withRequestStub(async (method) => {
      if (method === "login") return { session_token: "session" }
      return session
    })
    await assert.rejects(
      authentication.getXmlRpcWritePrincipal("192.0.2.2"),
      (error: unknown) =>
        error instanceof XmlRpcFault &&
        error.faultCode === -32603 &&
        error.faultString === "XML-RPC login did not return a usable session"
    )
    malformedRestore()
  }
})

test("authenticated user uses the owner override or the write principal", async (t) => {
  const originalOwner = process.env.WIKIDOT_XMLRPC_OWNER_USERNAME
  const originalUsername = process.env.XML_RPC_WRITE_USERNAME
  const originalPassword = process.env.XML_RPC_WRITE_PASSWORD
  t.after(() => {
    restoreEnv("WIKIDOT_XMLRPC_OWNER_USERNAME", originalOwner)
    restoreEnv("XML_RPC_WRITE_USERNAME", originalUsername)
    restoreEnv("XML_RPC_WRITE_PASSWORD", originalPassword)
  })

  process.env.WIKIDOT_XMLRPC_OWNER_USERNAME = "owner"
  const ownerCalls: unknown[][] = []
  const restoreOwner = withRequestStub(async (...args) => {
    ownerCalls.push(args)
    return { user_id: 3, name: "Owner Name", slug: "owner-slug" }
  })
  t.after(restoreOwner)
  assert.deepEqual(await authentication.getAuthenticatedUser("192.0.2.3"), {
    name: "owner-slug",
    title: "Owner Name",
    id: 3
  })
  assert.deepEqual(ownerCalls, [["user_get", { user: "owner" }, undefined]])
  restoreOwner()

  delete process.env.WIKIDOT_XMLRPC_OWNER_USERNAME
  process.env.XML_RPC_WRITE_USERNAME = "writer"
  process.env.XML_RPC_WRITE_PASSWORD = "password"
  const principalCalls: unknown[][] = []
  const restorePrincipal = withRequestStub(async (...args) => {
    principalCalls.push(args)
    if (args[0] === "login") return { session_token: "session" }
    if (args[0] === "session_get") return { user_id: 8 }
    return { user_id: 8, name: "Write Name", slug: "write-slug" }
  })
  t.after(restorePrincipal)
  assert.deepEqual(await authentication.getAuthenticatedUser("192.0.2.4"), {
    name: "write-slug",
    title: "Write Name",
    id: 8
  })
  assert.deepEqual(principalCalls, [
    [
      "login",
      {
        name_or_email: "writer",
        password: "password",
        ip_address: "192.0.2.4",
        user_agent: "wikijump-xmlrpc-api/0.1"
      }
    ],
    ["session_get", ["session"], undefined],
    ["user_get", { user: 8 }, { sessionToken: "session" }]
  ])
  restorePrincipal()

  const malformedRestore = withRequestStub(async (method) => {
    if (method === "login") return { session_token: "session" }
    if (method === "session_get") return { user_id: 8 }
    return { user_id: 8, name: "", slug: 1 }
  })
  t.after(malformedRestore)
  await assert.rejects(
    authentication.getAuthenticatedUser("192.0.2.5"),
    (error: unknown) =>
      error instanceof XmlRpcFault &&
      error.faultCode === -32603 &&
      error.faultString === "Malformed Deepwell response: user_get"
  )
})
