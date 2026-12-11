import assert from "node:assert/strict"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import test from "node:test"

import { verifyReleaseReadiness } from "../../scripts/check-release-readiness.mjs"
import { applyStaticSecurityHeaders } from "../src/lib/server/security-headers.ts"
import { buildApiV1Index } from "../src/lib/server/wikijump-api-v1.ts"

const REPO_ROOT = resolve(import.meta.dirname, "..", "..")

test("Release Stage 1, Stage 2, and unit-test assertion audit pass on this repository", () => {
  const report = verifyReleaseReadiness(REPO_ROOT)
  assert.equal(
    report.stage1Ok,
    true,
    `Stage 1 failures: ${JSON.stringify(report.failures)}`
  )
  assert.equal(
    report.stage2Ok,
    true,
    `Stage 2 failures: ${JSON.stringify(report.failures)}`
  )
  assert.equal(
    report.qualityOk,
    true,
    `Quality failures: ${JSON.stringify(report.failures)}`
  )
  assert.equal(report.ok, true)
  assert.ok(
    report.scannedUnitTests >= 50,
    "expected full Framerail unit-test suite to be audited"
  )
})

test("Release readiness gate fails closed when required files and locales are missing", () => {
  const emptyDir = mkdtempSync(join(tmpdir(), "wj-release-gate-"))
  try {
    const report = verifyReleaseReadiness(emptyDir)
    assert.equal(report.ok, false)
    assert.equal(report.stage1Ok, false)
    assert.equal(report.stage2Ok, false)
    assert.ok(report.failures.some((item) => item.check === "file"))
    assert.ok(report.failures.some((item) => item.check === "locale"))
  } finally {
    rmSync(emptyDir, { recursive: true, force: true })
  }
})

test("applyStaticSecurityHeaders enforces Stage 1 security headers across standard, prod, and token routes", () => {
  const prodResponse = new Response("ok")
  applyStaticSecurityHeaders(prodResponse, "/scp-173", "scp-wiki", "prod")
  assert.equal(prodResponse.headers.get("x-content-type-options"), "nosniff")
  assert.equal(prodResponse.headers.get("x-frame-options"), "DENY")
  assert.equal(prodResponse.headers.get("cross-origin-opener-policy"), "same-origin")
  assert.equal(prodResponse.headers.get("cross-origin-embedder-policy"), "credentialless")
  assert.equal(
    prodResponse.headers.get("referrer-policy"),
    "strict-origin-when-cross-origin"
  )
  assert.equal(
    prodResponse.headers.get("strict-transport-security"),
    "max-age=31536000; includeSubDomains"
  )

  const localResponse = new Response("ok")
  applyStaticSecurityHeaders(localResponse, "/scp-173", "scp-wiki", "local")
  assert.equal(localResponse.headers.get("strict-transport-security"), null)

  const tokenResponse = new Response("ok")
  applyStaticSecurityHeaders(tokenResponse, "/-/reset/secret-token", undefined, "prod")
  assert.equal(tokenResponse.headers.get("cache-control"), "no-store")
  assert.equal(tokenResponse.headers.get("referrer-policy"), "no-referrer")
})

test("Stage 2 API v1 discovery index exposes versioned endpoints", () => {
  const index = buildApiV1Index()
  assert.ok(index && typeof index === "object")
  assert.equal(index.version, "1.0.0")
})
