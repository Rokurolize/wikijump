import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, before, beforeEach, describe, it } from "node:test"
import { pathToFileURL } from "node:url"

import { StringStream } from "@codemirror/streamparser"
import type { Cookies } from "@sveltejs/kit"

import {
  DEEPWELL_FILTER_VIOLATION,
  DEEPWELL_FORUM_DISABLED,
  DEEPWELL_INVALID_AUTHENTICATION,
  DEEPWELL_INVALID_REGISTRATION_CHALLENGE,
  DEEPWELL_LOCALE_MESSAGE_MISSING,
  DEEPWELL_MESSAGE_DELETED,
  DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT,
  DEEPWELL_MESSAGE_DRAFT_NOT_FOUND,
  DEEPWELL_MESSAGE_NOT_FOUND,
  DEEPWELL_NOT_AUTHENTICATED,
  DEEPWELL_NOT_LATEST_REVISION_ID,
  DEEPWELL_PAGE_EDIT_LOCK_CONFLICT,
  DEEPWELL_PAGE_EDIT_LOCK_MISSING,
  DEEPWELL_PAGE_HOLD_ACTIVE,
  DEEPWELL_PAGE_NOT_FOUND,
  DEEPWELL_PERMISSION_DENIED,
  DEEPWELL_RATE_LIMITED,
  DEEPWELL_ROLE_REVISION_CONFLICT,
  DEEPWELL_SESSION_INVALID,
  DEEPWELL_SITE_NOT_FOUND,
  DEEPWELL_USER_BLOCKED_USER,
  DEEPWELL_USER_CONTACT_TARGET_UNAVAILABLE,
  DEEPWELL_USER_EXISTS,
  DEEPWELL_USER_REVISION_CONFLICT,
  isForumDisabledError,
  isInvalidAuthenticationError,
  isInvalidRegistrationChallengeError,
  isInvalidSessionTokenError,
  isMessageDeletedError,
  isMessageDraftAlreadySentError,
  isMessageNotFoundError,
  isMissingLocaleMessageError,
  isNotAuthenticatedError,
  isNotLatestRevisionIdError,
  isPageEditLockConflictError,
  isPageEditLockMissingError,
  isPageHoldActiveError,
  isPageNotFoundError,
  isPermissionDeniedError,
  isRateLimitedError,
  isRoleRevisionConflictError,
  isSiteNotFoundError,
  isUserBlockedUserError,
  isUserContactTargetUnavailableError,
  isUserExistsError,
  isUserRevisionConflictError,
  messageDraftAlreadySentRecordId,
  stripPrivateDeepwellErrorData
} from "../src/lib/server/deepwell/public-error.ts"
import { ftmlLanguage } from "../src/lib/editor/sheaf/ftml-language.ts"

type SessionCookieModule = typeof import("../src/lib/server/auth/session-cookie.ts")

const sourceLibUrl = pathToFileURL(new URL("../src/lib/", import.meta.url).pathname)

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith("$lib/")) {
      const target = new URL(
        /\.[a-zA-Z0-9]+$/.test(specifier)
          ? specifier.slice(5)
          : `${specifier.slice(5)}.ts`,
        sourceLibUrl
      )
      return { shortCircuit: true, url: target.href }
    }
    if (specifier.startsWith(".") && context.parentURL?.includes("/framerail/src/lib/")) {
      const target = new URL(
        /\.[a-zA-Z0-9]+$/.test(specifier) ? specifier : `${specifier}.ts`,
        context.parentURL
      )
      return { shortCircuit: true, url: target.href }
    }
    return nextResolve(specifier, context)
  }
})

type CookieOperation = {
  kind: "set" | "delete"
  name: string
  value?: string
  options: Record<string, unknown>
}

