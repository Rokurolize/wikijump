import assert from "node:assert/strict"
import test from "node:test"

import {
  canonicalizeRequestUrl,
  normalizeUrlPathname
} from "../src/lib/server/url-hygiene.ts"

test("normalizeUrlPathname collapses repeated slashes and strips trailing slashes", () => {
  assert.equal(normalizeUrlPathname("/"), "/")
  assert.equal(normalizeUrlPathname("///"), "/")
  assert.equal(normalizeUrlPathname("/scp-1000/"), "/scp-1000")
  assert.equal(normalizeUrlPathname("//scp-1000//"), "/scp-1000")
  assert.equal(normalizeUrlPathname("/scp-1000///offset//2/"), "/scp-1000/offset/2")
  assert.equal(normalizeUrlPathname("/scp-1000"), "/scp-1000")
})

test("canonicalizeRequestUrl returns 308 target for non-canonical GET/HEAD paths", () => {
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net/scp-1000/"), "GET"),
    "/scp-1000"
  )
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net//scp-1000//?a=1"), "HEAD"),
    "/scp-1000?a=1"
  )
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net/scp-1000"), "GET"),
    null
  )
  assert.equal(canonicalizeRequestUrl(new URL("https://scp-wiki.net/"), "GET"), null)
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net/scp-1000/"), "POST"),
    null
  )
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net/_app/immutable/a/"), "GET"),
    null
  )
})

test("canonicalizeRequestUrl respects allowSingleTrailingSlash while collapsing repeated slashes", () => {
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net/scp-002/"), "GET", {
      allowSingleTrailingSlash: true
    }),
    null
  )
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net/scp-002//"), "GET", {
      allowSingleTrailingSlash: true
    }),
    "/scp-002"
  )
  assert.equal(
    canonicalizeRequestUrl(new URL("https://scp-wiki.net//scp-002//?a=1"), "GET", {
      allowSingleTrailingSlash: true
    }),
    "/scp-002?a=1"
  )
})
