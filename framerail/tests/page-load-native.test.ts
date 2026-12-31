import assert from "node:assert/strict"
import { after, before, test } from "node:test"

import type { Cookies } from "@sveltejs/kit"

import {
  articleCookies,
  articleRequest,
  buildArticleResponse,
  type ArticleResponseOverrides
} from "./page-load-native-fixture.ts"

let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let loadPage: typeof import("../src/lib/server/load/page/page.ts").loadPage
let articleResponseOverrides: ArticleResponseOverrides

const installArticleClientMock = () => {
  client.request = async (method, params) => {
    if (method === "article_view") return buildArticleResponse(articleResponseOverrides)
    if (method === "translate" && params && !Array.isArray(params)) {
      const messages = Reflect.get(params, "messages") as Record<string, unknown>
      return Object.fromEntries(Object.keys(messages).map((key) => [key, key]))
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }
}

before(async () => {
  ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  ;({ loadPage } = await import("../src/lib/server/load/page/page.ts"))
  installArticleClientMock()
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
})

const invalidSessionError = () =>
  Object.assign(new Error("Invalid session token"), { code: 3001 })

const cookiesFor = (sessionToken: string | undefined, deleted: string[]) =>
  ({
    get: (name: string) => (name === "wikijump_token" ? sessionToken : undefined),
    delete: (name: string) => {
      deleted.push(name)
    }
  }) as unknown as Cookies

const foundArticleResponse = () => {
  const response = buildArticleResponse({
    edit: false,
    hasUserSession: false,
    pageLockCanEdit: true
  })
  response.page.data.page_rating.enabled = true
  return response
}

const missingArticleResponse = () => {
  const response = buildArticleResponse({
    edit: false,
    hasUserSession: false,
    pageLockCanEdit: true
  })
  return {
    ...response,
    page: {
      type: "missing",
      data: {
        ...response.page.data,
        new_page_wikitext: null,
        page_templates: [],
        selected_template_page_id: null,
        data_form: null,
        can_create: false,
        missing_template: false
      }
    }
  }
}

const translateResponse = (params: unknown) => {
  const messages = Reflect.get(params as object, "messages") as Record<string, unknown>
  return Object.fromEntries(Object.keys(messages).map((key) => [key, key]))
}

const formKeys = (loadData: unknown) =>
  Object.keys((loadData as { forms?: Record<string, unknown> }).forms ?? {}).sort()

const loadArticleForms = async ({
  edit,
  hasUserSession,
  pageLockCanEdit
}: ArticleResponseOverrides) => {
  articleResponseOverrides = { edit, hasUserSession, pageLockCanEdit }
  const loadData = await loadPage(
    "example",
    edit ? "edit" : "",
    articleRequest(edit ? "/example/edit" : "/example"),
    articleCookies(hasUserSession)
  )
  return { keys: formKeys(loadData), loadData }
}

test("loadPage serializes only mutation forms reachable from the article route", async () => {
  const anonymous = await loadArticleForms({
    edit: false,
    hasUserSession: false,
    pageLockCanEdit: true
  })
  assert.deepEqual(anonymous.keys, [
    "fileEditForm",
    "fileMoveForm",
    "fileRestoreForm",
    "fileUploadForm",
    "layoutForm",
    "pageEditForm"
  ])

  const authenticated = await loadArticleForms({
    edit: false,
    hasUserSession: true,
    pageLockCanEdit: true
  })
  assert.deepEqual(
    authenticated.keys,
    [
      ...anonymous.keys,
      "pageDeleteForm",
      "pageLockForm",
      "pageMoveForm",
      "pageParentForm"
    ].sort()
  )

  const editLocked = await loadArticleForms({
    edit: false,
    hasUserSession: true,
    pageLockCanEdit: false
  })
  assert.deepEqual(
    editLocked.keys,
    [...anonymous.keys, "pageDeleteForm", "pageMoveForm"].sort()
  )

  const editing = await loadArticleForms({
    edit: true,
    hasUserSession: false,
    pageLockCanEdit: true
  })
  assert.deepEqual(editing.keys, [
    "fileEditForm",
    "fileMoveForm",
    "fileRestoreForm",
    "fileUploadForm",
    "layoutForm",
    "pageDeleteForm",
    "pageEditForm",
    "pageLockForm",
    "pageMoveForm",
    "pageParentForm",
    "pageRestoreForm",
    "pageThemeForm"
  ])

  assert.ok(
    Buffer.byteLength(JSON.stringify(anonymous.loadData.forms), "utf8") <
      Buffer.byteLength(JSON.stringify(authenticated.loadData.forms), "utf8")
  )
})

test("loadPage clears an invalid session cookie and retries article view anonymously", async () => {
  const articleTokens: (string | undefined)[] = []
  const pageScoreContexts: unknown[] = []
  const deleted: string[] = []

  client.request = async (method, params, requestContext) => {
    if (method === "article_view" && params && !Array.isArray(params)) {
      const sessionToken = Reflect.get(params, "session_token") as string | undefined
      articleTokens.push(sessionToken)
      if (sessionToken === "stale-session") throw invalidSessionError()
      return foundArticleResponse()
    }
    if (method === "translate" && params && !Array.isArray(params)) {
      return translateResponse(params)
    }
    if (method === "page_get_score") {
      pageScoreContexts.push(requestContext)
      return { page_id: 23, score: 4 }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  try {
    const loadData = await loadPage(
      "example",
      "",
      articleRequest(),
      cookiesFor("stale-session", deleted)
    )

    assert.deepEqual(articleTokens, ["stale-session", undefined])
    assert.deepEqual(deleted, ["wikijump_token", "wikijump_token_expiry"])
    assert.equal(loadData.user_session, null)
    assert.equal(pageScoreContexts.length, 1)
    assert.equal(
      (pageScoreContexts[0] as { sessionToken?: string }).sessionToken,
      undefined
    )
  } finally {
    installArticleClientMock()
  }
})

test("loadPage uses the cleared session for missing-page mutation checks", async () => {
  const articleTokens: (string | undefined)[] = []
  const deleted: string[] = []
  const sessionGetCalls: unknown[] = []
  const deletedPageCalls: unknown[] = []

  client.request = async (method, params) => {
    if (method === "article_view" && params && !Array.isArray(params)) {
      const sessionToken = Reflect.get(params, "session_token") as string | undefined
      articleTokens.push(sessionToken)
      if (sessionToken === "stale-session") throw invalidSessionError()
      return missingArticleResponse()
    }
    if (method === "translate" && params && !Array.isArray(params)) {
      return translateResponse(params)
    }
    if (method === "session_get") {
      sessionGetCalls.push(params)
      return null
    }
    if (method === "page_get_deleted") {
      deletedPageCalls.push(params)
      return []
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  try {
    await assert.rejects(
      loadPage("example", "", articleRequest(), cookiesFor("stale-session", deleted)),
      (error: unknown) => (error as { status?: number }).status === 404
    )
    assert.deepEqual(articleTokens, ["stale-session", undefined])
    assert.deepEqual(deleted, ["wikijump_token", "wikijump_token_expiry"])
    assert.equal(sessionGetCalls.length, 0)
    assert.equal(deletedPageCalls.length, 0)
  } finally {
    installArticleClientMock()
  }
})

test("loadPage rethrows non-invalid-session article errors without deleting the cookie", async () => {
  const articleTokens: (string | undefined)[] = []
  const deleted: string[] = []
  const transportError = Object.assign(new Error("transport down"), { code: 5000 })

  client.request = async (method, params) => {
    if (method === "article_view" && params && !Array.isArray(params)) {
      const sessionToken = Reflect.get(params, "session_token") as string | undefined
      articleTokens.push(sessionToken)
      throw transportError
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  try {
    await assert.rejects(
      loadPage("example", "", articleRequest(), cookiesFor("active-session", deleted)),
      (error: unknown) => error === transportError
    )
    assert.deepEqual(articleTokens, ["active-session"])
    assert.deepEqual(deleted, [])
  } finally {
    installArticleClientMock()
  }
})

test("loadPage does not retry an invalid-session error when no cookie was sent", async () => {
  const articleTokens: (string | undefined)[] = []
  const deleted: string[] = []
  const invalidError = invalidSessionError()

  client.request = async (method, params) => {
    if (method === "article_view" && params && !Array.isArray(params)) {
      articleTokens.push(Reflect.get(params, "session_token") as string | undefined)
      throw invalidError
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  try {
    await assert.rejects(
      loadPage("example", "", articleRequest(), cookiesFor(undefined, deleted)),
      (error: unknown) => error === invalidError
    )
    assert.deepEqual(articleTokens, [undefined])
    assert.deepEqual(deleted, [])
  } finally {
    installArticleClientMock()
  }
})

test("loadPage requests articles anonymously when no session cookie exists", async () => {
  const articleTokens: (string | undefined)[] = []
  const pageScoreContexts: unknown[] = []
  const deleted: string[] = []

  client.request = async (method, params, requestContext) => {
    if (method === "article_view" && params && !Array.isArray(params)) {
      articleTokens.push(Reflect.get(params, "session_token") as string | undefined)
      return foundArticleResponse()
    }
    if (method === "translate" && params && !Array.isArray(params)) {
      return translateResponse(params)
    }
    if (method === "page_get_score") {
      pageScoreContexts.push(requestContext)
      return { page_id: 23, score: 4 }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  try {
    await loadPage("example", "", articleRequest(), cookiesFor(undefined, deleted))

    assert.deepEqual(articleTokens, [undefined])
    assert.deepEqual(deleted, [])
    assert.equal(pageScoreContexts.length, 1)
    assert.equal(
      (pageScoreContexts[0] as { sessionToken?: string }).sessionToken,
      undefined
    )
  } finally {
    installArticleClientMock()
  }
})