describe("session cookie coverage", () => {
  let sessionCookie: SessionCookieModule
  let previousFramerailEnvironment: string | undefined
  let previousNodeEnvironment: string | undefined
  let jar: Map<string, string>
  let operations: CookieOperation[]

  const makeCookies = (): Cookies =>
    ({
      get: (name: string) => jar.get(name),
      set: (name: string, value: string, options: Record<string, unknown>) => {
        operations.push({ kind: "set", name, value, options })
        jar.set(name, value)
      },
      delete: (name: string, options: Record<string, unknown>) => {
        operations.push({ kind: "delete", name, options })
        jar.delete(name)
      }
    }) as unknown as Cookies

  before(async () => {
    previousFramerailEnvironment = process.env.FRAMERAIL_ENV
    previousNodeEnvironment = process.env.NODE_ENV
    process.env.FRAMERAIL_ENV = "local"
    process.env.NODE_ENV = "development"
    sessionCookie =
      (await import("../src/lib/server/auth/session-cookie.ts")) as SessionCookieModule
  })

  beforeEach(() => {
    jar = new Map()
    operations = []
  })

  after(async () => {
    if (previousFramerailEnvironment === undefined) delete process.env.FRAMERAIL_ENV
    else process.env.FRAMERAIL_ENV = previousFramerailEnvironment
    if (previousNodeEnvironment === undefined) delete process.env.NODE_ENV
    else process.env.NODE_ENV = previousNodeEnvironment
  })

  it("resolves cookie domains, base options, and malformed URLs", () => {
    assert.equal(
      sessionCookie.sessionCookieDomain("https://scp.wikijump.localhost/page", "local"),
      "wikijump.localhost"
    )
    assert.equal(
      sessionCookie.sessionCookieDomain("https://other.example/page", "local"),
      undefined
    )
    assert.equal(sessionCookie.sessionCookieDomain("not a URL", "local"), undefined)

    assert.deepEqual(
      sessionCookie.sessionCookieOptions("https://scp.wikijump.localhost/page"),
      {
        path: "/",
        httpOnly: true,
        secure: true,
        sameSite: "lax",
        domain: "wikijump.localhost"
      }
    )
    assert.deepEqual(sessionCookie.sessionCookieOptions("https://other.example/page"), {
      path: "/",
      httpOnly: true,
      secure: true,
      sameSite: "lax"
    })
  })

  it("sets both session cookies with shared expiry options", () => {
    const expiresAt = "2030-01-02T03:04:05.000Z"
    sessionCookie.setSessionCookie(
      makeCookies(),
      "token",
      expiresAt,
      "https://scp.wikijump.localhost/"
    )

    assert.equal(operations.length, 2)
    assert.deepEqual(
      operations.map(({ kind, name, value, options }) => ({
        kind,
        name,
        value,
        options
      })),
      [
        {
          kind: "set",
          name: "wikijump_token",
          value: "token",
          options: {
            path: "/",
            httpOnly: true,
            secure: true,
            sameSite: "lax",
            domain: "wikijump.localhost",
            expires: new Date(expiresAt)
          }
        },
        {
          kind: "set",
          name: "wikijump_token_expiry",
          value: expiresAt,
          options: {
            path: "/",
            httpOnly: true,
            secure: true,
            sameSite: "lax",
            domain: "wikijump.localhost",
            expires: new Date(expiresAt)
          }
        }
      ]
    )
  })

  it("refreshes only future expiries whose companion is absent or stale", () => {
    const expiresAt = "2030-01-02T03:04:05.000Z"
    const expiry = Date.parse(expiresAt)
    assert.equal(
      sessionCookie.refreshedSessionCookieExpiry(expiresAt, expiry - 1),
      expiresAt
    )
    assert.equal(sessionCookie.refreshedSessionCookieExpiry(expiresAt, expiry), undefined)
    assert.equal(sessionCookie.refreshedSessionCookieExpiry("invalid", expiry), undefined)

    const cookies = makeCookies()
    sessionCookie.refreshSessionCookie(
      cookies,
      "token",
      expiresAt,
      "https://other.example/"
    )
    assert.equal(operations.filter(({ kind }) => kind === "set").length, 2)

    operations = []
    jar.set("wikijump_token_expiry", expiresAt)
    sessionCookie.refreshSessionCookie(
      cookies,
      "token",
      expiresAt,
      "https://other.example/"
    )
    assert.deepEqual(operations, [])

    operations = []
    jar.set("wikijump_token_expiry", "2030-01-01T00:00:00.000Z")
    sessionCookie.refreshSessionCookie(
      cookies,
      "token",
      expiresAt,
      "https://other.example/"
    )
    assert.equal(operations.filter(({ kind }) => kind === "set").length, 2)

    operations = []
    sessionCookie.refreshSessionCookie(
      cookies,
      "token",
      "2000-01-01T00:00:00.000Z",
      "https://other.example/"
    )
    assert.deepEqual(operations, [])
  })

  it("deletes shared-domain and host-only cookie pairs", () => {
    const cookies = makeCookies()
    sessionCookie.deleteSessionCookie(cookies, "https://scp.wikijump.localhost/")
    assert.deepEqual(
      operations.map(({ kind, name, options }) => ({ kind, name, options })),
      [
        {
          kind: "delete",
          name: "wikijump_token",
          options: {
            path: "/",
            httpOnly: true,
            secure: true,
            sameSite: "lax",
            domain: "wikijump.localhost"
          }
        },
        {
          kind: "delete",
          name: "wikijump_token_expiry",
          options: {
            path: "/",
            httpOnly: true,
            secure: true,
            sameSite: "lax",
            domain: "wikijump.localhost"
          }
        },
        {
          kind: "delete",
          name: "wikijump_token",
          options: { path: "/", httpOnly: true, secure: true, sameSite: "lax" }
        },
        {
          kind: "delete",
          name: "wikijump_token_expiry",
          options: { path: "/", httpOnly: true, secure: true, sameSite: "lax" }
        }
      ]
    )

    operations = []
    sessionCookie.deleteSessionCookie(cookies, "https://other.example/")
    assert.equal(operations.length, 2)
    assert.ok(operations.every(({ options }) => !("domain" in options)))
  })
})

