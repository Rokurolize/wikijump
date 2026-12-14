import assert from "node:assert/strict"
import test from "node:test"

import {
  buildComparePageSearch,
  buildMirrorPaneUrl,
  parseParallelCompareParams,
  sanitizeFocus,
  sanitizeOffset,
  sanitizePageSlug,
  sanitizeSiteUnix,
  sanitizeZoom
} from "../src/lib/translate-compare.ts"
import { applyStaticSecurityHeaders } from "../src/lib/server/security-headers.ts"

test("parses default parallel compare query params", () => {
  const params = parseParallelCompareParams(new URLSearchParams())
  assert.deepEqual(params, {
    sourceSite: "scp-wiki",
    sourceSlug: "scp-173",
    targetSite: "scpaiueouiuiuiui",
    targetSlug: "scp-173",
    offset: null,
    layout: "side-by-side",
    focus: true,
    zoom: 100
  })
})

test("sanitizes site unix names and page slugs against injection", () => {
  assert.equal(sanitizeSiteUnix("SCP-JP", "scp-wiki"), "scp-jp")
  assert.equal(sanitizeSiteUnix("../evil", "scp-wiki"), "scp-wiki")
  assert.equal(sanitizePageSlug("fragment:scp-8980-1", "scp-173"), "fragment:scp-8980-1")
  assert.equal(sanitizePageSlug("../bad/slug?x=1", "scp-173"), "scp-173")
  assert.equal(sanitizeOffset("0"), 0)
  assert.equal(sanitizeOffset("1"), 1)
  assert.equal(sanitizeOffset("-1"), null)
  assert.equal(sanitizeOffset("100"), null)
  assert.equal(sanitizeOffset("abc"), null)
  assert.equal(sanitizeFocus(null), true)
  assert.equal(sanitizeFocus("1"), true)
  assert.equal(sanitizeFocus("0"), false)
  assert.equal(sanitizeFocus("false"), false)
  assert.equal(sanitizeZoom(null), 100)
  assert.equal(sanitizeZoom("85"), 85)
  assert.equal(sanitizeZoom("999"), 100)
})

test("supports stacked, source-only, target-only layouts, offsets, and custom slugs", () => {
  const stacked = parseParallelCompareParams(
    new URLSearchParams(
      "source_site=scp-wiki-cn&source_slug=scp-cn-1000&target_site=scpaiueouiuiuiui&target_slug=scp-cn-1000&offset=1&layout=stacked"
    )
  )
  assert.equal(stacked.sourceSite, "scp-wiki-cn")
  assert.equal(stacked.targetSite, "scpaiueouiuiuiui")
  assert.equal(stacked.offset, 1)
  assert.equal(stacked.layout, "stacked")

  const targetOnly = parseParallelCompareParams(
    new URLSearchParams("slug=scp-8980&layout=target-only")
  )
  assert.equal(targetOnly.sourceSlug, "scp-8980")
  assert.equal(targetOnly.targetSlug, "scp-8980")
  assert.equal(targetOnly.offset, null)
  assert.equal(targetOnly.layout, "target-only")

  const sourceOnly = parseParallelCompareParams(
    new URLSearchParams("slug=scp-8980&offset=0&layout=source-only")
  )
  assert.equal(sourceOnly.layout, "source-only")
  assert.equal(sourceOnly.offset, 0)
})

test("builds mirror pane URLs with optional offset and comparePane flag", () => {
  assert.equal(
    buildMirrorPaneUrl("https://scp-wiki.wikijump.local", "scpaiueouiuiuiui", "scp-8980"),
    "https://scpaiueouiuiuiui.wikijump.local/scp-8980"
  )
  assert.equal(
    buildMirrorPaneUrl(
      "https://scpaiueouiuiuiui.wikijump.localhost",
      "scp-wiki",
      "scp-8980",
      { offset: 1, comparePane: true, focus: true, zoom: 85 }
    ),
    "https://scp-wiki.wikijump.localhost/scp-8980/offset/1?_wj_compare_pane=1&_wj_compare_focus=1&_wj_compare_zoom=85"
  )
  assert.equal(
    buildMirrorPaneUrl("http://localhost:3000", "scpaiueouiuiuiui", "scp-8980"),
    "http://localhost:3000/scp-8980?_wj_site=scpaiueouiuiuiui"
  )
  assert.equal(
    buildComparePageSearch({
      sourceSite: "scp-wiki",
      sourceSlug: "scp-8980",
      targetSite: "scpaiueouiuiuiui",
      targetSlug: "scp-8980",
      offset: 1,
      layout: "side-by-side",
      focus: false,
      zoom: 85
    }),
    "?source_site=scp-wiki&source_slug=scp-8980&target_site=scpaiueouiuiuiui&target_slug=scp-8980&offset=1&focus=0&zoom=85"
  )
})

test("relaxes framing headers only on local loopback compare routes and panes", () => {
  const compareResp = new Response("ok", {
    headers: {
      "content-security-policy":
        "default-src 'self'; frame-src 'self'; frame-ancestors 'none'"
    }
  })
  applyStaticSecurityHeaders(
    compareResp,
    "/translate/compare",
    "scpaiueouiuiuiui",
    "local",
    "https://scpaiueouiuiuiui.wikijump.localhost",
    new URLSearchParams()
  )
  assert.match(
    compareResp.headers.get("content-security-policy") ?? "",
    /frame-src 'self' https:\/\/\*\.wikijump\.localhost/u
  )
  assert.equal(compareResp.headers.get("x-frame-options"), "DENY")
  assert.equal(compareResp.headers.get("cross-origin-embedder-policy"), null)

  const paneResp = new Response("ok", {
    headers: {
      "content-security-policy":
        "default-src 'self'; frame-src 'self'; frame-ancestors 'none'"
    }
  })
  applyStaticSecurityHeaders(
    paneResp,
    "/scp-8980",
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost",
    new URLSearchParams("_wj_compare_pane=1")
  )
  assert.match(
    paneResp.headers.get("content-security-policy") ?? "",
    /frame-ancestors 'self' https:\/\/\*\.wikijump\.localhost/u
  )
  assert.equal(paneResp.headers.get("x-frame-options"), null)
  assert.equal(paneResp.headers.get("cross-origin-resource-policy"), "cross-origin")

  const styleFrameResp = new Response("ok")
  applyStaticSecurityHeaders(
    styleFrameResp,
    "/-/wikidot-interwiki/styleFrame.html",
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost"
  )
  assert.match(
    styleFrameResp.headers.get("content-security-policy") ?? "",
    /frame-ancestors 'self' https:\/\/\*\.wikijump\.localhost/u
  )
  assert.equal(styleFrameResp.headers.get("x-frame-options"), null)
  assert.equal(styleFrameResp.headers.get("cross-origin-resource-policy"), "cross-origin")

  const prodPaneResp = new Response("ok", {
    headers: {
      "content-security-policy":
        "default-src 'self'; frame-src 'self'; frame-ancestors 'none'"
    }
  })
  applyStaticSecurityHeaders(
    prodPaneResp,
    "/scp-8980",
    "scp-wiki",
    "prod",
    "https://scp-wiki.wikijump.com",
    new URLSearchParams("_wj_compare_pane=1")
  )
  assert.match(
    prodPaneResp.headers.get("content-security-policy") ?? "",
    /frame-ancestors 'none'/u
  )
  assert.equal(prodPaneResp.headers.get("x-frame-options"), "DENY")
  assert.equal(prodPaneResp.headers.get("cross-origin-resource-policy"), null)
})
