import assert from "node:assert/strict"
import test from "node:test"
import vm from "node:vm"

import {
  buildComparePageHash,
  buildSourceDiffUrl,
  compareShortcut,
  stepCompareOffset,
  swapComparePanes,
  buildComparePageSearch,
  buildComparePageUrl,
  buildMirrorPaneUrl,
  parseComparePagePath,
  parseParallelCompareParams,
  resolveCompareNavigationHref,
  sanitizeFocus,
  sanitizeFragment,
  sanitizeOffset,
  sanitizePageSlug,
  sanitizeSiteUnix,
  sanitizeZoom
} from "../src/lib/translate-compare.ts"
import { applyStaticSecurityHeaders } from "../src/lib/server/security-headers.ts"
import { _BRIDGE_SOURCE } from "../src/routes/-/compare-pane-bridge.js/+server.ts"

test("parses default parallel compare query params", () => {
  const params = parseParallelCompareParams(new URLSearchParams())
  assert.deepEqual(params, {
    sourceSite: "scp-wiki",
    sourceSlug: "scp-173",
    targetSite: "scpaiueouiuiuiui",
    targetSlug: "scp-173",
    offset: null,
    fragment: null,
    layout: "side-by-side",
    syncControls: false,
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
      fragment: null,
      layout: "side-by-side",
      syncControls: false,
      focus: false,
      zoom: 85
    }),
    "?source_site=scp-wiki&source_slug=scp-8980&target_site=scpaiueouiuiuiui&target_slug=scp-8980&offset=1&focus=0&zoom=85"
  )
})

test("sanitizes fragments, preserves hashes, and builds shareable compare URLs", () => {
  assert.equal(sanitizeFragment(null), null)
  assert.equal(sanitizeFragment("#"), null)
  assert.equal(sanitizeFragment("#footnote-1"), "footnote-1")
  assert.equal(sanitizeFragment("section%202"), "section 2")
  assert.equal(sanitizeFragment("bad\u0000fragment"), null)
  assert.equal(sanitizeFragment("x".repeat(513)), null)
  assert.equal(buildComparePageHash(null), "")
  assert.equal(buildComparePageHash("footnote-1"), "#footnote-1")
  assert.equal(buildComparePageHash("section 2"), "#section%202")

  const params = parseParallelCompareParams(
    new URLSearchParams(
      "source_site=scp-wiki&source_slug=scp-8980&target_site=scpaiueouiuiuiui&target_slug=scp-8980&offset=1&focus=0&zoom=85"
    ),
    "#footnote-1"
  )
  assert.equal(params.offset, 1)
  assert.equal(params.fragment, "footnote-1")
  assert.equal(
    buildComparePageUrl(params),
    "/translate/compare?source_site=scp-wiki&source_slug=scp-8980&target_site=scpaiueouiuiuiui&target_slug=scp-8980&offset=1&focus=0&zoom=85#footnote-1"
  )
  assert.equal(
    buildMirrorPaneUrl(
      "https://scpaiueouiuiuiui.wikijump.localhost",
      "scp-wiki",
      "scp-8980",
      {
        offset: 1,
        fragment: "footnote 1",
        comparePane: true,
        focus: true,
        zoom: 85
      }
    ),
    "https://scp-wiki.wikijump.localhost/scp-8980/offset/1?_wj_compare_pane=1&_wj_compare_focus=1&_wj_compare_zoom=85#footnote%201"
  )
})

