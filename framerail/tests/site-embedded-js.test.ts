import { strict as assert } from "node:assert"
import test from "node:test"

import {
  MAX_SITE_EMBEDDED_JS_BYTES,
  buildSiteEmbeddedJsPayload,
  computeSiteScriptCspHash
} from "../src/lib/server/site-embedded-js.ts"

test("builds CSP-hashed payload when site custom JS is enabled and valid", () => {
  const script = "document.documentElement.dataset.staffBadges = '1';"
  const payload = buildSiteEmbeddedJsPayload({ enabled: true, script })
  assert.ok(payload)
  assert.equal(payload.script, script)
  assert.equal(payload.cspHash, computeSiteScriptCspHash(script))
  assert.match(payload.cspHash, /^'sha256-[A-Za-z0-9+/=]+'$/u)
})

test("returns null when disabled, empty, oversized, or containing closing script tag", () => {
  assert.equal(
    buildSiteEmbeddedJsPayload({ enabled: false, script: "console.log(1)" }),
    null
  )
  assert.equal(buildSiteEmbeddedJsPayload({ enabled: true, script: "   " }), null)
  assert.equal(
    buildSiteEmbeddedJsPayload({ enabled: true, script: "alert(1)</script><script>" }),
    null
  )
  assert.equal(
    buildSiteEmbeddedJsPayload({
      enabled: true,
      script: "a".repeat(MAX_SITE_EMBEDDED_JS_BYTES + 1)
    }),
    null
  )
})
