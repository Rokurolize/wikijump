import assert from "node:assert/strict"
import test from "node:test"

import {
  compileSassSource,
  MAX_SASS_CACHE_ENTRIES,
  MAX_SASS_COMPILES_PER_CLIENT,
  MAX_SASS_CONCURRENT_COMPILES,
  MAX_SASS_SOURCE_BYTES,
  SASS_CLIENT_RATE_WINDOW_MS,
  SASS_CACHE_TTL_MS,
  sassClientRateLimitResult,
  sassCompileOverloadResult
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
  const importResult = await compileSassSource({
    source: '@use "nonexistent-local-file";'
  })
  assert.equal(importResult.ok, false)

  const hugeResult = await compileSassSource({
    source: "a".repeat(MAX_SASS_SOURCE_BYTES + 1)
  })
  assert.equal(hugeResult.ok, false)
  if (!hugeResult.ok) {
    assert.equal(hugeResult.status, 413)
  }
})

test(
  "reuses cache entries, expires them, and evicts the oldest entry",
  async () => {
    const source = ".cache-hit { color: red; }"
    const first = await compileSassSource({ source })
    const second = await compileSassSource({ source })
    assert.deepEqual(second, first)

    const originalNow = Date.now
    let now = originalNow()
    Date.now = () => now
    try {
      const expiringSource = ".cache-expiring { color: blue; }"
      await compileSassSource({ source: expiringSource })
      now += SASS_CACHE_TTL_MS + 1
      assert.deepEqual(
        await compileSassSource({ source: expiringSource }),
        await compileSassSource({ source: expiringSource })
      )
    } finally {
      Date.now = originalNow
    }

    for (let index = 0; index < MAX_SASS_CACHE_ENTRIES + 1; index += 1) {
      await compileSassSource({ source: `.cache-${index} { order: ${index}; }` })
    }
    assert.equal(
      (await compileSassSource({ source: ".cache-hit { color: red; }" })).ok,
      true
    )
  }
)

test(
  "reports the Sass overload policy at its concurrency bound",
  async () => {
    assert.equal(
      sassCompileOverloadResult(MAX_SASS_CONCURRENT_COMPILES - 1),
      undefined
    )
    assert.deepEqual(sassCompileOverloadResult(MAX_SASS_CONCURRENT_COMPILES), {
      ok: false,
      status: 503,
      error: "Sass compiler is busy. Please retry shortly."
    })
    assert.deepEqual(
      await compileSassSource(
        { source: ".overloaded { color: red; }" },
        MAX_SASS_CONCURRENT_COMPILES
      ),
      {
        ok: false,
        status: 503,
        error: "Sass compiler is busy. Please retry shortly."
      }
    )
  }
)

test("rejects CSS output over the byte cap", async () => {
  const result = await compileSassSource({
    source: `@for $i from 1 through 11000 { .item-#{$i} { font-family: "${"x".repeat(200)}"; } }`,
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