test("parses paired pane paths and resolves synchronized navigation links", () => {
  assert.deepEqual(parseComparePagePath("/scp-8980"), {
    slug: "scp-8980",
    offset: null
  })
  assert.deepEqual(parseComparePagePath("/SCP-8980/offset/1/"), {
    slug: "scp-8980",
    offset: 1
  })
  assert.deepEqual(parseComparePagePath("/fragment%3Ascp-8980-1/offset/0"), {
    slug: "fragment:scp-8980-1",
    offset: 0
  })
  assert.equal(parseComparePagePath("/scp-8980/edit"), null)
  assert.equal(parseComparePagePath("/scp-8980/offset/100"), null)

  const sourcePage = "https://scp-wiki.wikijump.localhost/scp-8980"
  assert.deepEqual(
    resolveCompareNavigationHref(
      "https://scp-wiki.wikidot.com/scp-8980/offset/1?theme_url=/local--files/scp-8980/modeL.css",
      sourcePage
    ),
    { offset: 1, fragment: null }
  )
  assert.deepEqual(
    resolveCompareNavigationHref("/scp-8980/offset/0#footnote-2", sourcePage),
    { offset: 0, fragment: "footnote-2" }
  )
  assert.deepEqual(resolveCompareNavigationHref("#section-2", sourcePage), {
    offset: null,
    fragment: "section-2"
  })
  assert.deepEqual(
    resolveCompareNavigationHref(
      "https://scpaiueouiuiuiui.wikijump.localhost/scp-8980/offset/1#section-2",
      sourcePage
    ),
    { offset: 1, fragment: "section-2" }
  )
  assert.deepEqual(
    resolveCompareNavigationHref(
      "https://scp-wiki.wikidot.com/scp-8980",
      "https://scp-wiki.wikijump.localhost/scp-8980/offset/1"
    ),
    { offset: null, fragment: null }
  )
  assert.equal(
    resolveCompareNavigationHref("https://evil.example/scp-8980/offset/1", sourcePage),
    null
  )
  assert.equal(resolveCompareNavigationHref("/other-page/offset/1", sourcePage), null)
  assert.equal(resolveCompareNavigationHref("/scp-8980/edit", sourcePage), null)
  const scriptHref = ["java", "script:void(0)"].join("")
  assert.equal(resolveCompareNavigationHref(scriptHref, sourcePage), null)
})

type BridgeMessage = Record<string, unknown>
type BridgeListener = (event: Record<string, unknown>) => void
interface BridgeElement {
  scrollIntoView(options: Record<string, unknown>): void
}

function createBridgeHarness(options: { href: string; parentOrigin?: string }) {
  const pageUrl = new URL(options.href)
  const posted: BridgeMessage[] = []
  const windowListeners = new Map<string, BridgeListener[]>()
  const documentListeners = new Map<string, BridgeListener[]>()
  const scrolled: BridgeMessage[] = []
  const scrollCalls: BridgeMessage[] = []
  const elementsById = new Map<string, BridgeElement>()
  const classList = new Set<string>()
  const style: Record<string, string> = {}
  const parentWindow = {
    postMessage(message: unknown, target: string) {
      assert.equal(target, "*")
      posted.push({ ...(message as BridgeMessage) })
    }
  }
  const windowStub: Record<string, unknown> = {
    parent: parentWindow,
    location: {
      href: pageUrl.href,
      origin: pageUrl.origin,
      pathname: pageUrl.pathname,
      search: pageUrl.search,
      hash: pageUrl.hash,
      hostname: pageUrl.hostname
    },
    innerHeight: 800,
    scrollY: 0,
    addEventListener(type: string, listener: BridgeListener) {
      const list = windowListeners.get(type) ?? []
      list.push(listener)
      windowListeners.set(type, list)
    },
    requestAnimationFrame(callback: () => void) {
      callback()
      return 1
    },
    scrollTo(input: Record<string, unknown>) {
      scrollCalls.push({ ...input })
    }
  }
  windowStub.window = windowStub
  const documentStub = {
    readyState: "complete",
    title: "SCP-8980",
    head: { appendChild() {} },
    documentElement: {
      style,
      scrollHeight: 2000,
      classList: {
        add(value: string) {
          classList.add(value)
        },
        remove(value: string) {
          classList.delete(value)
        }
      }
    },
    body: { scrollHeight: 2000 },
    getElementById(id: string) {
      if (id === "wj-compare-focus-style") return null
      return elementsById.get(id) ?? null
    },
    getElementsByName() {
      return []
    },
    createElement() {
      return { id: "", textContent: "" }
    },
    addEventListener(type: string, listener: BridgeListener) {
      const list = documentListeners.get(type) ?? []
      list.push(listener)
      documentListeners.set(type, list)
    }
  }
  const context = vm.createContext({
    window: windowStub,
    document: documentStub,
    URL,
    URLSearchParams,
    performance: { now: () => 1000 },
    Number,
    Math,
    String,
    Boolean,
    RegExp
  })
  vm.runInContext(_BRIDGE_SOURCE, context)
  return {
    posted,
    parentWindow,
    scrolled,
    scrollCalls,
    style,
    classList,
    elementsById,
    emitWindow(type: string, event: Record<string, unknown>) {
      for (const listener of windowListeners.get(type) ?? []) listener(event)
    },
    emitDocument(type: string, event: Record<string, unknown>) {
      for (const listener of documentListeners.get(type) ?? []) listener(event)
    }
  }
}

