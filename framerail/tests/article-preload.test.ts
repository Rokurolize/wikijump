/* eslint-disable no-script-url -- javascript:; hrefs are excluded-link fixtures */
import { strict as assert } from "node:assert"
import test from "node:test"

import {
  isArticleDataPreloadAnchor,
  isArticleDataPreloadEligible
} from "../src/lib/article-preload.ts"

const ORIGIN = "https://scp-wiki.wikijump.test"

test("allows same-site article page paths for data preload", () => {
  for (const href of [
    "/scp-173",
    "/scp-173/",
    "/scp-173/offset/1",
    "/component:license-box",
    "/fragment:scp-173-1",
    "/SCP-173",
    "/deep/seas/guide",
    "/forum-guide",
    "/feed-the-clown",
    "/sitemap-discussion"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      true,
      `${href} should be eligible`
    )
  }
})

test("allows the site root article route", () => {
  assert.equal(isArticleDataPreloadEligible("/", ORIGIN), true)
  assert.equal(isArticleDataPreloadEligible(ORIGIN, ORIGIN), true)
  assert.equal(isArticleDataPreloadEligible(`${ORIGIN}/`, ORIGIN), true)
})

test("excludes the /-/ application prefix", () => {
  for (const href of [
    "/-/login",
    "/-/admin",
    "/-/user",
    `${ORIGIN}/-/settings`,
    "/-/messages/compose"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} must not data-preload`
    )
  }
})

test("excludes forum, feed, and sitemap routes", () => {
  for (const href of [
    "/forum/start",
    "/forum/t-12345/example",
    "/forum/c-1/general",
    "/feed/site-changes.xml",
    "/feed/pages/published.xml",
    "/sitemap.xml",
    "/sitemap_page_1.xml"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} must not data-preload`
    )
  }
})

test("excludes system: and random: utility slugs", () => {
  for (const href of [
    "/system:page-tags/tag/scp",
    "/system:recent-changes",
    "/random:random-page",
    "/random:random-scp",
    "/System:Page-Tags/tag/scp",
    "/RANDOM:random-page"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} must not data-preload`
    )
  }
})

test("excludes search and tag utility pages", () => {
  for (const href of [
    "/search:site/q/scp",
    "/search:site",
    "/system:page-tags/tag/tale#pages"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} must not data-preload`
    )
  }
})

test("excludes cross-site and non-http targets", () => {
  for (const href of [
    "https://another-site.example/scp-173",
    "http://scp-wiki.wikijump.test/scp-173",
    "//evil.example/scp-173",
    "mailto:test@example.com",
    "javascript:;",
    "#fragment",
    "data:text/html,hi"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} must not data-preload`
    )
  }
})

test("excludes known non-article application paths", () => {
  for (const href of [
    "/ajax-module-connector.php",
    "/xml-rpc-api.php",
    "/common--theme/base/css/style.css",
    "/local--favicon/favicon.gif",
    "/_admin",
    "/printer--friendly/scp-173",
    "/.well-known/assetlinks.json",
    "/user:info/alice"
  ]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} must not data-preload`
    )
  }
})

test("returns false when route class cannot be known confidently", () => {
  for (const href of ["", "   ", "not a url with spaces", "/has.dot/segment"]) {
    assert.equal(
      isArticleDataPreloadEligible(href, ORIGIN),
      false,
      `${href} should fall back to code-only`
    )
  }
})

test("anchor eligibility excludes target, download, and external rel", () => {
  const base = {
    href: `${ORIGIN}/scp-173`,
    target: "",
    hasAttribute: (_: string) => false, // eslint-disable-line @typescript-eslint/no-unused-vars
    getAttribute: (_: string) => null // eslint-disable-line @typescript-eslint/no-unused-vars
  }

  assert.equal(isArticleDataPreloadAnchor(base, ORIGIN), true)
  assert.equal(isArticleDataPreloadAnchor({ ...base, target: "_blank" }, ORIGIN), false)
  assert.equal(isArticleDataPreloadAnchor({ ...base, target: "_self" }, ORIGIN), true)
  assert.equal(
    isArticleDataPreloadAnchor(
      {
        ...base,
        hasAttribute: (name: string) => name === "download",
        getAttribute: (_: string) => null // eslint-disable-line @typescript-eslint/no-unused-vars
      },
      ORIGIN
    ),
    false
  )
  assert.equal(
    isArticleDataPreloadAnchor(
      {
        ...base,
        hasAttribute: (_: string) => false, // eslint-disable-line @typescript-eslint/no-unused-vars
        getAttribute: (name: string) => (name === "rel" ? "nofollow external" : null)
      },
      ORIGIN
    ),
    false
  )
  assert.equal(
    isArticleDataPreloadAnchor(
      {
        ...base,
        href: `${ORIGIN}/-/login`
      },
      ORIGIN
    ),
    false
  )
})
