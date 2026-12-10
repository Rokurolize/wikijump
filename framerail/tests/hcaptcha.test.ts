import assert from "node:assert/strict"
import test from "node:test"

import {
  parseHCaptchaVerifyBody,
  readHCaptchaConfig,
  verifyHCaptchaToken
} from "../src/lib/server/hcaptcha.ts"

test("reads hCaptcha configuration from environment", () => {
  assert.equal(readHCaptchaConfig({}).enabled, false)
  const cfg = readHCaptchaConfig({
    HCAPTCHA_SITE_KEY: "site-key",
    HCAPTCHA_SECRET_KEY: "secret-key"
  })
  assert.equal(cfg.enabled, true)
  assert.equal(cfg.siteKey, "site-key")
})

test("parses hCaptcha siteverify responses and handles disabled/missing tokens", async () => {
  assert.deepEqual(parseHCaptchaVerifyBody({ success: true }), {
    ok: true,
    errorCodes: []
  })
  assert.deepEqual(
    parseHCaptchaVerifyBody({
      success: false,
      "error-codes": ["invalid-input-response"]
    }),
    { ok: false, errorCodes: ["invalid-input-response"] }
  )

  const skipped = await verifyHCaptchaToken(null, null, readHCaptchaConfig({}))
  assert.equal(skipped.ok, true)
  assert.equal(skipped.skipped, true)

  const missing = await verifyHCaptchaToken(
    "   ",
    null,
    readHCaptchaConfig({ HCAPTCHA_SITE_KEY: "s", HCAPTCHA_SECRET_KEY: "k" })
  )
  assert.equal(missing.ok, false)
  assert.deepEqual(missing.errorCodes, ["missing-input-response"])
})