function clickAnchor(harness: ReturnType<typeof createBridgeHarness>, href: string) {
  let prevented = false
  const anchor = {
    href,
    hasAttribute: () => false,
    getAttribute(name: string) {
      if (name === "href") return href
      if (name === "target") return null
      return null
    }
  }
  const target = {
    closest(selector: string) {
      return selector === "a[href]" ? anchor : null
    }
  }
  harness.emitDocument("click", {
    defaultPrevented: false,
    button: 0,
    metaKey: false,
    ctrlKey: false,
    shiftKey: false,
    altKey: false,
    target,
    preventDefault() {
      prevented = true
    }
  })
  return prevented
}

test("bridge syncs offset and fragment links while keeping focus, zoom, and scroll", () => {
  const parentOrigin = "https://scpaiueouiuiuiui.wikijump.localhost"
  const harness = createBridgeHarness({
    href: "https://scp-wiki.wikijump.localhost/scp-8980?_wj_compare_pane=1&_wj_compare_focus=1&_wj_compare_zoom=85",
    parentOrigin
  })
  assert.equal(harness.classList.has("wj-compare-focus"), true)
  assert.equal(harness.style.zoom, "0.85")
  assert.equal(harness.posted[0]?.type, "wj-compare-ready")

  const messageCount = harness.posted.length
  harness.emitWindow("message", {
    source: harness.parentWindow,
    origin: parentOrigin,
    data: { type: "wj-compare-display", focus: false, zoom: 100 }
  })
  assert.equal(harness.classList.has("wj-compare-focus"), false)
  assert.equal(harness.style.zoom, "")
  assert.equal(harness.posted.length, messageCount)

  assert.equal(
    clickAnchor(
      harness,
      "https://scp-wiki.wikidot.com/scp-8980/offset/1?theme_url=/local--files/scp-8980/modeL.css"
    ),
    true
  )
  assert.deepEqual(harness.posted.at(-1), {
    type: "wj-compare-navigate",
    offset: 1,
    fragment: null
  })

  assert.equal(clickAnchor(harness, "#footnote-1"), true)
  assert.deepEqual(harness.posted.at(-1), {
    type: "wj-compare-navigate",
    offset: null,
    fragment: "footnote-1"
  })

  assert.equal(clickAnchor(harness, "https://evil.example/scp-8980/offset/2"), false)
  assert.equal(
    clickAnchor(harness, "https://scp-wiki.wikidot.com/scp-8980/offset/0"),
    true
  )
  assert.deepEqual(harness.posted.at(-1), {
    type: "wj-compare-navigate",
    offset: 0,
    fragment: null
  })

  harness.emitWindow("message", {
    source: harness.parentWindow,
    origin: parentOrigin,
    data: { type: "wj-compare-fragment", fragment: "footnote-1" }
  })
  assert.deepEqual(harness.scrolled, [])
  harness.elementsById.set("footnote-1", {
    scrollIntoView(options: Record<string, unknown>) {
      harness.scrolled.push({ ...options })
    }
  })
  harness.emitWindow("message", {
    source: harness.parentWindow,
    origin: parentOrigin,
    data: { type: "wj-compare-fragment", fragment: "footnote-1" }
  })
  assert.deepEqual(harness.scrolled, [{ block: "start", behavior: "auto" }])
})

test("bridge scroll sync still forwards ratios and scroll-to messages", () => {
  const parentOrigin = "https://scpaiueouiuiuiui.wikijump.localhost"
  const harness = createBridgeHarness({
    href: "https://scp-wiki.wikijump.localhost/scp-8980?_wj_compare_pane=1",
    parentOrigin
  })
  harness.posted.length = 0
  harness.emitWindow("scroll", {})
  assert.equal(harness.posted.at(-1)?.type, "wj-compare-scroll")
  assert.equal(harness.posted.at(-1)?.ratio, 0)

  harness.emitWindow("message", {
    source: harness.parentWindow,
    origin: parentOrigin,
    data: { type: "wj-compare-scroll-to", ratio: 0.5 }
  })
  assert.deepEqual(harness.scrollCalls, [{ top: 600, behavior: "auto" }])
})

