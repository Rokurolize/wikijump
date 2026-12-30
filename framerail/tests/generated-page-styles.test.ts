import assert from "node:assert/strict"
import test from "node:test"

import {
  buildGeneratedPageStylesHead,
  buildGeneratedStylesheetPreloadHead,
  getCjkFontPreloadHref,
  getPageFontPreloadHrefs
} from "../src/lib/generated-page-styles.ts"

test("builds ordered head styles for multiple generated CSS modules", () => {
  const html = buildGeneratedPageStylesHead([
    ".first { color: red; }",
    ".second { color: blue; }"
  ])

  assert.equal(
    html,
    "<style>.first { color: red; }</style><style>.second { color: blue; }</style>"
  )
  assert(!html.includes("data-wikijump-"))
})

test("keeps CSS in raw-text context when content attempts to close or forge a style", () => {
  const html = buildGeneratedPageStylesHead([
    '</style><meta name="injected"><style data-forged="99">'
  ])

  assert.equal(html.match(/<style/g)?.length, 1)
  assert.equal(html.match(/<\/style>/g)?.length, 1)
  assert(!html.includes('<meta name="injected">'))
  assert(html.includes('\\3C /style>\\3C meta name="injected">'))
  assert(html.includes('\\3C style data-forged="99">'))
})

test("preserves media and container range operators while neutralizing style breakout", () => {
  const html = buildGeneratedPageStylesHead([
    "@media (width <= 767px) { .a { color: red; } } @container (width < 40rem) { .b { color: blue; } }",
    '.x::after { content: "</STYLE><!--"; }'
  ])

  assert(html.includes("@media (width <= 767px)"))
  assert(html.includes("@container (width < 40rem)"))
  assert(html.includes("\\3C /STYLE>\\3C !--"))
  assert(!html.toLowerCase().includes("</style><!--"))
})

test("builds browser-direct preload hints for generated stylesheet imports", () => {
  const html = buildGeneratedStylesheetPreloadHead([
    '@import url("https://cdn.example/first.css");.x{}@import "https://cdn.example/second.css" screen and (width >= 40rem);',
    '@import url(https://cdn.example/first.css);@import "https://cdn.example/layered.css" layer(theme);'
  ])

  assert.equal(
    html,
    '<link rel="preload" as="style" href="https://cdn.example/first.css" /><link rel="preload" as="style" href="https://cdn.example/second.css" media="screen and (width &gt;= 40rem)" />'
  )
})

test("preload hints include stylesheet imports terminated by end of the style module", () => {
  const html = buildGeneratedStylesheetPreloadHead([
    '@import url("https://files.example/component%3Acentered-header/1")'
  ])

  assert.equal(
    html,
    '<link rel="preload" as="style" href="https://files.example/component%3Acentered-header/1" />'
  )
})

test("preload hints include safe explicit links once and preserve their credentials mode", () => {
  const html = buildGeneratedStylesheetPreloadHead(
    [],
    [
      {
        href: "https://cdn.example/theme.css",
        media: "screen",
        integrity: "sha256-abc123==",
        crossorigin: "anonymous"
      },
      { href: "https://cdn.example/theme.css", crossorigin: "anonymous" },
      { href: "//protocol-relative.example/theme.css" },
      { href: "http://insecure.example/theme.css" }
    ]
  )

  assert.equal(
    html,
    '<link rel="preload" as="style" href="https://cdn.example/theme.css" media="screen" integrity="sha256-abc123==" crossorigin="anonymous" /><link rel="preload" as="style" href="https://cdn.example/theme.css" crossorigin="anonymous" />'
  )
})

test("preload hints advance known nested font stylesheets without rewriting the parent import", () => {
  const parent =
    "https://cdn.scpwiki.com/theme/en/black-highlighter/css/min/black-highlighter.min.css"
  const html = buildGeneratedStylesheetPreloadHead([`@import url("${parent}");`])

  assert.match(html, new RegExp(`href="${parent.replaceAll(".", "\\.")}"`))
  assert.ok(
    html.includes(
      "https://fonts.googleapis.com/css2?family=Nanum+Gothic+Coding:wght@400;700&amp;display=swap"
    )
  )
  assert.ok(
    html.includes(
      "https://fonts.googleapis.com/css2?family=Kanit:ital,wght@0,400;0,500;0,600;0,700;1,400;1,500;1,600;1,700&amp;display=swap"
    )
  )
  assert.equal(
    buildGeneratedPageStylesHead([`@import url("${parent}");`]),
    `<style>@import url("${parent}");</style>`
  )
})

test("preload hint generation leaves generated style bodies unchanged", () => {
  const css = '@import "https://cdn.example/theme.css";.x { color: red; }'
  assert.equal(buildGeneratedPageStylesHead([css]), `<style>${css}</style>`)
})

test("preloads the CJK font selected by the document locale when rendered content needs it", () => {
  assert.equal(
    getCjkFontPreloadHref("en", ["これは日本語です"]),
    "/fonts/variable/NotoSansJP-VF.woff2"
  )
  assert.equal(
    getCjkFontPreloadHref("zh-HK", ["繁體中文"]),
    "/fonts/variable/NotoSansHK-VF.woff2"
  )
  assert.equal(
    getCjkFontPreloadHref("zh-Hant", ["繁體中文"]),
    "/fonts/variable/NotoSansTC-VF.woff2"
  )
  assert.equal(
    getCjkFontPreloadHref("zh-Hans", ["简体中文"]),
    "/fonts/variable/NotoSansSC-VF.woff2"
  )
  assert.equal(
    getCjkFontPreloadHref("ko", ["漢字"]),
    "/fonts/variable/NotoSansKR-VF.woff2"
  )
})

test("does not preload a multi-megabyte CJK font without an ideograph", () => {
  assert.equal(getCjkFontPreloadHref("ja", ["ひらがな and Latin text"]), null)
  assert.equal(getCjkFontPreloadHref("en", [null, undefined, ""]), null)
})

test("detects supplementary-plane CJK ideographs", () => {
  assert.equal(getCjkFontPreloadHref("ja", ["𠀀"]), "/fonts/variable/NotoSansJP-VF.woff2")
})

test("preloads the two fonts used by every rendered article shell", () => {
  assert.deepEqual(getPageFontPreloadHrefs("en", "<p>Latin text</p>"), [
    "/fonts/variable/PublicSans-VariableFont.woff2",
    "/fonts/variable/RedHatDisplayVF.woff2"
  ])
})

test("preloads italic and monospace variants only when rendered markup uses them", () => {
  assert.deepEqual(
    getPageFontPreloadHrefs("en", "<p><em>emphasis</em> and <code>code</code></p>"),
    [
      "/fonts/variable/PublicSans-VariableFont.woff2",
      "/fonts/variable/RedHatDisplayVF.woff2",
      "/fonts/variable/PublicSans-Italic-VariableFont.woff2",
      "/fonts/variable/RedHatDisplayVF-Italic.woff2",
      "/fonts/variable/CascadiaMono.woff2",
      "/fonts/variable/CascadiaMonoItalic.woff2"
    ]
  )
})

test("places the locale-selected CJK font after smaller shell fonts", () => {
  assert.deepEqual(getPageFontPreloadHrefs("ja", "<p>日本語</p>"), [
    "/fonts/variable/PublicSans-VariableFont.woff2",
    "/fonts/variable/RedHatDisplayVF.woff2",
    "/fonts/variable/NotoSansJP-VF.woff2"
  ])
})
