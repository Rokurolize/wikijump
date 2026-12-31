import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"
import { fileURLToPath } from "node:url"

import { applyStaticSecurityHeaders } from "../src/lib/server/security-headers.ts"
import { legacyReferenceTargetId } from "../src/lib/wikidot/wikidot-footnotes.ts"
import { galleryViewerEnabled } from "../src/lib/wikidot/wikidot-gallery-lightbox.ts"
import { applyIframeResizeMessage } from "../src/lib/wikidot/wikidot-iframe-autoresize.ts"
import { extractWikidotInterwikiLinks } from "../src/lib/wikidot/wikidot-interwiki.ts"
import manifestJson from "./fixtures/wikidot-well-formed/manifest.json" with { type: "json" }
import {
  extractWellFormedCaseMap,
  findSandboxViolations,
  hasBalancedDoubleBracketBlocks,
  normalizeWellFormedHtml,
  type WellFormedFamily,
  type WellFormedManifest
} from "./fixtures/wikidot-well-formed/normalize.ts"

const manifest = manifestJson as WellFormedManifest
const ALLOWED_FAMILIES = new Set<WellFormedFamily>([
  "blocks-typography",
  "lists",
  "tables",
  "structural-blocks",
  "includes",
  "core-modules",
  "media",
  "technical-utility"
])
const DISALLOWED_STATUS_TOKENS = /\b(UNVERIFIED|QUARANTINED|SKIPPED|RED)\b/u

test("well-formed manifest satisfies schema, uniqueness, and strict separation invariants", () => {
  assert.equal(manifest.schema_version, 1)
  assert.equal(manifest.scope, "well-formed-only")
  assert.ok(manifest.cases.length >= 9)

  const seenIds = new Set<string>()
  for (const entry of manifest.cases) {
    assert.match(entry.id, /^[a-z0-9-]+$/u, `Invalid case id: ${entry.id}`)
    assert.ok(!seenIds.has(entry.id), `Duplicate case id: ${entry.id}`)
    seenIds.add(entry.id)

    assert.ok(ALLOWED_FAMILIES.has(entry.family), `Unexpected family: ${entry.family}`)
    assert.equal(entry.kind, "well-formed")
    assert.ok(entry.source.trim().length > 0, `${entry.id} has empty source`)
    assert.ok(
      entry.reference_html.trim().length > 0,
      `${entry.id} has empty reference_html`
    )
    assert.ok(
      Array.isArray(entry.reference_text) && entry.reference_text.length > 0,
      `${entry.id} has empty reference_text`
    )
    assert.equal(typeof entry.reference_attributes, "object")
    assert.ok(entry.reference_attributes !== null)
    assert.ok(entry.provenance.trim().length > 0, `${entry.id} missing provenance`)
    assert.doesNotMatch(entry.provenance, DISALLOWED_STATUS_TOKENS)
    assert.ok(
      Array.isArray(entry.browser_assertions) && entry.browser_assertions.length > 0,
      `${entry.id} missing browser_assertions`
    )
    assert.equal(
      hasBalancedDoubleBracketBlocks(entry.source),
      true,
      `${entry.id} must remain strictly well-formed with balanced double-bracket blocks`
    )
    assert.deepEqual(
      findSandboxViolations(entry.reference_html),
      [],
      `${entry.id} violates srcdoc iframe sandbox contract`
    )
  }
})

test("normalizeWellFormedHtml normalizes only declared non-semantic tokens", () => {
  const first = normalizeWellFormedHtml(
    '<div id="wiki-tabview-0123456789abcdef0123456789abcdef" class="yui-navset">\n  <iframe id="wj-html-iframe-1-a1b2c3d4" sandbox="allow-scripts"></iframe>\n</div>',
    { collapseDeclaredWhitespace: true }
  )
  const second = normalizeWellFormedHtml(
    '<div id="wiki-tabview-fedcba9876543210fedcba9876543210" class="yui-navset"><iframe id="wj-html-iframe-1-99887766" sandbox="allow-scripts"></iframe></div>',
    { collapseDeclaredWhitespace: true }
  )
  assert.equal(first, second)

  const changedSandbox = normalizeWellFormedHtml(
    '<iframe id="wj-html-iframe-1-99887766" sandbox="allow-scripts allow-same-origin"></iframe>',
    { collapseDeclaredWhitespace: true }
  )
  assert.notEqual(changedSandbox, first)
  assert.match(changedSandbox, /allow-same-origin/u)
})

