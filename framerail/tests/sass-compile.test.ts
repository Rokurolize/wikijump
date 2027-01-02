import assert from "node:assert/strict"
import childProcess, { ChildProcess } from "node:child_process"
import fs from "node:fs"
import test from "node:test"
import {
  MAX_SASS_ERROR_BYTES,
  MAX_SASS_OUTPUT_BYTES
} from "../src/lib/server/sass-compile-protocol.ts"

import {
  compileSassSource,
  MAX_SASS_CACHE_ENTRIES,
  MAX_SASS_COMPILES_PER_CLIENT,
  SASS_COMPILE_TIMEOUT_MS,
  MAX_TRACKED_SASS_CLIENTS,
  MAX_SASS_SOURCE_BYTES,
  SASS_CLIENT_RATE_WINDOW_MS,
  SASS_CACHE_TTL_MS,
  sassClientRateLimitResult
} from "../src/lib/server/sass-compile.ts"

test("compiles SCSS variables, nesting, and compressed output", async () => {
  const result = await compileSassSource({
    source: "$accent: #b01; .box { a { color: $accent; } }",
    style: "compressed"
  })
  assert.equal(result.ok, true)
  if (result.ok) {
    assert.equal(result.css.trim(), ".box a{color:#b01}")
  }
})

test("compiles indented Sass syntax", async () => {
  const result = await compileSassSource({
    source: "$fg: #222\n.card\n  color: $fg\n",
    syntax: "indented",
    style: "compressed"
  })
  assert.equal(result.ok, true)
  if (result.ok) {
    assert.equal(result.css.trim(), ".card{color:#222}")
  }
})

test("reports syntax errors with line and column metadata", async () => {
  const result = await compileSassSource({
    source: ".broken { color: ; }"
  })
  assert.equal(result.ok, false)
  if (!result.ok) {
    assert.equal(result.status, 400)
    assert.ok(result.error.length > 0)
    assert.equal(typeof result.line, "number")
  }
})

test("blocks filesystem imports and oversized inputs", async () => {
  assert.deepEqual(await compileSassSource({ source: null as unknown as string }), {
    ok: false,
    status: 400,
    error: "Sass source must be a string."
  })
  const importResult = await compileSassSource({
    source: '@use "nonexistent-local-file";'
  })
  assert.equal(importResult.ok, false)
  assert.match(importResult.error, /imports are not permitted/u)

  const hugeResult = await compileSassSource({
    source: "a".repeat(MAX_SASS_SOURCE_BYTES + 1)
  })
  assert.equal(hugeResult.ok, false)
  if (!hugeResult.ok) {
    assert.equal(hugeResult.status, 413)
  }
})

test("reuses cache entries, expires them and evicts the oldest entry", async ({
  mock
}) => {
  const source = ".cache-hit { color: red; }"
  const first = await compileSassSource({ source })
  assert.equal(first.ok, true)
  assert.equal(await compileSassSource({ source }), first)
  const now = Date.now()
  mock.method(Date, "now", () => now + SASS_CACHE_TTL_MS + 1)
  const renewed = await compileSassSource({ source })
  assert.deepEqual(renewed, first)
  assert.notEqual(renewed, first)
  for (let index = 0; index < MAX_SASS_CACHE_ENTRIES; index += 1) {
    const result = await compileSassSource({
      source: `.cache-${index} { order: ${index}; }`
    })
    assert.equal(result.ok, true)
  }
  const recompiled = await compileSassSource({ source })
  assert.deepEqual(recompiled, renewed)
  assert.notEqual(recompiled, renewed)
})

test("allows cache hits but rejects concurrent cold compiles", async () => {
  const cached = { source: ".cached { color: red; }" }
  const first = await compileSassSource(cached)
  assert.equal(first.ok, true)
  const pending = compileSassSource({ source: ".busy { color: red; }" })
  assert.equal(await compileSassSource(cached), first)
  assert.deepEqual(await compileSassSource({ source: ".overloaded { color: red; }" }), {
    ok: false,
    status: 503,
    error: "Sass compiler is busy. Please retry shortly."
  })
  assert.equal((await pending).ok, true)
})