test("target pane bridges offset links back to its own paired navigation", () => {
  const parentOrigin = "https://scpaiueouiuiuiui.wikijump.localhost"
  const harness = createBridgeHarness({
    href: "https://scpaiueouiuiuiui.wikijump.localhost/scp-8980/offset/1?_wj_compare_pane=1",
    parentOrigin
  })
  assert.equal(
    clickAnchor(harness, "https://scp-wiki.wikidot.com/scp-8980/offset/0#toc"),
    true
  )
  assert.deepEqual(harness.posted.at(-1), {
    type: "wj-compare-navigate",
    offset: 0,
    fragment: "toc"
  })
  assert.equal(clickAnchor(harness, "/scp-8980/offset/1"), false)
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

test("swapping preserves compare settings and round trips legacy slug URLs", () => {
  const params = parseParallelCompareParams(
    new URLSearchParams(
      "slug=scp-8980&target_site=scp-jp&target_slug=other&offset=9&layout=stacked&zoom=85&focus=0"
    ),
    "#section"
  )
  const swapped = swapComparePanes(Object.freeze(params))
  assert.deepEqual(swapped, {
    ...params,
    sourceSite: "scp-jp",
    sourceSlug: "other",
    targetSite: "scp-wiki",
    targetSlug: "scp-8980"
  })
  const url = new URL(buildComparePageUrl(swapped), "https://example.org")
  assert.deepEqual(
    swapComparePanes(parseParallelCompareParams(url.searchParams, url.hash)),
    params
  )
})

test("offset steps preserve the base page and two-digit limit", () => {
  assert.equal(stepCompareOffset(null, -1), 0)
  assert.equal(stepCompareOffset(null, 1), 1)
  assert.equal(stepCompareOffset(0, -1), null)
  assert.equal(stepCompareOffset(12, -1), 11)
  assert.equal(stepCompareOffset(98, 1), 99)
  assert.equal(stepCompareOffset(99, 1), 99)
})

test("compare shortcuts accept only unmodified Alt combinations outside editors", () => {
  const event = {
    key: "X",
    altKey: true,
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    isComposing: false,
    defaultPrevented: false,
    repeat: false
  }
  for (const key of ["s", "f", "x", "r", "[", "]"]) {
    assert.equal(compareShortcut({ ...event, key }, null), key)
  }
  assert.equal(compareShortcut(event, { tagName: "BUTTON" }), "x")
  for (const tagName of ["INPUT", "textarea", "SELECT"]) {
    assert.equal(compareShortcut(event, { tagName }), null)
  }
  assert.equal(compareShortcut(event, { tagName: "SPAN", isContentEditable: true }), null)
  for (const flag of [
    "ctrlKey",
    "metaKey",
    "shiftKey",
    "isComposing",
    "defaultPrevented",
    "repeat"
  ]) {
    assert.equal(compareShortcut({ ...event, [flag]: true }, null), null)
  }
  assert.equal(compareShortcut({ ...event, altKey: false }, null), null)
  assert.equal(compareShortcut({ ...event, key: "a" }, null), null)
  assert.equal(compareShortcut({ ...event, key: "]", repeat: true }, null), "]")
})

test("control mirroring is opt-in and survives a pane swap", () => {
  const params = parseParallelCompareParams(new URLSearchParams("sync_controls=1"))
  assert.equal(params.syncControls, true)
  const query = new URLSearchParams(buildComparePageSearch(swapComparePanes(params)))
  assert.equal(query.get("sync_controls"), "1")
  query.set("sync_controls", "0")
  assert.equal(parseParallelCompareParams(query).syncControls, false)
})

test("source diff follows distinct swapped pages without display state", () => {
  const params = parseParallelCompareParams(
    new URLSearchParams(
      "source_site=scp-wiki&target_site=scp-jp&source_slug=theme:a&target_slug=theme:b&sync_controls=1"
    )
  )
  assert.equal(
    buildSourceDiffUrl(swapComparePanes(params)),
    "/translate/source-diff?source_site=scp-jp&source_slug=theme%3Ab&target_site=scp-wiki&target_slug=theme%3Aa"
  )
})
