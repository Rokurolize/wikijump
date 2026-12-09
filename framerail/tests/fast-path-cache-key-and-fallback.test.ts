import assert from "node:assert/strict"
import type { IncomingMessage, ServerResponse } from "node:http"
import test from "node:test"

import {
  createArticleResponseFastPathHandler,
  getArticleResponseFastPathRequest
} from "../article-response-fast-path.ts"
import { FALLBACK_LOCALE, limitLocalePreferences } from "../src/lib/locales.ts"
import { requestHostFromRequest } from "../src/lib/server/wikidot-request-info.ts"
import {
  REQUEST_HOST,
  SITE_ID,
  SITE_SLUG,
  createFastPathFixtureStore,
  fastPathHeaders
} from "./article-response-fast-path/helpers.ts"

const SIXTEEN_NON_EN_LOCALES = [
  "ja-JP",
  "fr-FR",
  "de-DE",
  "es-ES",
  "it-IT",
  "ko-KR",
  "pl-PL",
  "pt-BR",
  "ru-RU",
  "zh-CN",
  "zh-TW",
  "vi-VN",
  "uk-UA",
  "cs-CZ",
  "th-TH",
  "tr-TR"
]

const fakeRequest = (url: string, headers: Record<string, string>): IncomingMessage =>
  ({
    method: "GET",
    url,
    headers
  }) as unknown as IncomingMessage

test("fast-path caps backendLocales to 16 entries matching SSR getPreloadBackendLocales", () => {
  const req = fakeRequest("/scp-173", {
    host: "scp-wiki.example",
    "x-wikijump-site-id": "6000005",
    "x-wikijump-site-slug": "scp-wiki",
    "accept-language": SIXTEEN_NON_EN_LOCALES.join(", ")
  })

  const parsed = getArticleResponseFastPathRequest(req)
  assert.ok(parsed, "expected fast-path request to be eligible")

  const expectedBackendLocales = limitLocalePreferences(
    [...parsed.requestLocales, FALLBACK_LOCALE],
    [FALLBACK_LOCALE]
  )
  assert.equal(parsed.backendLocales.length, 16)
  assert.deepEqual(parsed.backendLocales, expectedBackendLocales)
})

test("fast-path host parsing matches SSR requestHostFromRequest including :80 and invalid-host rejection", () => {
  const defaultPortReq = fakeRequest("/scp-173", {
    host: "  SCP-WIKI.EXAMPLE:80  ",
    "x-wikijump-site-id": "6000005",
    "x-wikijump-site-slug": "scp-wiki"
  })
  const parsed = getArticleResponseFastPathRequest(defaultPortReq)
  assert.ok(parsed)
  assert.equal(
    parsed.requestHost,
    requestHostFromRequest(
      new Request("http://127.0.0.1:3000/scp-173", {
        headers: { host: "  SCP-WIKI.EXAMPLE:80  " }
      })
    )
  )

  for (const invalidHost of [
    "scp-wiki.example/evil",
    "user@scp-wiki.example",
    "scp-wiki.example:080"
  ]) {
    const invalidReq = fakeRequest("/scp-173", {
      host: invalidHost,
      "x-wikijump-site-id": "6000005",
      "x-wikijump-site-slug": "scp-wiki"
    })
    assert.equal(
      getArticleResponseFastPathRequest(invalidReq),
      null,
      `expected invalid host ${invalidHost} to fall back to SSR`
    )
  }
})

test("fast-path delegates to SvelteKit fallback handler when nonce renewal or replay throws", async () => {
  const { responseStore, tokenStore } = await createFastPathFixtureStore({
    headers: [
      ["content-type", "text/html; charset=utf-8"],
      ["content-security-policy", "script-src 'nonce-oldnonce123'"]
    ],
    body: '<!doctype html><html><body><script nonce="oldnonce123"></script></body></html>'
  })

  let fallbackCalled = 0
  const fastPath = createArticleResponseFastPathHandler({
    responseStore,
    tokenStore,
    handler: async (_req, res) => {
      fallbackCalled += 1
      res.statusCode = 500
      res.end("sveltekit-error-chrome")
    }
  })

  let urlReads = 0
  const req = {
    method: "GET",
    get url() {
      urlReads += 1
      // Succeed on initial candidate parse, throw inside renewArticleResponseFastPathNonce's new URL(...)
      if (urlReads > 1) return "http://[::1"
      return "/scp-173"
    },
    headers: {
      ...fastPathHeaders,
      host: REQUEST_HOST,
      "x-wikijump-site-id": String(SITE_ID),
      "x-wikijump-site-slug": SITE_SLUG
    }
  } as unknown as IncomingMessage

  let endedBody = ""
  const resState = {
    headersSent: false,
    writableEnded: false,
    statusCode: 200,
    setHeader() {},
    removeHeader() {},
    writeHead() {},
    end(chunk?: unknown) {
      endedBody = String(chunk ?? "")
      resState.writableEnded = true
    }
  }
  const res = resState as unknown as ServerResponse

  await fastPath(req, res)
  assert.equal(fallbackCalled, 1)
  assert.equal(endedBody, "sveltekit-error-chrome")
})
