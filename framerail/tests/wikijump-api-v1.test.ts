import { strict as assert } from "node:assert"
import test from "node:test"

import {
  WIKIJUMP_API_VERSION,
  buildApiV1Index,
  buildApiV1IndexResponse,
  buildApiV1TeapotResponse,
  parsePositiveIntId
} from "../src/lib/server/wikijump-api-v1.ts"

test("builds Wikijump API v1 index metadata", () => {
  const index = buildApiV1Index()
  assert.equal(index.version, WIKIJUMP_API_VERSION)
  assert.equal(index.status, "ok")
  assert.equal(index.endpoints.teapot, "/api/v1/teapot")
  assert.equal(index.endpoints.forumPostSource, "/api/v1/forum/posts/{id}/source")
})

test("builds the deterministic Wikijump API v1 index response", async () => {
  const response = buildApiV1IndexResponse()
  assert.equal(response.status, 200)
  assert.equal(response.headers.get("content-type"), "application/json")
  const body = await response.text()
  assert.equal(body, JSON.stringify(buildApiV1Index()))
  assert.equal(response.headers.get("content-length"), Buffer.byteLength(body).toString())
})

test("builds HTTP 418 teapot API JSON response", async () => {
  const response = buildApiV1TeapotResponse()
  assert.equal(response.status, 418)
  assert.equal(response.headers.get("content-type"), "application/json; charset=utf-8")
  const body = (await response.json()) as { status: number; error: string }
  assert.equal(body.status, 418)
  assert.equal(body.error, "I'm a teapot")
})

test("validates positive integer API resource IDs", () => {
  assert.equal(parsePositiveIntId("42"), 42)
  assert.equal(parsePositiveIntId("0"), null)
  assert.equal(parsePositiveIntId("-1"), null)
  assert.equal(parsePositiveIntId("abc"), null)
  assert.equal(parsePositiveIntId(undefined), null)
})
