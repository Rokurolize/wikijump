import { strict as assert } from "node:assert"
import { createHash } from "node:crypto"
import type { IncomingMessage } from "node:http"
import test from "node:test"

import {
  containsCspNonce,
  renewCspNonce,
  replaceCspNonceWithScriptHashes
} from "../../src/lib/server/cache/article-response/entry.ts"
import type { CachedArticleResponseEntry } from "../../src/lib/server/cache/article-response/entry.ts"
import { renewArticleResponseFastPathNonce } from "../../article-response-fast-path.ts"

const STORED_NONCE = "QpQiIhnXH4Dlj6zeDbCNMg=="
const FRESH_NONCE = "1wzsxCSD7Z7iuHv09jC4Yg=="
const scriptHash = (script: string) =>
  createHash("sha256").update(script, "utf8").digest("base64")

const storedEntry = (): CachedArticleResponseEntry => ({
  status: 200,
  headers: [
    ["content-type", "text/html; charset=utf-8"],
    ["content-security-policy", `script-src 'self' 'nonce-${STORED_NONCE}'`]
  ],
  body: `<html><script nonce="${STORED_NONCE}">a()</script><style nonce="${STORED_NONCE}"></style></html>`
})

test("renewCspNonce replaces the header and every inline nonce with one fresh value", () => {
  const original = storedEntry()
  const renewed = renewCspNonce(original, FRESH_NONCE)

  assert.equal(renewed.headers[1][1], `script-src 'self' 'nonce-${FRESH_NONCE}'`)
  assert.equal(
    renewed.body,
    `<html><script nonce="${FRESH_NONCE}">a()</script><style nonce="${FRESH_NONCE}"></style></html>`
  )
  assert.equal(
    original.body.includes(STORED_NONCE),
    true,
    "input entry must not be mutated"
  )
})

test("renewCspNonce leaves an entry without a nonce unchanged", () => {
  const plain: CachedArticleResponseEntry = {
    status: 200,
    headers: [["content-type", "text/html"]],
    body: "<p>x</p>"
  }
  assert.equal(containsCspNonce(plain), false)
  assert.equal(renewCspNonce(plain, FRESH_NONCE), plain)
})

test("replaceCspNonceWithScriptHashes authorizes the exact cached inline script", () => {
  const original = storedEntry()
  const converted = replaceCspNonceWithScriptHashes(original)

  assert.ok(converted)
  assert.equal(converted.headers[1][1], `script-src 'self' 'sha256-${scriptHash("a()")}'`)
  assert.equal(converted.body, original.body, "hash conversion must not rewrite the body")
  assert.equal(
    original.headers[1][1],
    `script-src 'self' 'nonce-${STORED_NONCE}'`,
    "input entry must not be mutated"
  )
})

test("replaceCspNonceWithScriptHashes rejects markup it cannot prove immutable", () => {
  const unclosed = {
    ...storedEntry(),
    body: `<html><script nonce="${STORED_NONCE}">a()`
  }
  assert.equal(replaceCspNonceWithScriptHashes(unclosed), null)

  const missingScript = {
    ...storedEntry(),
    body: `<html nonce="${STORED_NONCE}"></html>`
  }
  assert.equal(replaceCspNonceWithScriptHashes(missingScript), null)

  const withPolicy = (policy: string) => ({
    ...storedEntry(),
    headers: [
      ["content-type", "text/html"],
      ["content-security-policy", policy]
    ] as [string, string][]
  })
  assert.equal(replaceCspNonceWithScriptHashes(withPolicy("script-src 'self'")), null)
  assert.equal(
    replaceCspNonceWithScriptHashes(withPolicy(`style-src 'nonce-${STORED_NONCE}'`)),
    null
  )
  assert.equal(
    replaceCspNonceWithScriptHashes(
      withPolicy(`script-src 'self'; style-src 'nonce-${STORED_NONCE}'`)
    ),
    null
  )

  const elementDirective = {
    ...storedEntry(),
    headers: [
      ["content-type", "text/html"],
      [
        "content-security-policy",
        `script-src 'self' 'nonce-${STORED_NONCE}'; script-src-elem 'self'`
      ]
    ] as [string, string][]
  }
  assert.equal(replaceCspNonceWithScriptHashes(elementDirective), null)

  const strictDynamic = {
    ...storedEntry(),
    headers: [
      ["content-type", "text/html"],
      [
        "content-security-policy",
        `script-src 'self' 'strict-dynamic' 'nonce-${STORED_NONCE}'`
      ]
    ] as [string, string][]
  }
  assert.equal(replaceCspNonceWithScriptHashes(strictDynamic), null)
})

test("a fast-path hit serves hash-authorized immutable replay bytes", async () => {
  const request = { url: "/scp-744", headers: {} } as unknown as IncomingMessage
  const original = storedEntry()
  const replay = await renewArticleResponseFastPathNonce(request, {
    ...original,
    bodyBuffer: Buffer.from(original.body, "utf8")
  })

  const header = replay!.headers.find(([name]) => name === "content-security-policy")![1]
  const body = replay!.bodyBuffer!.toString("utf8")

  assert.equal(header, `script-src 'self' 'sha256-${scriptHash("a()")}'`)
  assert.equal(body, original.body, "the immutable hit must not rewrite nonce attributes")
  assert.equal(
    await renewArticleResponseFastPathNonce(request, replay),
    replay,
    "a prepared immutable hit must be reusable without renewal"
  )
})

test("a fast-path hit renews the nonce when hash conversion cannot prove the scripts", async () => {
  const entry: CachedArticleResponseEntry = {
    ...storedEntry(),
    body: `<html><script nonce="${STORED_NONCE}">a()`
  }
  const replay = await renewArticleResponseFastPathNonce(
    { url: "/scp-744", headers: {} } as unknown as IncomingMessage,
    { ...entry }
  )

  const header = replay!.headers.find(([name]) => name === "content-security-policy")![1]
  const body = replay!.bodyBuffer!.toString("utf8")
  const headerNonce = /'nonce-([^']+)'/u.exec(header)![1]
  const bodyNonce = /nonce="([^"]+)"/u.exec(body)![1]

  assert.notEqual(headerNonce, STORED_NONCE)
  assert.equal(headerNonce, bodyNonce, "header and body must carry the same fresh nonce")
  assert.equal(
    body.includes(STORED_NONCE),
    false,
    "the stored nonce must not be replayed"
  )
})

test("a fast-path hit returns malformed replay candidates unchanged", async () => {
  const request = { url: "/scp-744", headers: {} } as unknown as IncomingMessage

  assert.equal(await renewArticleResponseFastPathNonce(request, null), null)
  const missingHeaders = { status: 200, body: "x" }
  assert.equal(
    await renewArticleResponseFastPathNonce(
      request,
      missingHeaders as unknown as Parameters<typeof renewArticleResponseFastPathNonce>[1]
    ),
    missingHeaders
  )
  const wrongStatus = { status: "200", headers: [], body: "x" }
  assert.equal(
    await renewArticleResponseFastPathNonce(
      request,
      wrongStatus as unknown as Parameters<typeof renewArticleResponseFastPathNonce>[1]
    ),
    wrongStatus
  )
})

test("a fast-path hit without a nonce keeps its entry unchanged", async () => {
  const entry: CachedArticleResponseEntry = {
    status: 200,
    headers: [["content-type", "text/css"]],
    body: "a{}"
  }
  assert.equal(
    await renewArticleResponseFastPathNonce(
      { url: "/a.css", headers: {} } as unknown as IncomingMessage,
      entry
    ),
    entry
  )
})
