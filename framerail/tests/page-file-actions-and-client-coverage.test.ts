import assert from "node:assert/strict"
import { after, afterEach, before, beforeEach, describe, test } from "node:test"

import { DEEPWELL_PERMISSION_DENIED } from "../src/lib/server/deepwell/public-error.ts"
import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

const SITE_ID = 17
const PAGE_ID = 23
const FILE_ID = 5
const LAST_REVISION_ID = 8
const USER_ID = 29
const CLIENT_IP = "192.0.2.14"
const CLIENT_CONTEXT = { siteId: SITE_ID, page: "main" }
const REQUEST_CONTEXT = { siteId: SITE_ID, page: "main" }

const STUB_SOURCE = `
export class TestSvelteComponent {}
export const formState = { form: { valid: false, data: {} }, calls: [] }
export const fail = (status, data) => ({ status, data })
export const withFiles = (value) => value
export const superValidate = async (request, adapter) => {
  formState.calls.push({ request, adapter })
  return formState.form
}
export const valibot = (schema) => ({ adapter: "valibot", schema })
`
const STUB_URL = `data:text/javascript;base64,${Buffer.from(STUB_SOURCE).toString("base64")}`

interface StubForm {
  valid: boolean
  data: Record<string, unknown>
}

interface StubState {
  formState: {
    form: StubForm
    calls: { request: Request; adapter: { adapter: string; schema: unknown } }[]
  }
}

interface PaginatedFiles<T> {
  files: T[]
  total: number
  page: number
  perPage: number
  totalPages: number
}

interface FileActionsModule {
  fileHistoryOffset: (
    offset: number | null | undefined,
    page: number | null | undefined,
    perPage: number | null | undefined
  ) => number
  paginateFileList: <T>(
    files: readonly T[] | null | undefined,
    page: number | null | undefined,
    perPage: number | null | undefined
  ) => PaginatedFiles<T>
  pageFileListAction: (event: unknown) => Promise<unknown>
  pageFileUploadAction: (event: unknown) => Promise<unknown>
  pageFileDeleteAction: (event: unknown) => Promise<unknown>
  pageFileEditAction: (event: unknown) => Promise<unknown>
  pageFileMoveAction: (event: unknown) => Promise<unknown>
  pageFileRestoreAction: (event: unknown) => Promise<unknown>
  pageFileHistoryAction: (event: unknown) => Promise<unknown>
  pageFileRollbackAction: (event: unknown) => Promise<unknown>
  pageFileSetDescriptionAction: (event: unknown) => Promise<unknown>
}