test("rejects CSS output over the byte cap", async () => {
  const result = await compileSassSource({
    source: `@for $i from 1 through 250 { .item-#{$i} { font-family: "${"x".repeat(9000)}"; } }`,
    style: "compressed"
  })
  assert.equal(result.ok, false)
  if (!result.ok) {
    assert.equal(result.status, 413)
    assert.match(result.error, /Sass output exceeds maximum size/u)
  }
})

test("rate limits each Sass client within a bounded window", () => {
  const clientId = "sass-rate-limit-test-client"
  const now = 1_000
  for (let index = 0; index < MAX_SASS_COMPILES_PER_CLIENT; index += 1) {
    assert.equal(sassClientRateLimitResult(clientId, now), undefined)
  }
  assert.deepEqual(sassClientRateLimitResult(clientId, now), {
    ok: false,
    status: 429,
    error: "Sass compilation rate limit exceeded. Please retry shortly."
  })
  assert.equal(
    sassClientRateLimitResult(clientId, now + SASS_CLIENT_RATE_WINDOW_MS),
    undefined
  )
})

test("bounds the client map and evicts the oldest window", () => {
  for (let i = 0; i < MAX_SASS_COMPILES_PER_CLIENT; i++) {
    sassClientRateLimitResult("oldest", 10)
  }
  assert.equal(sassClientRateLimitResult("oldest", 10)?.status, 429)
  for (let i = 0; i < MAX_TRACKED_SASS_CLIENTS; i++) {
    sassClientRateLimitResult(`client-${i}`, 10)
  }
  assert.equal(sassClientRateLimitResult("oldest", 10), undefined)
})

const request = { source: ".worker { color: red; }" }
const unavailable = {
  ok: false,
  status: 503,
  error: "Sass compilation exceeded its resource limits."
}

test("handles missing workers and failed forks", async ({ mock }) => {
  const missing = mock.method(fs, "existsSync", () => false)
  assert.deepEqual(await compileSassSource(request), unavailable)
  missing.mock.restore()
  mock.method(childProcess, "fork", () => {
    throw new Error("spawn failed")
  })
  assert.deepEqual(await compileSassSource(request), unavailable)
})

test("kills a timed-out worker and keeps its slot until close", async ({ mock }) => {
  const child = new ChildProcess()
  const kill = mock.method(child, "kill", () => true)
  child.send = () => true
  mock.method(childProcess, "fork", () => child)
  mock.timers.enable({ apis: ["setTimeout"] })
  const pending = compileSassSource(request)
  mock.timers.tick(SASS_COMPILE_TIMEOUT_MS)
  assert.deepEqual(kill.mock.calls[0].arguments, ["SIGKILL"])
  assert.deepEqual(await compileSassSource(request), {
    ok: false,
    status: 503,
    error: "Sass compiler is busy. Please retry shortly."
  })
  child.emit("close", null, "SIGKILL")
  assert.deepEqual(await pending, unavailable)
})

test("handles failed IPC and invalid replies without caching them", async ({ mock }) => {
  const child = new ChildProcess()
  mock.method(childProcess, "fork", () => child)
  const kill = mock.method(child, "kill", () => true)
  const send = mock.fn(() => true)
  child.send = send
  send.mock.mockImplementationOnce(() => {
    throw new Error("closed channel")
  })
  const failed = compileSassSource(request)
  assert.equal(kill.mock.callCount(), 1)
  child.emit("close", 1)
  assert.deepEqual(await failed, unavailable)
  const errored = compileSassSource(request)
  child.emit("error", new Error("IPC failed"))
  child.emit("close", 1)
  assert.deepEqual(await errored, unavailable)
  for (const message of [
    null,
    { ok: false, status: 400, error: "x".repeat(MAX_SASS_ERROR_BYTES + 1) },
    {
      ok: true,
      syntax: "scss",
      style: "expanded",
      css: "x".repeat(MAX_SASS_OUTPUT_BYTES + 1)
    }
  ]) {
    const pending = compileSassSource(request)
    child.emit("message", message)
    child.emit("close", 0)
    assert.deepEqual(await pending, unavailable)
  }
})

test("bounds multibyte diagnostics before returning them to the parent", async () => {
  const result = await compileSassSource({ source: `@error "${"界".repeat(3000)}";` })
  assert.equal(result.ok, false)
  assert.equal(result.status, 400)
  assert.equal(result.error, "Sass diagnostic exceeds maximum size.")
  assert.equal(result.line, 1)
})