test("hasBalancedDoubleBracketBlocks rejects malformed tag soup separately", () => {
  assert.equal(
    hasBalancedDoubleBracketBlocks(
      "[[collapsible]][[tabview]][[/tabview]][[/collapsible]]"
    ),
    true
  )
  assert.equal(hasBalancedDoubleBracketBlocks("[!-- [[collapsible]] --]"), true)
  assert.equal(hasBalancedDoubleBracketBlocks("[[collapsible]]unclosed"), false)
  assert.equal(
    hasBalancedDoubleBracketBlocks(
      "[[tabview]][[collapsible]][[/tabview]][[/collapsible]]"
    ),
    false
  )
  assert.equal(hasBalancedDoubleBracketBlocks("[[/tab]]"), false)
})

test("findSandboxViolations flags missing sandbox or allow-same-origin on srcdoc iframes", () => {
  assert.deepEqual(
    findSandboxViolations(
      '<iframe id="wj-html-iframe-1-deadbeef" srcdoc="<p>ok</p>" sandbox="allow-scripts allow-top-navigation allow-popups"></iframe>'
    ),
    []
  )
  assert.equal(findSandboxViolations('<iframe srcdoc="<p>bad</p>"></iframe>').length, 1)
  assert.equal(
    findSandboxViolations(
      '<iframe srcdoc="<p>bad</p>" sandbox="allow-scripts allow-same-origin"></iframe>'
    ).length,
    1
  )
})

test("every manifest case id maps to a Playwright browser conformance test", () => {
  const specPath = fileURLToPath(
    new URL("./well-formed-wikidot-browser.spec.ts", import.meta.url)
  )
  const specSource = readFileSync(specPath, "utf8")
  const caseMap = extractWellFormedCaseMap(manifest)
  assert.equal(caseMap.size, manifest.cases.length)
  for (const id of caseMap.keys()) {
    assert.ok(
      specSource.includes(`"${id}"`),
      `Playwright spec must reference manifest case id "${id}"`
    )
  }
})

test("runtime helper contracts stay aligned with manifest expectations", () => {
  assert.equal(galleryViewerEnabled("true"), true)
  assert.equal(galleryViewerEnabled(undefined), true)
  assert.equal(galleryViewerEnabled("false"), false)

  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('footnote-3')"),
    "footnote-3"
  )
  assert.equal(
    legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('footnoteref-3')"),
    "footnoteref-3"
  )
  assert.equal(legacyReferenceTargetId("alert(1)"), null)

  const links = extractWikidotInterwikiLinks({
    community: "scp",
    lang: "en",
    sourcePath: "scp-173",
    page: {
      translations: [{ url: "https://scp-jp.wikidot.com/scp-173" }],
      translationOf: null
    }
  })
  assert.equal(Array.isArray(links), true)
  assert.equal(links.length, 1)
  assert.equal(links[0]?.href, "https://scp-jp.wikidot.com/scp-173")

  const ownedWindow = {} as MessageEventSource
  const frame = {
    id: "wj-html-iframe-1-deadbeef",
    contentWindow: ownedWindow,
    style: { height: "0" }
  }
  const root = { querySelectorAll: () => [frame] } as unknown as ParentNode
  assert.equal(
    applyIframeResizeMessage(
      root,
      { type: "wj-iframe-resize", id: frame.id, height: 99_999 },
      ownedWindow
    ),
    true
  )
  assert.equal(frame.style.height, "20000px")
  for (const invalidHeight of [-1, Number.NaN, Number.POSITIVE_INFINITY, "300"]) {
    assert.equal(
      applyIframeResizeMessage(
        root,
        { type: "wj-iframe-resize", id: frame.id, height: invalidHeight },
        ownedWindow
      ),
      false
    )
  }
  assert.equal(frame.style.height, "20000px")

  for (const framePath of [
    "/-/wikidot-interwiki/interwikiFrame.html",
    "/-/wikidot-interwiki/styleFrame.html"
  ]) {
    const response = new Response("")
    applyStaticSecurityHeaders(response, framePath, "scp-wiki", "prod")
    assert.equal(response.headers.get("x-frame-options"), "SAMEORIGIN")
    assert.match(
      response.headers.get("content-security-policy") ?? "",
      /frame-ancestors 'self'/u
    )
  }
})
