import assert from "node:assert/strict"
import { after, before, describe, test } from "node:test"

import type { Cookies } from "@sveltejs/kit"

import type { ArticleView } from "../src/lib/server/deepwell/views.ts"
import type { UserGetOutput } from "../src/lib/server/deepwell/user.ts"
import type { PageAttributionKind } from "../src/lib/types/page.ts"

import {
  articleRequest,
  buildArticleResponse as buildRawArticleResponse,
  type ArticleResponseOverrides
} from "./page-load-native-fixture.ts"

type FoundArticleResponse = Omit<ArticleView, "page"> & {
  page: Extract<ArticleView["page"], { type: "found" }>
}
type MissingArticleResponse = Omit<ArticleView, "page"> & {
  page: Extract<ArticleView["page"], { type: "missing" }>
}
type ErrorLike = {
  status?: number
  location?: string
  body?: Record<string, unknown>
}

const buildArticleResponse = (options: ArticleResponseOverrides) =>
  buildRawArticleResponse(options) as unknown as FoundArticleResponse

const requestWithSite = (slug = "test", path = "/example") =>
  new Request(`https://wikijump.test${path}`, {
    headers: {
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": slug
    }
  })

const cookiesFor = (sessionToken: string | undefined, deleted: string[] = []) =>
  ({
    get: (name: string) => (name === "wikijump_token" ? sessionToken : undefined),
    delete: (name: string) => deleted.push(name)
  }) as unknown as Cookies

const missingResponse = (
  overrides: Partial<MissingArticleResponse["page"]["data"]> = {},
  options: ArticleResponseOverrides = {
    edit: false,
    hasUserSession: false,
    pageLockCanEdit: true
  }
): MissingArticleResponse => {
  const response = buildArticleResponse(options)
  return {
    ...response,
    page: {
      type: "missing" as const,
      data: {
        ...response.page.data,
        new_page_wikitext: null,
        page_templates: [
          { page_id: 8, slug: "template", title: "Template", wikitext: "x" }
        ],
        selected_template_page_id: 8,
        data_form: null,
        can_create: false,
        missing_template: false,
        ...overrides
      }
    }
  }
}

const permissionsResponse = () => {
  const response = buildArticleResponse({
    edit: false,
    hasUserSession: false,
    pageLockCanEdit: true
  })
  return {
    ...response,
    page: {
      type: "permissions" as const,
      data: { ...response.page.data, banned: true }
    }
  }
}

const invalidSessionError = () => Object.assign(new Error("invalid"), { code: 3001 })