describe("Deepwell public-error coverage", () => {
  it("recognizes every exported error code and rejects nonmatching values", () => {
    const predicates: [number, (error: unknown) => boolean][] = [
      [DEEPWELL_FORUM_DISABLED, isForumDisabledError],
      [DEEPWELL_USER_EXISTS, isUserExistsError],
      [DEEPWELL_INVALID_REGISTRATION_CHALLENGE, isInvalidRegistrationChallengeError],
      [DEEPWELL_RATE_LIMITED, isRateLimitedError],
      [DEEPWELL_NOT_LATEST_REVISION_ID, isNotLatestRevisionIdError],
      [DEEPWELL_PAGE_EDIT_LOCK_CONFLICT, isPageEditLockConflictError],
      [DEEPWELL_PAGE_EDIT_LOCK_MISSING, isPageEditLockMissingError],
      [DEEPWELL_USER_REVISION_CONFLICT, isUserRevisionConflictError],
      [DEEPWELL_USER_CONTACT_TARGET_UNAVAILABLE, isUserContactTargetUnavailableError],
      [DEEPWELL_USER_BLOCKED_USER, isUserBlockedUserError],
      [DEEPWELL_ROLE_REVISION_CONFLICT, isRoleRevisionConflictError],
      [DEEPWELL_LOCALE_MESSAGE_MISSING, isMissingLocaleMessageError],
      [DEEPWELL_INVALID_AUTHENTICATION, isInvalidAuthenticationError],
      [DEEPWELL_SESSION_INVALID, isInvalidSessionTokenError],
      [DEEPWELL_NOT_AUTHENTICATED, isNotAuthenticatedError],
      [DEEPWELL_PERMISSION_DENIED, isPermissionDeniedError],
      [DEEPWELL_MESSAGE_DELETED, isMessageDeletedError],
      [DEEPWELL_SITE_NOT_FOUND, isSiteNotFoundError],
      [DEEPWELL_PAGE_NOT_FOUND, isPageNotFoundError],
      [DEEPWELL_PAGE_HOLD_ACTIVE, isPageHoldActiveError]
    ]

    for (const [code, predicate] of predicates) {
      assert.equal(predicate({ code }), true, `code ${code}`)
      assert.equal(predicate({ code: code + 1 }), false, `wrong code ${code}`)
      assert.equal(predicate({}), false, `missing code ${code}`)
      assert.equal(predicate(null), false, `null ${code}`)
      assert.equal(predicate("error"), false, `primitive ${code}`)
    }

    assert.equal(isMessageNotFoundError({ code: DEEPWELL_MESSAGE_NOT_FOUND }), true)
    assert.equal(isMessageNotFoundError({ code: DEEPWELL_MESSAGE_DRAFT_NOT_FOUND }), true)
    assert.equal(isMessageNotFoundError({ code: DEEPWELL_MESSAGE_DELETED }), false)
    assert.equal(
      isMessageDraftAlreadySentError({ code: DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT }),
      true
    )
    assert.equal(
      isMessageDraftAlreadySentError({ code: DEEPWELL_MESSAGE_DRAFT_NOT_FOUND }),
      false
    )
    assert.equal(isMessageDraftAlreadySentError(null), false)
  })

  it("removes private structured data while preserving public and unrelated responses", () => {
    const privateResponse = {
      error: {
        code: DEEPWELL_FILTER_VIOLATION,
        message: "bad",
        data: { trace: "secret" }
      }
    }
    const sanitized = stripPrivateDeepwellErrorData(privateResponse)
    assert.deepEqual(sanitized, {
      error: { code: DEEPWELL_FILTER_VIOLATION, message: "bad" }
    })
    assert.notEqual(sanitized, privateResponse)
    assert.deepEqual(privateResponse.error.data, { trace: "secret" })

    const publicResponses = [
      { error: { code: DEEPWELL_PAGE_HOLD_ACTIVE, data: { reason: "public" } } },
      { error: { code: DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT, data: { extra: "public" } } },
      { error: { code: "not-number" } },
      { error: { code: DEEPWELL_FILTER_VIOLATION } },
      { error: null },
      { error: "not an error" },
      { error: [] },
      { result: { data: { secret: true } } }
    ]
    for (const response of publicResponses) {
      assert.equal(stripPrivateDeepwellErrorData(response), response)
    }

    const structuredData = [
      { error: { code: 1, data: ["private"] } },
      { error: { code: 2, data: 4 } },
      { error: { code: 3, data: false } },
      { error: { code: 4, data: null } }
    ]
    const sanitizedBatch = stripPrivateDeepwellErrorData([
      privateResponse,
      ...structuredData
    ])
    assert.equal("data" in sanitizedBatch[1]!.error!, false)
    assert.equal("data" in sanitizedBatch[4]!.error!, false)
    for (const value of [null, "raw", 7, false]) {
      assert.equal(stripPrivateDeepwellErrorData(value), value)
    }
  })

  it("extracts a draft record id from all supported extra shapes", () => {
    assert.equal(messageDraftAlreadySentRecordId({ code: 1 }), null)
    for (const data of [null, "text", 1, false]) {
      assert.equal(
        messageDraftAlreadySentRecordId({
          code: DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT,
          data
        }),
        null
      )
    }
    assert.equal(
      messageDraftAlreadySentRecordId({
        code: DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT,
        data: { extra: [{ record_id: "" }, null, { record_id: "record-7" }] }
      }),
      "record-7"
    )
    assert.equal(
      messageDraftAlreadySentRecordId({
        code: DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT,
        data: { extra: { record_id: "single" } }
      }),
      "single"
    )
    assert.equal(
      messageDraftAlreadySentRecordId({
        code: DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT,
        data: { extra: ["text", 1, { record_id: 4 }] }
      }),
      null
    )
  })
})