interface PageFileModule {
  pageFileList: (
    siteId: number,
    pageId: number,
    deleted: boolean | undefined,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileCreate: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileDelete: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileEdit: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileMove: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileRestore: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileHistory: (
    siteId: number,
    pageId: number | undefined,
    fileId: number,
    revisionNumber: number | undefined,
    limit: number | undefined,
    offset: number | undefined,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileRevisionHistory: (
    siteId: number,
    pageId: number,
    limit: number,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileRollback: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
  pageFileSetDescription: (
    input: Record<string, unknown>,
    requestContext: Record<string, unknown>
  ) => Promise<unknown>
}

interface ClientCall {
  method: string
  params: unknown
  context: unknown
}

type ClientHandler = (method: string, params: unknown, context: unknown) => unknown

interface MockClient {
  request: (method: string, params: unknown, context: unknown) => Promise<unknown>
}

interface FailureResult {
  status: number
  data: Record<string, unknown>
}

const failureOf = (result: unknown): FailureResult => {
  assert.ok(result !== null && typeof result === "object" && "status" in result)
  return result as FailureResult
}

const paramsOf = (call: ClientCall | undefined): Record<string, unknown> => {
  assert.ok(call)
  return call.params as Record<string, unknown>
}

const uploadResultOf = (result: unknown) => {
  assert.ok(result !== null && typeof result === "object")
  const value = result as {
    form?: StubForm
    res?: Record<string, unknown>
    results?: Record<string, unknown>[]
  }
  return value
}

const formResultOf = (result: unknown) => {
  assert.ok(result !== null && typeof result === "object")
  return result as {
    form?: StubForm
    res?: Record<string, unknown>
  }
}

const resolveFetchUrl = (input: string | URL | Request): string => {
  if (typeof input === "string") return input
  if (input instanceof URL) return input.href
  return input.url
}

const jsonEvent = (
  action: string,
  body: unknown,
  options: { sessionToken?: string; context?: Record<string, unknown> } = {}
) => {
  const sessionToken = options.sessionToken
  return {
    request: new Request(`https://wikijump.test/main?/${action}`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "X-Wikijump-Site-Id": String(SITE_ID),
        "X-Wikijump-Site-Slug": "test"
      },
      body: typeof body === "string" ? body : JSON.stringify(body)
    }),
    locals: {
      requestContext: options.context ?? {
        ...CLIENT_CONTEXT,
        ...(sessionToken ? { sessionToken } : {})
      }
    },
    params: { slug: "main" },
    getClientAddress: () => CLIENT_IP
  }
}

const formEvent = (
  action: string,
  options: { sessionToken?: string; context?: Record<string, unknown> } = {}
) => {
  const sessionToken = options.sessionToken
  return {
    request: new Request(`https://wikijump.test/main?/${action}`, {
      method: "POST",
      headers: {
        "X-Wikijump-Site-Id": String(SITE_ID),
        "X-Wikijump-Site-Slug": "test"
      }
    }),
    locals: {
      requestContext: options.context ?? {
        ...CLIENT_CONTEXT,
        ...(sessionToken ? { sessionToken } : {})
      }
    },
    params: { slug: "main" },
    getClientAddress: () => CLIENT_IP
  }
}

describe("page file actions and client coverage", () => {
  let hooks: ReturnType<typeof registerPageActionModuleHooks>
  let actions: FileActionsModule
  let pageFiles: PageFileModule
  let client: MockClient
  let stubState: StubState
  let originalClientRequest: MockClient["request"]
  let originalFetch: typeof globalThis.fetch

  before(async () => {
    hooks = registerPageActionModuleHooks(STUB_URL)
    stubState = (await import(STUB_URL)) as unknown as StubState
    const actionsModuleUrl = new URL(
      "../src/lib/server/load/page/page-file-actions.ts?page-file-actions-and-client-coverage",
      import.meta.url
    ).href
    actions = (await import(actionsModuleUrl)) as unknown as FileActionsModule
    pageFiles =
      (await import("../src/lib/server/deepwell/page-file.ts")) as unknown as PageFileModule
    const deepwell = (await import("../src/lib/server/deepwell/index.ts")) as unknown as {
      client: MockClient
    }
    client = deepwell.client
  })

  beforeEach(() => {
    originalClientRequest = client.request
    originalFetch = globalThis.fetch
    if (stubState) {
      stubState.formState.form = { valid: false, data: {} }
      stubState.formState.calls.length = 0
    }
  })

  afterEach(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    if (originalFetch) globalThis.fetch = originalFetch
  })

  after(() => {
    hooks?.deregister()
  })

  const setForm = (valid: boolean, data: Record<string, unknown> = {}) => {
    const form = { valid, data }
    stubState.formState.form = form
    return form
  }

  const installClient = (handler: ClientHandler) => {
    const calls: ClientCall[] = []
    client.request = async (method: string, params: unknown, context: unknown) => {
      calls.push({ method, params, context })
      return handler(method, params, context)
    }
    return calls
  }

  const installFetch = (status = 200) => {
    const puts: { url: string; init?: RequestInit }[] = []
    globalThis.fetch = async (input: string | URL | Request, init?: RequestInit) => {
      puts.push({ url: resolveFetchUrl(input), init })
      return new Response(null, { status })
    }
    return puts
  }

  const mutationCalls = (calls: ClientCall[], method: string) =>
    calls.filter((call) => call.method === method)

  describe("file pagination helpers", () => {
    test("fileHistoryOffset handles explicit offsets and nullish pagination inputs", () => {
      assert.equal(actions.fileHistoryOffset(undefined, undefined, undefined), 0)
      assert.equal(actions.fileHistoryOffset(null, null, null), 0)
      assert.equal(actions.fileHistoryOffset(null, 2, 5), 5)
      assert.equal(actions.fileHistoryOffset(undefined, undefined, 5), 0)
      assert.equal(actions.fileHistoryOffset(undefined, null, 5), 0)
      assert.equal(actions.fileHistoryOffset(undefined, 2, null), 20)
      assert.equal(actions.fileHistoryOffset(undefined, 3, 10), 20)
      assert.equal(actions.fileHistoryOffset(undefined, 2.9, 2.9), 2)
      assert.equal(actions.fileHistoryOffset(undefined, 0, 0), 0)
      assert.equal(actions.fileHistoryOffset(undefined, 2, 0), 20)
      assert.equal(actions.fileHistoryOffset(undefined, 2, -5), 1)
      assert.equal(actions.fileHistoryOffset(undefined, -3, 5), 0)
      assert.equal(actions.fileHistoryOffset(undefined, 2.7, undefined), 20)
      assert.equal(actions.fileHistoryOffset(2.9, 5, 5), 2)
      assert.equal(actions.fileHistoryOffset(-7, undefined, undefined), 0)
      assert.equal(actions.fileHistoryOffset(0, 3, 10), 0)
    })

    test("paginateFileList handles nullish lists, invalid paging, and clamping", () => {
      assert.deepEqual(actions.paginateFileList(null, undefined, undefined), {
        files: [],
        total: 0,
        page: 1,
        perPage: 10,
        totalPages: 1
      })
      assert.deepEqual(actions.paginateFileList(undefined, null, null), {
        files: [],
        total: 0,
        page: 1,
        perPage: 10,
        totalPages: 1
      })
      assert.deepEqual(actions.paginateFileList([], 0, 0), {
        files: [],
        total: 0,
        page: 1,
        perPage: 10,
        totalPages: 1
      })
      assert.deepEqual(actions.paginateFileList(["a", "b", "c"], null, 2), {
        files: ["a", "b"],
        total: 3,
        page: 1,
        perPage: 2,
        totalPages: 2
      })
      assert.deepEqual(actions.paginateFileList(["a", "b", "c", "d", "e"], 2.7, 2.9), {
        files: ["c", "d"],
        total: 5,
        page: 2,
        perPage: 2,
        totalPages: 3
      })
      assert.deepEqual(actions.paginateFileList(["a", "b", "c", "d", "e"], 99, 2), {
        files: ["e"],
        total: 5,
        page: 3,
        perPage: 2,
        totalPages: 3
      })
      assert.deepEqual(actions.paginateFileList(["a", "b", "c", "d", "e"], -3, -5), {
        files: ["a"],
        total: 5,
        page: 1,
        perPage: 1,
        totalPages: 5
      })
    })
  })

  describe("page file listing and history actions", () => {
    test("pageFileListAction returns unpaged and paged responses", async () => {
      const rows = [
        { file_id: 1, name: "a.txt" },
        { file_id: 2, name: "b.txt" },
        { file_id: 3, name: "c.txt" }
      ]
      const calls = installClient((method) => {
        if (method === "page_get_files") return rows
        throw new Error(`Unexpected Deepwell method ${method}`)
      })

      const unpaged = await actions.pageFileListAction(
        jsonEvent("fileList", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          deleted: false
        })
      )
      assert.deepEqual(unpaged, { res: rows })
      assert.equal(calls[0].method, "page_get_files")
      assert.deepEqual(calls[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        deleted: false
      })
      assert.deepEqual(calls[0].context, CLIENT_CONTEXT)

      const pagedBoth = await actions.pageFileListAction(
        jsonEvent("fileList", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          deleted: true,
          page: 2,
          perPage: 2
        })
      )
      assert.deepEqual(pagedBoth, {
        res: [rows[2]],
        total: 3,
        page: 2,
        perPage: 2,
        totalPages: 2
      })
      assert.equal(paramsOf(calls[1]).deleted, true)

      const pagedPageOnly = await actions.pageFileListAction(
        jsonEvent("fileList", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          page: 1
        })
      )
      assert.deepEqual(pagedPageOnly, {
        res: rows,
        total: 3,
        page: 1,
        perPage: 10,
        totalPages: 1
      })

      const pagedPerPageOnly = await actions.pageFileListAction(
        jsonEvent("fileList", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          perPage: 2
        })
      )
      assert.deepEqual(pagedPerPageOnly, {
        res: rows.slice(0, 2),
        total: 3,
        page: 1,
        perPage: 2,
        totalPages: 2
      })
    })

    test("pageFileListAction maps invalid JSON to a 400 action failure", async () => {
      const calls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })
      const result = await actions.pageFileListAction(jsonEvent("fileList", "{"))
      const failure = failureOf(result)
      assert.equal(failure.status, 400)
      assert.equal(failure.data.message, "Invalid JSON request body.")
      assert.deepEqual(calls, [])
    })

    test("pageFileHistoryAction forwards revision defaults, explicit paging, and errors", async () => {
      const revisions = [{ revision_id: 11, revision_number: 4 }]
      const calls = installClient((method) => {
        if (method === "file_revision_range") return revisions
        throw new Error(`Unexpected Deepwell method ${method}`)
      })

      const defaults = await actions.pageFileHistoryAction(
        jsonEvent("fileHistory", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          fileId: FILE_ID
        })
      )
      assert.deepEqual(defaults, { res: revisions })
      assert.deepEqual(calls[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        file_id: FILE_ID,
        revision_number: -1,
        revision_direction: "before",
        limit: 20,
        offset: 0
      })

      const explicit = await actions.pageFileHistoryAction(
        jsonEvent("fileHistory", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          fileId: FILE_ID,
          revisionNumber: 4,
          limit: 5,
          page: 3,
          perPage: 2
        })
      )
      assert.deepEqual(explicit, { res: revisions })
      assert.deepEqual(calls[1].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        file_id: FILE_ID,
        revision_number: 4,
        revision_direction: "before",
        limit: 5,
        offset: 4
      })

      const invalid = await actions.pageFileHistoryAction(
        jsonEvent("fileHistory", "not json")
      )
      const failure = failureOf(invalid)
      assert.equal(failure.status, 400)
      assert.equal(failure.data.message, "Invalid JSON request body.")
    })
  })

  describe("page file delete, rollback, and description actions", () => {
    test("pageFileDeleteAction defaults missing comments and rejects missing sessions", async () => {
      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "file_delete") return { file_id: FILE_ID }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const body = {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        lastRevisionId: LAST_REVISION_ID,
        fileId: FILE_ID
      }

      const defaulted = await actions.pageFileDeleteAction(
        jsonEvent("fileDelete", body, { sessionToken: "file-session" })
      )
      assert.deepEqual(defaulted, { res: { file_id: FILE_ID } })
      const defaultMutation = mutationCalls(calls, "file_delete")[0]
      assert.deepEqual(defaultMutation.params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        revision_comments: ""
      })
      assert.deepEqual(defaultMutation.context, {
        ...CLIENT_CONTEXT,
        sessionToken: "file-session"
      })

      const withComments = await actions.pageFileDeleteAction(
        jsonEvent(
          "fileDelete",
          { ...body, comments: "cleanup" },
          { sessionToken: "file-session" }
        )
      )
      assert.deepEqual(withComments, { res: { file_id: FILE_ID } })
      assert.equal(
        paramsOf(mutationCalls(calls, "file_delete")[1]).revision_comments,
        "cleanup"
      )

      const unauthenticated = await actions.pageFileDeleteAction(
        jsonEvent("fileDelete", body)
      )
      const failure = failureOf(unauthenticated)
      assert.equal(failure.status, 401)
      assert.equal(failure.data.message, "Authentication required.")
    })

    test("pageFileRollbackAction sends the mutation and maps anonymous failures", async () => {
      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "file_rollback") return { file_id: FILE_ID, revision_id: 12 }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const body = {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        fileId: FILE_ID,
        revisionNumber: 6,
        lastRevisionId: LAST_REVISION_ID,
        comments: "rollback"
      }
      const result = await actions.pageFileRollbackAction(
        jsonEvent("fileRollback", body, { sessionToken: "rollback-session" })
      )
      assert.deepEqual(result, { res: { file_id: FILE_ID, revision_id: 12 } })
      const mutation = mutationCalls(calls, "file_rollback")[0]
      assert.deepEqual(mutation.params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        revision_number: 6,
        revision_comments: "rollback",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })

      const anonymous = await actions.pageFileRollbackAction(
        jsonEvent("fileRollback", body)
      )
      const failure = failureOf(anonymous)
      assert.equal(failure.status, 401)
      assert.equal(failure.data.message, "Authentication required.")
    })

    test("pageFileSetDescriptionAction forwards descriptions and rejects missing sessions", async () => {
      const calls = installClient((method, params) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "file_set_description") {
          const payload = params as { description: string | null }
          return { file_id: FILE_ID, description: payload.description }
        }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })

      const updated = await actions.pageFileSetDescriptionAction(
        jsonEvent(
          "fileSetDescription",
          {
            siteId: SITE_ID,
            pageId: PAGE_ID,
            fileId: FILE_ID,
            description: "Attribution"
          },
          { sessionToken: "desc-session" }
        )
      )
      assert.deepEqual(updated, {
        res: { file_id: FILE_ID, description: "Attribution" }
      })
      assert.deepEqual(mutationCalls(calls, "file_set_description")[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        description: "Attribution",
        ip_address: CLIENT_IP
      })

      const cleared = await actions.pageFileSetDescriptionAction(
        jsonEvent(
          "fileSetDescription",
          {
            siteId: SITE_ID,
            pageId: PAGE_ID,
            fileId: FILE_ID,
            description: null
          },
          { sessionToken: "desc-session" }
        )
      )
      assert.deepEqual(cleared, {
        res: { file_id: FILE_ID, description: null }
      })

      const anonymous = await actions.pageFileSetDescriptionAction(
        jsonEvent("fileSetDescription", {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          fileId: FILE_ID,
          description: "Denied"
        })
      )
      const failure = failureOf(anonymous)
      assert.equal(failure.status, 401)
      assert.equal(failure.data.message, "Authentication required.")
    })
  })

  describe("page file upload action", () => {
    const installUploadClient = () => {
      let uploadIndex = 0
      return installClient((method, params) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "page_edit_permission") return { can_edit: true }
        if (method === "blob_upload") {
          uploadIndex += 1
          return {
            pending_blob_id: `pending-${uploadIndex}`,
            presign_url: `https://uploads.example.test/${uploadIndex}`
          }
        }
        if (method === "file_create") {
          const payload = params as {
            name: string
            uploaded_blob_id: string
            revision_comments: string
            ip_address: string
            bypass_filter: boolean
          }
          return {
            file_id: 100 + uploadIndex,
            file_revision_id: 200 + uploadIndex,
            name: payload.name,
            uploaded_blob_id: payload.uploaded_blob_id,
            revision_comments: payload.revision_comments,
            ip_address: payload.ip_address,
            bypass_filter: payload.bypass_filter
          }
        }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
    }

    test("pageFileUploadAction rejects invalid forms with the form attached", async () => {
      const form = setForm(false)
      const calls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })
      const event = formEvent("fileUpload")
      const result = await actions.pageFileUploadAction(event)
      const failure = failureOf(result)
      assert.equal(failure.status, 400)
      assert.equal(failure.data.form, form)
      assert.equal(stubState.formState.calls.length, 1)
      assert.equal(stubState.formState.calls[0].request, event.request)
      assert.equal(stubState.formState.calls[0].adapter.adapter, "valibot")
      assert.deepEqual(calls, [])
    })

    test("pageFileUploadAction rejects empty and oversized upload sets", async () => {
      const calls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })

      setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: undefined,
        files: undefined,
        name: "",
        comments: ""
      })
      const empty = failureOf(await actions.pageFileUploadAction(formEvent("fileUpload")))
      assert.equal(empty.status, 400)
      assert.equal(empty.data.message, "Select at least one file to upload.")

      const emptyForm = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: new File([], ""),
        files: undefined,
        name: "",
        comments: ""
      })
      const filtered = failureOf(
        await actions.pageFileUploadAction(formEvent("fileUpload"))
      )
      assert.equal(filtered.status, 400)
      assert.equal(filtered.data.form, emptyForm)

      const tooManyForm = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: undefined,
        files: Array.from(
          { length: 26 },
          (_, index) => new File([`content-${index}`], `file-${index}.txt`)
        ),
        name: "",
        comments: ""
      })
      const oversized = failureOf(
        await actions.pageFileUploadAction(formEvent("fileUpload"))
      )
      assert.equal(oversized.status, 400)
      assert.equal(oversized.data.message, "Cannot upload more than 25 files at once.")
      assert.equal(oversized.data.form, tooManyForm)
      assert.deepEqual(calls, [])
    })

    test("pageFileUploadAction uploads a single named file", async () => {
      const file = new File(["abc"], "original.txt")
      const form = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file,
        files: undefined,
        name: "custom.txt",
        comments: "note"
      })
      const calls = installUploadClient()
      const puts = installFetch()
      const result = await actions.pageFileUploadAction(
        formEvent("fileUpload", { sessionToken: "upload-session" })
      )
      const success = uploadResultOf(result)
      assert.equal(success.form, form)
      assert.deepEqual(success.res, {
        file_id: 101,
        file_revision_id: 201,
        name: "custom.txt",
        uploaded_blob_id: "pending-1",
        revision_comments: "note",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
      assert.deepEqual(success.results, [success.res])
      assert.deepEqual(
        calls.map((call) => call.method),
        ["session_get", "page_edit_permission", "blob_upload", "file_create"]
      )
      assert.deepEqual(calls[2].params, {
        user_id: USER_ID,
        blob_size: 3,
        scope: "page"
      })
      assert.equal(puts.length, 1)
      assert.equal(puts[0].url, "https://uploads.example.test/1")
      assert.equal(puts[0].init?.method, "PUT")
      assert.equal(puts[0].init?.body, file)
      assert.deepEqual(calls[3].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        name: "custom.txt",
        uploaded_blob_id: "pending-1",
        revision_comments: "note",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
    })

    test("pageFileUploadAction falls back to the file name when the form name is empty", async () => {
      setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: new File(["x"], "fallback.txt"),
        files: undefined,
        name: "",
        comments: ""
      })
      const calls = installUploadClient()
      const puts = installFetch()
      const result = await actions.pageFileUploadAction(
        formEvent("fileUpload", { sessionToken: "upload-session" })
      )
      const success = uploadResultOf(result)
      assert.equal(success.res?.name, "fallback.txt")
      assert.equal(success.res?.revision_comments, "")
      assert.equal(puts.length, 1)
      assert.deepEqual(calls[3].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        name: "fallback.txt",
        uploaded_blob_id: "pending-1",
        revision_comments: "",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
    })

    test("pageFileUploadAction uploads multiple files and ignores the shared name override", async () => {
      const first = new File(["one"], "one.txt")
      const second = new File([], "named-empty.txt")
      const dropped = new File([], "")
      setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: undefined,
        files: [first, second, dropped],
        name: "ignored.txt",
        comments: "batch"
      })
      const calls = installUploadClient()
      const puts = installFetch()
      const result = await actions.pageFileUploadAction(
        formEvent("fileUpload", { sessionToken: "upload-session" })
      )
      const success = uploadResultOf(result)
      assert.equal(success.results?.length, 2)
      assert.deepEqual(
        success.results?.map((entry) => entry.name),
        ["one.txt", "named-empty.txt"]
      )
      assert.equal(success.res, success.results?.[0])
      assert.equal(puts.length, 2)
      assert.deepEqual(
        mutationCalls(calls, "file_create").map((call) => {
          const payload = call.params as { name: string; uploaded_blob_id: string }
          return [payload.name, payload.uploaded_blob_id]
        }),
        [
          ["one.txt", "pending-1"],
          ["named-empty.txt", "pending-2"]
        ]
      )
      assert.equal(
        paramsOf(mutationCalls(calls, "file_create")[0]).revision_comments,
        "batch"
      )
    })

    test("pageFileUploadAction returns form failures for session and permission errors", async () => {
      const missingForm = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: new File(["data"], "denied.txt"),
        name: "",
        comments: ""
      })
      const calls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })
      const missing = failureOf(
        await actions.pageFileUploadAction(formEvent("fileUpload"))
      )
      assert.equal(missing.status, 401)
      assert.equal(missing.data.message, "Authentication required.")
      assert.equal(missing.data.form, missingForm)
      assert.deepEqual(calls, [])

      const permissionForm = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        file: new File(["data"], "denied.txt"),
        name: "",
        comments: ""
      })
      const deniedCalls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "page_edit_permission") return { can_edit: false }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const denied = failureOf(
        await actions.pageFileUploadAction(
          formEvent("fileUpload", { sessionToken: "upload-session" })
        )
      )
      assert.equal(denied.status, 403)
      assert.equal(denied.data.message, "Permission denied.")
      assert.equal(denied.data.code, DEEPWELL_PERMISSION_DENIED)
      assert.equal(denied.data.form, permissionForm)
      assert.deepEqual(
        deniedCalls.map((call) => call.method),
        ["session_get", "page_edit_permission"]
      )
    })
  })

  describe("page file edit, move, and restore actions", () => {
    test("pageFileEditAction rejects invalid forms without calling Deepwell", async () => {
      const form = setForm(false)
      const calls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })
      const result = await actions.pageFileEditAction(formEvent("fileEdit"))
      const failure = failureOf(result)
      assert.equal(failure.status, 400)
      assert.equal(failure.data.form, form)
      assert.deepEqual(calls, [])
    })

    test("pageFileEditAction forwards metadata-only edits with and without a rename", async () => {
      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "file_edit") return { file_id: FILE_ID, file_revision_id: 9 }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const base = {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        lastRevisionId: LAST_REVISION_ID,
        fileId: FILE_ID,
        file: undefined,
        comments: "metadata"
      }
      const unnamedForm = setForm(true, { ...base, name: "" })
      const unnamed = await actions.pageFileEditAction(
        formEvent("fileEdit", { sessionToken: "edit-session" })
      )
      const unnamedSuccess = formResultOf(unnamed)
      assert.equal(unnamedSuccess.form, unnamedForm)
      assert.deepEqual(unnamedSuccess.res, { file_id: FILE_ID, file_revision_id: 9 })
      const firstMutation = mutationCalls(calls, "file_edit")[0]
      assert.deepEqual(firstMutation.params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        name: undefined,
        uploaded_blob_id: undefined,
        revision_comments: "metadata",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
      assert.deepEqual(
        calls.map((call) => call.method),
        ["session_get", "file_edit"]
      )

      const namedForm = setForm(true, { ...base, name: "renamed.txt" })
      const named = await actions.pageFileEditAction(
        formEvent("fileEdit", { sessionToken: "edit-session" })
      )
      const namedSuccess = formResultOf(named)
      assert.equal(namedSuccess.form, namedForm)
      assert.equal(paramsOf(mutationCalls(calls, "file_edit")[1]).name, "renamed.txt")
    })

    test("pageFileEditAction uploads replacement content through the pending blob lifecycle", async () => {
      const file = new File(["replacement"], "replacement.bin")
      const form = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        lastRevisionId: LAST_REVISION_ID,
        fileId: FILE_ID,
        file,
        name: "replacement.bin",
        comments: "replace"
      })
      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "page_edit_permission") return { can_edit: true }
        if (method === "blob_upload") {
          return {
            pending_blob_id: "pending-edit",
            presign_url: "https://uploads.example.test/edit"
          }
        }
        if (method === "file_edit") return { file_id: FILE_ID, file_revision_id: 10 }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const puts = installFetch()
      const result = await actions.pageFileEditAction(
        formEvent("fileEdit", { sessionToken: "edit-session" })
      )
      const success = formResultOf(result)
      assert.equal(success.form, form)
      assert.deepEqual(success.res, { file_id: FILE_ID, file_revision_id: 10 })
      assert.deepEqual(
        calls.map((call) => call.method),
        ["session_get", "page_edit_permission", "blob_upload", "file_edit"]
      )
      assert.equal(puts.length, 1)
      assert.equal(puts[0].url, "https://uploads.example.test/edit")
      assert.equal(puts[0].init?.body, file)
      assert.deepEqual(mutationCalls(calls, "file_edit")[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        name: "replacement.bin",
        uploaded_blob_id: "pending-edit",
        revision_comments: "replace",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
    })

    test("pageFileEditAction cancels the pending blob and returns the form on commit failure", async () => {
      const file = new File(["replacement"], "replacement.bin")
      const form = setForm(true, {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        lastRevisionId: LAST_REVISION_ID,
        fileId: FILE_ID,
        file,
        name: "replacement.bin",
        comments: "replace"
      })
      const commitError = new Error("file_edit rejected")
      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "page_edit_permission") return { can_edit: true }
        if (method === "blob_upload") {
          return {
            pending_blob_id: "pending-edit-failure",
            presign_url: "https://uploads.example.test/edit-failure"
          }
        }
        if (method === "file_edit") throw commitError
        if (method === "blob_cancel") return null
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      installFetch()
      const result = await actions.pageFileEditAction(
        formEvent("fileEdit", { sessionToken: "edit-session" })
      )
      const failure = failureOf(result)
      assert.equal(failure.status, 500)
      assert.equal(failure.data.message, "file_edit rejected")
      assert.equal(failure.data.form, form)
      assert.deepEqual(
        calls.map((call) => call.method),
        ["session_get", "page_edit_permission", "blob_upload", "file_edit", "blob_cancel"]
      )
      assert.deepEqual(mutationCalls(calls, "blob_cancel")[0].params, {
        user_id: USER_ID,
        pending_blob_id: "pending-edit-failure"
      })
    })

    test("pageFileMoveAction validates forms, renames, and reports missing sessions", async () => {
      const invalidForm = setForm(false)
      const invalid = failureOf(await actions.pageFileMoveAction(formEvent("fileMove")))
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form, invalidForm)

      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "file_move") return { file_id: FILE_ID }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const base = {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        lastRevisionId: LAST_REVISION_ID,
        fileId: FILE_ID,
        destinationPage: "target",
        comments: "move"
      }
      const unnamedForm = setForm(true, { ...base, name: "" })
      const unnamed = await actions.pageFileMoveAction(
        formEvent("fileMove", { sessionToken: "move-session" })
      )
      const unnamedSuccess = formResultOf(unnamed)
      assert.equal(unnamedSuccess.form, unnamedForm)
      assert.deepEqual(unnamedSuccess.res, { file_id: FILE_ID })
      assert.deepEqual(mutationCalls(calls, "file_move")[0].params, {
        site_id: SITE_ID,
        current_page_id: PAGE_ID,
        destination_page: "target",
        user_id: USER_ID,
        file_id: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        name: undefined,
        revision_comments: "move"
      })

      setForm(true, { ...base, name: "moved.txt" })
      await actions.pageFileMoveAction(
        formEvent("fileMove", { sessionToken: "move-session" })
      )
      assert.equal(paramsOf(mutationCalls(calls, "file_move")[1]).name, "moved.txt")

      const missingForm = setForm(true, { ...base, name: "moved.txt" })
      const missingCalls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })
      const missing = failureOf(await actions.pageFileMoveAction(formEvent("fileMove")))
      assert.equal(missing.status, 401)
      assert.equal(missing.data.message, "Authentication required.")
      assert.equal(missing.data.form, missingForm)
      assert.deepEqual(missingCalls, [])
    })

    test("pageFileRestoreAction validates forms, forwards optional targets, and reports missing sessions", async () => {
      const invalidForm = setForm(false)
      const invalid = failureOf(
        await actions.pageFileRestoreAction(formEvent("fileRestore"))
      )
      assert.equal(invalid.status, 400)
      assert.equal(invalid.data.form, invalidForm)

      const calls = installClient((method) => {
        if (method === "session_get") return { user_id: USER_ID }
        if (method === "file_restore") return { file_id: FILE_ID, name: "restored.txt" }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const base = {
        siteId: SITE_ID,
        pageId: PAGE_ID,
        lastRevisionId: LAST_REVISION_ID,
        fileId: FILE_ID,
        comments: "restore"
      }
      const defaultsForm = setForm(true, { ...base, newPage: "", newName: "" })
      const defaults = await actions.pageFileRestoreAction(
        formEvent("fileRestore", { sessionToken: "restore-session" })
      )
      const defaultsSuccess = formResultOf(defaults)
      assert.equal(defaultsSuccess.form, defaultsForm)
      assert.deepEqual(defaultsSuccess.res, {
        file_id: FILE_ID,
        name: "restored.txt"
      })
      assert.deepEqual(mutationCalls(calls, "file_restore")[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        new_page: undefined,
        new_name: undefined,
        revision_comments: "restore",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })

      const targetsForm = setForm(true, {
        ...base,
        newPage: "other-page",
        newName: "new-name.txt"
      })
      const targets = await actions.pageFileRestoreAction(
        formEvent("fileRestore", { sessionToken: "restore-session" })
      )
      const targetsSuccess = formResultOf(targets)
      assert.equal(targetsSuccess.form, targetsForm)
      assert.deepEqual(mutationCalls(calls, "file_restore")[1].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        new_page: "other-page",
        new_name: "new-name.txt",
        revision_comments: "restore",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })

      const missingForm = setForm(true, { ...base, newPage: "", newName: "" })
      const missingCalls = installClient(() => {
        throw new Error("Unexpected Deepwell request")
      })
      const missing = failureOf(
        await actions.pageFileRestoreAction(formEvent("fileRestore"))
      )
      assert.equal(missing.status, 401)
      assert.equal(missing.data.message, "Authentication required.")
      assert.equal(missing.data.form, missingForm)
      assert.deepEqual(missingCalls, [])
    })
  })

  describe("page file Deepwell client", () => {
    const inputContext = () => ({ ...REQUEST_CONTEXT })

    test("pageFileList sends site, page, and deleted filters", async () => {
      const rows = [{ file_id: 1 }]
      const calls = installClient((method) => {
        if (method === "page_get_files") return rows
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const result = await pageFiles.pageFileList(SITE_ID, PAGE_ID, true, context)
      assert.deepEqual(result, rows)
      assert.deepEqual(calls, [
        {
          method: "page_get_files",
          params: { site_id: SITE_ID, page_id: PAGE_ID, deleted: true },
          context
        }
      ])
    })

    test("pageFileCreate defaults names, comments, and bypass settings", async () => {
      let uploadIndex = 0
      const calls = installClient((method, params) => {
        if (method === "page_edit_permission") return { can_edit: true }
        if (method === "blob_upload") {
          uploadIndex += 1
          return {
            pending_blob_id: `pending-${uploadIndex}`,
            presign_url: `https://uploads.example.test/create-${uploadIndex}`
          }
        }
        if (method === "file_create") {
          const payload = params as { name: string }
          return { file_id: 31, file_revision_id: 37, name: payload.name }
        }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const puts = installFetch()
      const context = inputContext()
      const defaulted = await pageFiles.pageFileCreate(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          file: new File(["abc"], "fallback.txt"),
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(defaulted, {
        file_id: 31,
        file_revision_id: 37,
        name: "fallback.txt"
      })
      assert.deepEqual(
        calls.map((call) => call.method),
        ["page_edit_permission", "blob_upload", "file_create"]
      )
      assert.deepEqual(calls[0], {
        method: "page_edit_permission",
        params: {},
        context
      })
      assert.deepEqual(calls[1].params, {
        user_id: USER_ID,
        blob_size: 3,
        scope: "page"
      })
      assert.deepEqual(calls[2].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        name: "fallback.txt",
        uploaded_blob_id: "pending-1",
        revision_comments: "",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
      assert.equal(calls[2].context, context)
      assert.equal(puts.length, 1)
      assert.equal(puts[0].url, "https://uploads.example.test/create-1")

      const explicit = await pageFiles.pageFileCreate(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          name: "explicit.txt",
          file: new File(["x"], "original.txt"),
          revisionComments: "explicit comment",
          ipAddress: CLIENT_IP,
          bypassFilter: true
        },
        context
      )
      assert.deepEqual(explicit, {
        file_id: 31,
        file_revision_id: 37,
        name: "explicit.txt"
      })
      assert.deepEqual(mutationCalls(calls, "file_create")[1].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        name: "explicit.txt",
        uploaded_blob_id: "pending-2",
        revision_comments: "explicit comment",
        ip_address: CLIENT_IP,
        bypass_filter: true
      })
    })

    test("pageFileCreate rejects when parent edit permission is denied", async () => {
      const calls = installClient((method) => {
        if (method === "page_edit_permission") return { can_edit: false }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const puts = installFetch()
      await assert.rejects(
        pageFiles.pageFileCreate(
          {
            siteId: SITE_ID,
            pageId: PAGE_ID,
            userId: USER_ID,
            file: new File(["x"], "denied.txt"),
            ipAddress: CLIENT_IP
          },
          inputContext()
        ),
        (error: unknown) => {
          assert.ok(error instanceof Error)
          assert.equal(error.message, "Permission denied.")
          assert.equal(
            (error as Error & { code?: number }).code,
            DEEPWELL_PERMISSION_DENIED
          )
          return true
        }
      )
      assert.deepEqual(
        calls.map((call) => call.method),
        ["page_edit_permission"]
      )
      assert.equal(puts.length, 0)
    })

    test("pageFileCreate cancels the pending blob after a commit failure", async () => {
      const commitError = new Error("file_create rejected")
      const calls = installClient((method) => {
        if (method === "page_edit_permission") return { can_edit: true }
        if (method === "blob_upload") {
          return {
            pending_blob_id: "pending-failure",
            presign_url: "https://uploads.example.test/create-failure"
          }
        }
        if (method === "file_create") throw commitError
        if (method === "blob_cancel") return null
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      installFetch()
      await assert.rejects(
        pageFiles.pageFileCreate(
          {
            siteId: SITE_ID,
            pageId: PAGE_ID,
            userId: USER_ID,
            file: new File(["x"], "failure.txt"),
            ipAddress: CLIENT_IP
          },
          inputContext()
        ),
        (error: unknown) => error === commitError
      )
      assert.deepEqual(
        calls.map((call) => call.method),
        ["page_edit_permission", "blob_upload", "file_create", "blob_cancel"]
      )
      assert.deepEqual(mutationCalls(calls, "blob_cancel")[0].params, {
        user_id: USER_ID,
        pending_blob_id: "pending-failure"
      })
    })

    test("pageFileDelete forwards the mutation payload", async () => {
      const expected = {
        file_id: FILE_ID,
        file_revision_id: 9,
        file_revision_number: 3
      }
      const calls = installClient((method) => {
        if (method === "file_delete") return expected
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const result = await pageFiles.pageFileDelete(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          lastRevisionId: LAST_REVISION_ID,
          revisionComments: "delete"
        },
        context
      )
      assert.deepEqual(result, expected)
      assert.deepEqual(calls, [
        {
          method: "file_delete",
          params: {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            user_id: USER_ID,
            file: FILE_ID,
            last_revision_id: LAST_REVISION_ID,
            revision_comments: "delete"
          },
          context
        }
      ])
    })

    test("pageFileEdit handles metadata-only edits, non-File payloads, and replacement uploads", async () => {
      const calls = installClient((method) => {
        if (method === "page_edit_permission") return { can_edit: true }
        if (method === "blob_upload") {
          return {
            pending_blob_id: "pending-edit-direct",
            presign_url: "https://uploads.example.test/edit-direct"
          }
        }
        if (method === "file_edit") return { file_id: FILE_ID, file_revision_id: 11 }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const metadata = await pageFiles.pageFileEdit(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          name: undefined,
          file: undefined,
          lastRevisionId: LAST_REVISION_ID,
          revisionComments: undefined,
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(metadata, { file_id: FILE_ID, file_revision_id: 11 })
      assert.deepEqual(
        calls.map((call) => call.method),
        ["file_edit"]
      )
      assert.deepEqual(calls[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        name: undefined,
        uploaded_blob_id: undefined,
        revision_comments: undefined,
        ip_address: CLIENT_IP,
        bypass_filter: false
      })

      const nonFile = await pageFiles.pageFileEdit(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          name: "ignored.txt",
          file: {} as File,
          lastRevisionId: LAST_REVISION_ID,
          revisionComments: "metadata",
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(nonFile, { file_id: FILE_ID, file_revision_id: 11 })
      assert.equal(mutationCalls(calls, "blob_upload").length, 0)
      assert.equal(
        paramsOf(mutationCalls(calls, "file_edit")[1]).uploaded_blob_id,
        undefined
      )

      const puts = installFetch()
      const replacementFile = new File(["replacement"], "replacement.bin")
      const replaced = await pageFiles.pageFileEdit(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          name: "replacement.bin",
          file: replacementFile,
          lastRevisionId: LAST_REVISION_ID,
          revisionComments: "replace",
          ipAddress: CLIENT_IP,
          bypassFilter: true
        },
        context
      )
      assert.deepEqual(replaced, { file_id: FILE_ID, file_revision_id: 11 })
      assert.deepEqual(
        calls.map((call) => call.method),
        ["file_edit", "file_edit", "page_edit_permission", "blob_upload", "file_edit"]
      )
      assert.equal(puts.length, 1)
      assert.equal(puts[0].url, "https://uploads.example.test/edit-direct")
      assert.equal(puts[0].init?.body, replacementFile)
      assert.deepEqual(mutationCalls(calls, "file_edit")[2].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        name: "replacement.bin",
        uploaded_blob_id: "pending-edit-direct",
        revision_comments: "replace",
        ip_address: CLIENT_IP,
        bypass_filter: true
      })
    })

    test("pageFileMove forwards current and destination pages", async () => {
      const expected = { file_id: FILE_ID, file_revision_id: 12 }
      const calls = installClient((method) => {
        if (method === "file_move") return expected
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const result = await pageFiles.pageFileMove(
        {
          siteId: SITE_ID,
          currentPageId: PAGE_ID,
          destinationPage: "target-page",
          userId: USER_ID,
          fileId: FILE_ID,
          lastRevisionId: LAST_REVISION_ID,
          name: "moved.txt",
          revisionComments: "move"
        },
        context
      )
      assert.deepEqual(result, expected)
      assert.deepEqual(calls, [
        {
          method: "file_move",
          params: {
            site_id: SITE_ID,
            current_page_id: PAGE_ID,
            destination_page: "target-page",
            user_id: USER_ID,
            file_id: FILE_ID,
            last_revision_id: LAST_REVISION_ID,
            name: "moved.txt",
            revision_comments: "move"
          },
          context
        }
      ])
    })

    test("pageFileRestore forwards optional targets and bypass settings", async () => {
      const expected = {
        page_id: PAGE_ID,
        file_id: FILE_ID,
        name: "restored.txt",
        file_revision_id: 13,
        file_revision_number: 4
      }
      const calls = installClient((method) => {
        if (method === "file_restore") return expected
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const result = await pageFiles.pageFileRestore(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          newPage: undefined,
          newName: undefined,
          revisionComments: "restore",
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(result, expected)
      assert.deepEqual(calls[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        new_page: undefined,
        new_name: undefined,
        revision_comments: "restore",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
      await pageFiles.pageFileRestore(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          newPage: "other-page",
          newName: "new-name.txt",
          revisionComments: "restore",
          ipAddress: CLIENT_IP,
          bypassFilter: true
        },
        context
      )
      assert.deepEqual(calls[1].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file_id: FILE_ID,
        new_page: "other-page",
        new_name: "new-name.txt",
        revision_comments: "restore",
        ip_address: CLIENT_IP,
        bypass_filter: true
      })
    })

    test("pageFileHistory uses defaults for omitted revision range arguments", async () => {
      const expected = [{ revision_id: 11, revision_number: 4 }]
      const calls = installClient((method) => {
        if (method === "file_revision_range") return expected
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const defaults = await pageFiles.pageFileHistory(
        SITE_ID,
        PAGE_ID,
        FILE_ID,
        undefined,
        undefined,
        undefined,
        context
      )
      assert.deepEqual(defaults, expected)
      assert.deepEqual(calls[0], {
        method: "file_revision_range",
        params: {
          site_id: SITE_ID,
          page_id: PAGE_ID,
          file_id: FILE_ID,
          revision_number: -1,
          revision_direction: "before",
          limit: 20,
          offset: 0
        },
        context
      })

      await pageFiles.pageFileHistory(SITE_ID, undefined, FILE_ID, 0, 0, 0, context)
      assert.deepEqual(calls[1].params, {
        site_id: SITE_ID,
        page_id: undefined,
        file_id: FILE_ID,
        revision_number: 0,
        revision_direction: "before",
        limit: 0,
        offset: 0
      })
    })

    test("pageFileRevisionHistory forwards the page history limit", async () => {
      const expected = { revision_count: 1, revisions: [{ revision_id: 11 }] }
      const calls = installClient((method) => {
        if (method === "file_revision_page_history") return expected
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const result = await pageFiles.pageFileRevisionHistory(
        SITE_ID,
        PAGE_ID,
        25,
        context
      )
      assert.deepEqual(result, expected)
      assert.deepEqual(calls, [
        {
          method: "file_revision_page_history",
          params: { site_id: SITE_ID, page_id: PAGE_ID, limit: 25 },
          context
        }
      ])
    })

    test("pageFileRollback forwards revision and bypass fields", async () => {
      const expected = { file_id: FILE_ID, revision_id: 14 }
      const calls = installClient((method) => {
        if (method === "file_rollback") return expected
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const result = await pageFiles.pageFileRollback(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          lastRevisionId: LAST_REVISION_ID,
          revisionNumber: 6,
          revisionComments: "rollback",
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(result, expected)
      assert.deepEqual(calls[0].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        revision_number: 6,
        revision_comments: "rollback",
        ip_address: CLIENT_IP,
        bypass_filter: false
      })
      await pageFiles.pageFileRollback(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          lastRevisionId: LAST_REVISION_ID,
          revisionNumber: 6,
          revisionComments: undefined,
          ipAddress: CLIENT_IP,
          bypassFilter: true
        },
        context
      )
      assert.deepEqual(calls[1].params, {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        user_id: USER_ID,
        file: FILE_ID,
        last_revision_id: LAST_REVISION_ID,
        revision_number: 6,
        revision_comments: undefined,
        ip_address: CLIENT_IP,
        bypass_filter: true
      })
    })

    test("pageFileSetDescription forwards string and null descriptions", async () => {
      const calls = installClient((method, params) => {
        if (method === "file_set_description") {
          const payload = params as { description: string | null }
          return { file_id: FILE_ID, description: payload.description }
        }
        throw new Error(`Unexpected Deepwell method ${method}`)
      })
      const context = inputContext()
      const updated = await pageFiles.pageFileSetDescription(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          description: "Downloadable asset",
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(updated, {
        file_id: FILE_ID,
        description: "Downloadable asset"
      })
      assert.deepEqual(calls[0], {
        method: "file_set_description",
        params: {
          site_id: SITE_ID,
          page_id: PAGE_ID,
          user_id: USER_ID,
          file_id: FILE_ID,
          description: "Downloadable asset",
          ip_address: CLIENT_IP
        },
        context
      })
      const cleared = await pageFiles.pageFileSetDescription(
        {
          siteId: SITE_ID,
          pageId: PAGE_ID,
          userId: USER_ID,
          fileId: FILE_ID,
          description: null,
          ipAddress: CLIENT_IP
        },
        context
      )
      assert.deepEqual(cleared, { file_id: FILE_ID, description: null })
      assert.equal(paramsOf(calls[1]).description, null)
    })
  })
})
