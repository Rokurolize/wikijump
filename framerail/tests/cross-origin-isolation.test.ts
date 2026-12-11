import assert from "node:assert/strict"
import test from "node:test"

import { applyStaticSecurityHeaders } from "../src/lib/server/security-headers.ts"

test("sends COOP and COEP headers for cross-origin isolation", () => {
  const response = new Response("")
  applyStaticSecurityHeaders(response, "/scp-173", "scp-wiki", "prod")
  assert.equal(response.headers.get("cross-origin-opener-policy"), "same-origin")
  assert.equal(response.headers.get("cross-origin-embedder-policy"), "credentialless")
})
