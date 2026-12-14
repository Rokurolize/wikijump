import assert from "node:assert/strict"
import test from "node:test"

import {
  buildMirrorPaneUrl,
  parseParallelCompareParams,
  sanitizePageSlug,
  sanitizeSiteUnix
} from "../src/lib/translate-compare.ts"

test("parses default parallel compare query params", () => {
  const params = parseParallelCompareParams(new URLSearchParams())
  assert.deepEqual(params, {
    sourceSite: "scp-wiki",
    sourceSlug: "scp-173",
    targetSite: "scpaiueouiuiuiui",
    targetSlug: "scp-173",
    layout: "side-by-side"
  })
})

test("sanitizes site unix names and page slugs against injection", () => {
  assert.equal(sanitizeSiteUnix("SCP-JP", "scp-wiki"), "scp-jp")
  assert.equal(sanitizeSiteUnix("../evil", "scp-wiki"), "scp-wiki")
  assert.equal(sanitizePageSlug("fragment:scp-8980-1", "scp-173"), "fragment:scp-8980-1")
  assert.equal(sanitizePageSlug("../bad/slug?x=1", "scp-173"), "scp-173")
})

test("supports stacked and target-only layouts and custom target slugs", () => {
  const stacked = parseParallelCompareParams(
    new URLSearchParams(
      "source_site=scp-wiki-cn&source_slug=scp-cn-1000&target_site=scpaiueouiuiuiui&target_slug=scp-cn-1000&layout=stacked"
    )
  )
  assert.equal(stacked.sourceSite, "scp-wiki-cn")
  assert.equal(stacked.targetSite, "scpaiueouiuiuiui")
  assert.equal(stacked.layout, "stacked")

  const targetOnly = parseParallelCompareParams(
    new URLSearchParams("slug=scp-8980&layout=target-only")
  )
  assert.equal(targetOnly.sourceSlug, "scp-8980")
  assert.equal(targetOnly.targetSlug, "scp-8980")
  assert.equal(targetOnly.layout, "target-only")
})

test("builds mirror pane URLs for both subdomain hosts and localhost", () => {
  assert.equal(
    buildMirrorPaneUrl("https://scp-wiki.wikijump.local", "scpaiueouiuiuiui", "scp-8980"),
    "https://scpaiueouiuiuiui.wikijump.local/scp-8980"
  )
  assert.equal(
    buildMirrorPaneUrl("http://localhost:3000", "scpaiueouiuiuiui", "scp-8980"),
    "http://localhost:3000/scp-8980?_wj_site=scpaiueouiuiuiui"
  )
})
