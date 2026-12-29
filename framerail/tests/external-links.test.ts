import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { describe, it } from "node:test"

import {
  EXTERNAL_LINK_CLASS,
  isExternalLinkHref,
  NO_EXTERNAL_ICON_CLASS,
  syncExternalLinkClass
} from "../src/lib/external-links.ts"

const ORIGIN = "https://scp-wiki.wikijump.com"

function createFakeAnchor(href: string | null, initialClasses: string[] = []) {
  const classes = new Set(initialClasses)
  return {
    getAttribute(name: string) {
      return name === "href" ? href : null
    },
    classList: {
      contains(token: string) {
        return classes.has(token)
      },
      add(token: string) {
        classes.add(token)
      },
      remove(token: string) {
        classes.delete(token)
      }
    },
    classes
  }
}

describe("isExternalLinkHref", () => {
  it("treats relative, fragment, and non-http links as non-external", () => {
    assert.equal(isExternalLinkHref(null, ORIGIN), false)
    assert.equal(isExternalLinkHref("", ORIGIN), false)
    assert.equal(isExternalLinkHref("#section-1", ORIGIN), false)
    assert.equal(isExternalLinkHref("/scp-173", ORIGIN), false)
    assert.equal(isExternalLinkHref("scp-173", ORIGIN), false)
    assert.equal(isExternalLinkHref("mailto:staff@example.com", ORIGIN), false)
    assert.equal(isExternalLinkHref("tel:+15550100", ORIGIN), false)
    assert.equal(isExternalLinkHref(`${"javascript"}:void(0)`, ORIGIN), false)
  })

  it("treats absolute links matching the current origin as local", () => {
    assert.equal(
      isExternalLinkHref("https://scp-wiki.wikijump.com/scp-173", ORIGIN),
      false
    )
    assert.equal(
      isExternalLinkHref("https://SCP-WIKI.WIKIJUMP.COM:443/start", ORIGIN),
      false
    )
  })

  it("identifies cross-origin http and https URLs as external", () => {
    assert.equal(isExternalLinkHref("https://example.org/resource", ORIGIN), true)
    assert.equal(isExternalLinkHref("http://scp-wiki.wikijump.com/scp-173", ORIGIN), true)
    assert.equal(isExternalLinkHref("//example.org/path", ORIGIN), true)
  })
})

describe("syncExternalLinkClass", () => {
  it("adds wj-link-external to cross-origin anchors and strips it from local ones", () => {
    const external = createFakeAnchor("https://example.org")
    assert.equal(syncExternalLinkClass(external, ORIGIN), true)
    assert.equal(external.classes.has(EXTERNAL_LINK_CLASS), true)

    const localAbsolute = createFakeAnchor("https://scp-wiki.wikijump.com/page", [
      EXTERNAL_LINK_CLASS
    ])
    assert.equal(syncExternalLinkClass(localAbsolute, ORIGIN), false)
    assert.equal(localAbsolute.classes.has(EXTERNAL_LINK_CLASS), false)
  })

  it("leaves non-http anchors unclassified", () => {
    for (const href of [
      "mailto:staff@example.com",
      "tel:+15550100",
      ["java", "script:void(0)"].join("")
    ]) {
      const anchor = createFakeAnchor(href)
      assert.equal(syncExternalLinkClass(anchor, ORIGIN), false)
      assert.equal(anchor.classes.has("wj-link-internal"), false, href)
    }
  })

  it("leaves anchors with invalid origins or hrefs unclassified", () => {
    const invalidOrigin = createFakeAnchor("/scp-173")
    assert.equal(syncExternalLinkClass(invalidOrigin, "not-a-valid-origin"), false)
    assert.equal(invalidOrigin.classes.has("wj-link-internal"), false)

    const invalidHref = createFakeAnchor("http://[::1")
    assert.equal(syncExternalLinkClass(invalidHref, ORIGIN), false)
    assert.equal(invalidHref.classes.has("wj-link-internal"), false)
  })

  it("respects the no-external-icon opt-out class", () => {
    const optedOut = createFakeAnchor("https://example.org", [
      EXTERNAL_LINK_CLASS,
      NO_EXTERNAL_ICON_CLASS
    ])
    assert.equal(syncExternalLinkClass(optedOut, ORIGIN), false)
    assert.equal(optedOut.classes.has(EXTERNAL_LINK_CLASS), false)
  })
})

describe("external link stylesheet wiring", () => {
  it("forwards components/links in main.scss and scopes the icon to sigma-esque", async () => {
    const mainScss = await readFile(
      new URL("../src/lib/css/main.scss", import.meta.url),
      "utf8"
    )
    const linksScss = await readFile(
      new URL("../src/lib/css/components/_links.scss", import.meta.url),
      "utf8"
    )

    assert.match(mainScss, /^@forward "components\/links";$/m)
    assert.match(linksScss, /\.sigma-esque-container\s+a\.wj-link-external/)
    assert.match(linksScss, /mask-image:/)
  })
})
