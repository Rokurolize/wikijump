import assert from "node:assert/strict"
import { test } from "node:test"

import { buildAnalyticsScriptDescriptor } from "../src/lib/analytics-providers.ts"

test("Umami provider builds cookieless script descriptor with DNT and public dashboard", () => {
  const descriptor = buildAnalyticsScriptDescriptor({
    provider: "umami",
    enabled: true,
    scriptUrl: "https://analytics.umami.is/script.js",
    websiteId: "12345678-1234-1234-1234-123456789abc",
    domains: ["scp-wiki.wikidot.com", "scp-jp.wikidot.com"],
    publicShareUrl: "https://analytics.umami.is/share/LGazGOecbDtaIwDr/umami.is"
  })

  assert.ok(descriptor)
  assert.equal(descriptor.provider, "umami")
  assert.equal(descriptor.cookieless, true)
  assert.equal(descriptor.defer, true)
  assert.equal(
    descriptor.attributes["data-website-id"],
    "12345678-1234-1234-1234-123456789abc"
  )
  assert.equal(
    descriptor.attributes["data-domains"],
    "scp-wiki.wikidot.com,scp-jp.wikidot.com"
  )
  assert.equal(descriptor.attributes["data-do-not-track"], "true")
  assert.equal(
    descriptor.publicDashboardUrl,
    "https://analytics.umami.is/share/LGazGOecbDtaIwDr/umami.is"
  )
})

test("Rybbit provider builds cookieless script descriptor", () => {
  const descriptor = buildAnalyticsScriptDescriptor({
    provider: "rybbit",
    enabled: true,
    scriptUrl: "https://app.rybbit.io/api/script.js",
    siteId: "wj_site_01"
  })

  assert.ok(descriptor)
  assert.equal(descriptor.provider, "rybbit")
  assert.equal(descriptor.cookieless, true)
  assert.equal(descriptor.attributes["data-site-id"], "wj_site_01")
})

test("Analytics providers reject disabled configs, non-HTTPS URLs, and invalid IDs", () => {
  assert.equal(
    buildAnalyticsScriptDescriptor({
      provider: "umami",
      enabled: false,
      scriptUrl: "https://analytics.umami.is/script.js",
      websiteId: "12345678-1234-1234-1234-123456789abc"
    }),
    null
  )
  assert.equal(
    buildAnalyticsScriptDescriptor({
      provider: "umami",
      enabled: true,
      scriptUrl: "http://insecure.example/script.js",
      websiteId: "12345678-1234-1234-1234-123456789abc"
    }),
    null
  )
  assert.equal(
    buildAnalyticsScriptDescriptor({
      provider: "google_analytics",
      enabled: true,
      // eslint-disable-next-line no-script-url -- negative test verifying javascript: URLs are rejected
      measurementId: "javascript:alert(1)"
    }),
    null
  )
})