describe("page load and attribution coverage", () => {
  let client: typeof import("../src/lib/server/deepwell/index.ts").client
  let originalClientRequest: typeof client.request
  let loadPage: typeof import("../src/lib/server/load/page/page.ts").loadPage
  let resolvePageCommentsRedirect: typeof import("../src/lib/server/load/page/page.ts").resolvePageCommentsRedirect
  let pageAttributionUserInfo: typeof import("../src/lib/server/load/page/page-attributions.ts").pageAttributionUserInfo
  let resolvePageAttributionDisplays: typeof import("../src/lib/server/load/page/page-attributions.ts").resolvePageAttributionDisplays
  let previousFramerailEnv: string | undefined

  before(async () => {
    previousFramerailEnv = process.env.FRAMERAIL_ENV
    process.env.FRAMERAIL_ENV = "prod"
    ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
    originalClientRequest = client.request.bind(client)
    ;({ loadPage, resolvePageCommentsRedirect } =
      await import("../src/lib/server/load/page/page.ts"))
    ;({ pageAttributionUserInfo, resolvePageAttributionDisplays } =
      await import("../src/lib/server/load/page/page-attributions.ts"))
  })

  after(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    if (previousFramerailEnv === undefined) delete process.env.FRAMERAIL_ENV
    else process.env.FRAMERAIL_ENV = previousFramerailEnv
  })

  test("resolvePageCommentsRedirect requires both the option and href", () => {
    assert.equal(resolvePageCommentsRedirect(undefined, "/discuss"), null)
    assert.equal(resolvePageCommentsRedirect({ comments: false }, "/discuss"), null)
    assert.equal(resolvePageCommentsRedirect({ comments: true }, undefined), null)
    assert.equal(resolvePageCommentsRedirect({ comments: true }, "/discuss"), "/discuss")
  })

  test("loadPage rejects NUL-containing route segments before any RPC", async () => {
    let calls = 0
    client.request = async () => {
      calls++
      throw new Error("unexpected RPC")
    }
    await assert.rejects(
      loadPage("bad\0slug", "", requestWithSite(), cookiesFor(undefined))
    )
    await assert.rejects(
      loadPage("", "bad\0extra", requestWithSite(), cookiesFor(undefined))
    )
    assert.equal(calls, 0)
  })

  test("loadPage populates locals, metadata, image URLs, and present theme files", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.site.from_wikidot = true
    response.page.data.theme = {
      type: "external",
      url: "https://test.wdfiles.com/local--files/theme/theme.css"
    }
    response.page.data.meta_tags = [
      {
        name: "og:image",
        content: "https://test.wdfiles.com/local--files/theme/cover.png",
        all_pages: false
      }
    ]
    response.article_page_cache_key = "article-key"
    response.public_content_cache_fence = "content-fence"
    response.anonymous_permission_cache_fence = "permission-fence"
    const calls: string[] = []
    client.request = async (method) => {
      calls.push(method)
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "page_get") return { page_id: 77 }
      if (method === "page_get_files") return [{ name: "theme.css" }]
      throw new Error(`Unexpected method ${method}`)
    }

    const locals = { requestContext: { siteId: 17, page: "example" } } as App.Locals
    const data = await loadPage(
      "example",
      "",
      requestWithSite("test", "/example?norender=true"),
      cookiesFor(undefined),
      locals
    )

    assert.equal(locals.siteLocale, "en")
    assert.equal(locals.wikidotDocument, false)
    assert.equal(locals.wikidotRequestInfo?.siteUnixName, "test")
    assert.ok(locals.anonymousArticleResponseCacheMetadata)
    assert.equal(
      locals.anonymousArticleResponseCacheMetadata.deepwellArticlePageCacheKey,
      "article-key"
    )
    assert.deepEqual(data.site_file_presence, ["theme\0theme.css"])
    assert.equal(
      data.meta_tags[0].content,
      "https://wikijump.test/local--files/theme/cover.png"
    )
    assert.deepEqual(
      calls.filter((method) => method === "page_get"),
      ["page_get"]
    )
  })

  test("loadPage handles rating scores that are invalid or fail", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.page.data.page_rating.enabled = true
    let score: unknown = { page_id: 23, score: Number.NaN }
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "page_get_score") {
        if (score === "throw") throw new Error("score unavailable")
        return score
      }
      throw new Error(`Unexpected method ${method}`)
    }
    const first = await loadPage("example", "", articleRequest(), cookiesFor(undefined))
    assert.equal(first.wikidot_page_actions, null)
    score = "throw"
    const second = await loadPage("example", "", articleRequest(), cookiesFor(undefined))
    assert.equal(second.wikidot_page_actions, null)
  })

  test("loadPage retries once after an invalid session token", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    const tokens: (string | undefined)[] = []
    const deleted: string[] = []
    client.request = async (method, params) => {
      if (method === "article_view") {
        const token = (params as { session_token?: string }).session_token
        tokens.push(token)
        if (token === "stale") throw invalidSessionError()
        return response
      }
      if (method === "translate") return {}
      throw new Error(`Unexpected method ${method}`)
    }
    await loadPage("example", "", articleRequest(), cookiesFor("stale", deleted))
    assert.deepEqual(tokens, ["stale", undefined])
    assert.deepEqual(deleted, ["wikijump_token", "wikijump_token_expiry"])
  })

  test("loadPage rethrows a non-session article error", async () => {
    const transportError = new Error("transport down")
    client.request = async (method) => {
      if (method === "article_view") throw transportError
      throw new Error(`Unexpected method ${method}`)
    }
    await assert.rejects(
      loadPage("example", "", articleRequest(), cookiesFor("active")),
      (error: unknown) => error === transportError
    )
  })

  test("loadPage accepts a finite rating score and a null route", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.page.data.page_rating.enabled = true
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "page_get_score") return { page_id: 23, score: 3 }
      throw new Error(`Unexpected method ${method}`)
    }
    const data = await loadPage(
      undefined,
      undefined,
      articleRequest("/"),
      cookiesFor(undefined)
    )
    assert.ok(data)
  })

  test("loadPage redirects comments links before ordinary page redirects", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.page.data.options.comments = true
    response.page.data.page.from_wikidot = true
    response.page.data.page.discussion_thread_id = 12
    response.page.data.page_discussion.enabled = true
    response.page.data.wikidot_snapshot = {
      source_site: "scp-wiki",
      source_revision_count: 2,
      source_updated_at: "2025-01-01T00:00:00Z",
      imported_rating: null,
      comments: 1
    }
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      throw new Error(`Unexpected method ${method}`)
    }
    await assert.rejects(
      loadPage("example", "", articleRequest(), cookiesFor(undefined)),
      (error: unknown) => {
        const value = error as ErrorLike
        return value.status === 303 && value.location === "/forum/t-12/example"
      }
    )
  })

  test("loadPage follows a standard page redirect and preserves the query", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.page.data.redirect_page = "destination"
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      throw new Error(`Unexpected method ${method}`)
    }
    await assert.rejects(
      loadPage(
        "example",
        "part",
        articleRequest("/example/part?x=1"),
        cookiesFor(undefined)
      ),
      (error: unknown) => {
        const value = error as ErrorLike
        return value.status === 301 && value.location === "/destination/part?x=1"
      }
    )
  })

  test("loadPage falls back to empty site-file presence when theme inspection throws", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.page.data.theme = {
      get type(): never {
        throw new Error("invalid theme")
      }
    } as never
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      throw new Error(`Unexpected method ${method}`)
    }
    const data = await loadPage("example", "", articleRequest(), cookiesFor(undefined))
    assert.deepEqual(data.site_file_presence, [])
  })

  test("site-file checks work without locals", async () => {
    const response = buildArticleResponse({
      edit: false,
      hasUserSession: false,
      pageLockCanEdit: true
    })
    response.site.from_wikidot = true
    response.page.data.theme = {
      type: "external",
      url: "https://test.wdfiles.com/local--files/theme/theme.css"
    }
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "page_get") return { page_id: 77 }
      if (method === "page_get_files") return [{ name: "theme.css" }]
      throw new Error(`Unexpected method ${method}`)
    }
    const data = await loadPage("example", "", articleRequest(), cookiesFor(undefined))
    assert.deepEqual(data.site_file_presence, ["theme\0theme.css"])
  })

  test("missing pages gate source fields and report deleted-page availability", async () => {
    const response = missingResponse()
    const deleted: string[] = []
    client.request = async (method, _params, requestContext) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "session_get") return null
      if (method === "page_get_deleted") {
        assert.deepEqual(requestContext, { siteId: 17, page: "example" })
        return [{ page_id: 55 }]
      }
      throw new Error(`Unexpected method ${method}`)
    }
    const locals = { requestContext: { siteId: 17, page: "example" } } as App.Locals
    await assert.rejects(
      loadPage("example", "", requestWithSite(), cookiesFor("active", deleted), locals),
      (error: unknown) => {
        const value = error as ErrorLike
        return value.status === 404 && value.body?.restore_available === true
      }
    )
    assert.deepEqual(deleted, [])
  })

  test("missing-page restore lookup tolerates RPC failures and absent locals", async () => {
    const response = missingResponse({ can_create: true })
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "session_get") return null
      if (method === "page_get_deleted") throw new Error("deleted lookup down")
      throw new Error(`Unexpected method ${method}`)
    }
    await assert.rejects(
      loadPage("example", "", requestWithSite(), cookiesFor("active")),
      (error: unknown) => {
        const value = error as ErrorLike
        return value.status === 404 && value.body?.restore_available === false
      }
    )
  })

  test("missing pages without a slug use the site default for deleted-page lookup", async () => {
    const response = missingResponse()
    client.request = async (method, _params, requestContext) => {
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "page_get_deleted") {
        assert.deepEqual(requestContext, { siteId: 17, page: "main" })
        return []
      }
      throw new Error(`Unexpected method ${method}`)
    }
    await assert.rejects(
      loadPage(undefined, undefined, requestWithSite(), cookiesFor("active")),
      (error: unknown) => (error as ErrorLike).status === 404
    )
  })

  test("authenticated local authoring skips the local grant", async () => {
    const response = missingResponse()
    const oldEnv = process.env.FRAMERAIL_ENV
    process.env.FRAMERAIL_ENV = "local"
    client.request = async (method) => {
      if (method === "article_view") return response
      if (method === "session_get") return { user_id: 42 }
      if (method === "translate") return {}
      throw new Error(`Unexpected method ${method}`)
    }
    try {
      await assert.rejects(
        loadPage(
          "example",
          "",
          requestWithSite("scpaiueouiuiuiui"),
          cookiesFor("active")
        ),
        (error: unknown) => (error as ErrorLike).status === 404
      )
    } finally {
      if (oldEnv === undefined) delete process.env.FRAMERAIL_ENV
      else process.env.FRAMERAIL_ENV = oldEnv
    }
  })

  test("permission pages use the forbidden status and skip restore lookup", async () => {
    const response = permissionsResponse()
    const methods: string[] = []
    client.request = async (method) => {
      methods.push(method)
      if (method === "article_view") return response
      if (method === "translate") return {}
      throw new Error(`Unexpected method ${method}`)
    }
    await assert.rejects(
      loadPage("example", "", requestWithSite(), cookiesFor("active")),
      (error: unknown) => (error as ErrorLike).status === 403
    )
    assert.deepEqual(methods, ["article_view", "translate"])
  })

  test("local authoring can grant creation on a missing page", async () => {
    const response = missingResponse({ can_create: false })
    const methods: string[] = []
    const oldEnv = process.env.FRAMERAIL_ENV
    process.env.FRAMERAIL_ENV = "local"
    client.request = async (method, _params, requestContext) => {
      methods.push(method)
      if (method === "article_view") return response
      if (method === "translate") return {}
      if (method === "page_create_permission") {
        assert.deepEqual(requestContext, {
          siteId: 17,
          localPageMutationActor: true,
          page: "example"
        })
        return { can_create: true }
      }
      throw new Error(`Unexpected method ${method}`)
    }
    try {
      await assert.rejects(
        loadPage(
          "example",
          "",
          requestWithSite("scpaiueouiuiuiui"),
          cookiesFor(undefined)
        ),
        (error: unknown) => {
          const value = error as ErrorLike
          return value.status === 404 && value.body?.can_create === true
        }
      )
      assert.deepEqual(methods, ["article_view", "page_create_permission", "translate"])
    } finally {
      if (oldEnv === undefined) delete process.env.FRAMERAIL_ENV
      else process.env.FRAMERAIL_ENV = oldEnv
    }
  })

  test("local authoring leaves a denied or failed grant unchanged", async () => {
    const oldEnv = process.env.FRAMERAIL_ENV
    process.env.FRAMERAIL_ENV = "local"
    try {
      for (const result of [false, "throw"] as const) {
        const response = missingResponse({ can_create: false })
        client.request = async (method) => {
          if (method === "article_view") return response
          if (method === "translate") return {}
          if (method === "page_create_permission") {
            if (result === "throw") throw new Error("grant unavailable")
            return { can_create: false }
          }
          throw new Error(`Unexpected method ${method}`)
        }
        await assert.rejects(
          loadPage(
            "example",
            "",
            requestWithSite("scpaiueouiuiuiui"),
            cookiesFor(undefined)
          ),
          (error: unknown) => {
            const value = error as ErrorLike
            return value.status === 404 && value.body?.can_create === false
          }
        )
      }
    } finally {
      if (oldEnv === undefined) delete process.env.FRAMERAIL_ENV
      else process.env.FRAMERAIL_ENV = oldEnv
    }
  })

  test("page attribution identities enforce deletion and karma rules", () => {
    assert.equal(pageAttributionUserInfo(null), null)
    assert.equal(
      pageAttributionUserInfo({
        user_id: 1,
        user_type: "regular" as UserGetOutput["user_type"],
        name: null,
        slug: "x"
      }),
      null
    )
    assert.equal(
      pageAttributionUserInfo({
        user_id: 1,
        user_type: "regular" as UserGetOutput["user_type"],
        name: "X",
        slug: null
      }),
      null
    )
    assert.equal(
      pageAttributionUserInfo({
        user_id: 1,
        user_type: "wikidot",
        name: "Gone",
        slug: "gone",
        is_deleted: true
      }),
      null
    )
    assert.deepEqual(
      pageAttributionUserInfo({
        user_id: 2,
        user_type: "wikidot",
        name: "Imported",
        slug: "imported",
        karma: 4
      }),
      {
        "user-id": 2,
        "user-slug": "imported",
        "user-name": "Imported",
        "user-karma": 4,
        "user-avatar-data": "https://www.wikidot.com/avatar.php?userid=2&amp;size=small",
        "user-profile-url": "https://www.wikidot.com/user:info/imported"
      }
    )
    assert.equal(
      pageAttributionUserInfo({
        user_id: 3,
        user_type: "wikidot",
        name: "Odd",
        slug: "odd",
        karma: 5.5
      })?.["user-karma"],
      0
    )
    assert.equal(
      pageAttributionUserInfo({
        user_id: 5,
        user_type: "regular" as UserGetOutput["user_type"],
        name: "Deleted",
        slug: "deleted",
        deleted_at: "2025-01-01"
      }),
      null
    )
    assert.deepEqual(
      pageAttributionUserInfo({
        user_id: 4,
        user_type: "regular" as UserGetOutput["user_type"],
        name: "Member",
        slug: "member",
        deleted_at: null
      }),
      {
        "user-id": 4,
        "user-slug": "member",
        "user-name": "Member",
        "user-karma": 0,
        "user-avatar-data": "",
        "user-profile-url": "/-/user/member"
      }
    )
  })

  test("attribution display resolution deduplicates users and isolates lookup failures", async () => {
    const calls: number[] = []
    client.request = async (method, params) => {
      assert.equal(method, "user_get")
      const userId = (params as { user: number }).user
      calls.push(userId)
      if (userId === 9) throw new Error("lookup failed")
      return {
        user_id: userId,
        user_type: "regular" as UserGetOutput["user_type"],
        name: "Author",
        slug: "author",
        deleted_at: null
      }
    }
    const displays = await resolvePageAttributionDisplays([
      {
        relation_id: 1,
        page_id: 2,
        user_id: 8,
        created_by: -1,
        created_at: "2025-01-01T00:00:00Z",
        overwritten_by: null,
        overwritten_at: null,
        deleted_by: null,
        deleted_at: null,
        metadata: {
          attribution_type: "author" as PageAttributionKind,
          attribution_date: "2025-01-01"
        }
      },
      {
        relation_id: 2,
        page_id: 2,
        user_id: 8,
        created_by: -1,
        created_at: "2025-01-02T00:00:00Z",
        overwritten_by: null,
        overwritten_at: null,
        deleted_by: null,
        deleted_at: null,
        metadata: {
          attribution_type: "translator" as PageAttributionKind,
          attribution_date: "2025-01-02"
        }
      },
      {
        relation_id: 3,
        page_id: 2,
        user_id: 9,
        created_by: -1,
        created_at: "2025-01-03T00:00:00Z",
        overwritten_by: null,
        overwritten_at: null,
        deleted_by: null,
        deleted_at: null,
        metadata: {
          attribution_type: "maintainer" as PageAttributionKind,
          attribution_date: "2025-01-03"
        }
      }
    ])
    assert.deepEqual(calls.sort(), [8, 9])
    assert.equal(displays[0].user?.["user-name"], "Author")
    assert.equal(displays[1].user?.["user-name"], "Author")
    assert.equal(displays[2].user, null)
    assert.deepEqual(await resolvePageAttributionDisplays([]), [])
  })
})