describe("FTML stream language coverage", () => {
  const parser = (
    ftmlLanguage as unknown as {
      streamParser: {
        startState: (indentUnit: number) => { inComment: boolean; inCodeBlock: boolean }
        token: (
          stream: StringStream,
          state: { inComment: boolean; inCodeBlock: boolean }
        ) => string | null
      }
    }
  ).streamParser

  const tokenize = (text: string, state = parser.startState(4)) => {
    const stream = new StringStream(text, 4, 4)
    const tokens: { text: string; style: string | null }[] = []
    while (!stream.eol()) {
      stream.start = stream.pos
      const style = parser.token(stream, state)
      assert.notEqual(
        stream.pos,
        stream.start,
        `tokenizer stalled at ${stream.pos} in ${text}`
      )
      tokens.push({ text: stream.current(), style })
    }
    return { state, tokens }
  }

  it("tokenizes line-start headings, quotes, lists, and inline constructs", () => {
    assert.equal(tokenize("+++ Heading").tokens[0]?.style, "heading")
    assert.equal(tokenize("> Quote").tokens[0]?.style, "quote")
    assert.equal(tokenize("  ## Item").tokens[0]?.style, "list")
    for (const [text, style] of [
      ["[[[Page|label]]]", "link"],
      ['[[div class="x"]]', "keyword"],
      ["@@raw@@", "literal"],
      ["**strong**", "strong"],
      ["//emphasis//", "emphasis"],
      ["{{expression}}", "monospace"]
    ] as const) {
      assert.equal(tokenize(text).tokens[0]?.style, style, text)
    }
    assert.equal(
      tokenize("plain text").tokens.every(({ style }) => style === null),
      true
    )
  })

  it("carries comment state across content and closes it", () => {
    const state = parser.startState(4)
    const opening = tokenize("[!--", state)
    assert.equal(opening.state.inComment, true)
    assert.equal(opening.tokens[0]?.style, "comment")
    assert.equal(tokenize("comment body", state).tokens[0]?.style, "comment")
    const closing = tokenize("--]", state)
    assert.equal(closing.state.inComment, false)
    assert.equal(closing.tokens[0]?.style, "comment")
  })

  it("carries code-block state and closes case-insensitively", () => {
    const state = parser.startState(4)
    assert.equal(tokenize("[[code language=rust]]", state).tokens[0]?.style, "keyword")
    assert.equal(state.inCodeBlock, true)
    assert.equal(tokenize("fn main() {}", state).tokens[0]?.style, "monospace")
    const closing = tokenize("[[/CODE]]", state)
    assert.equal(closing.tokens[0]?.style, "keyword")
    assert.equal(state.inCodeBlock, false)
  })
})
