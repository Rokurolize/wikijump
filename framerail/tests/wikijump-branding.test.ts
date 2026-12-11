import assert from "node:assert/strict"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import test from "node:test"

import {
  WIKIJUMP_BRAND,
  brandCssCustomProperties,
  resolveNativeFavicon
} from "../src/lib/brand/tokens.ts"

const FRAMERAIL_ROOT = join(import.meta.dirname, "..")

const HEX_COLOR = /^#[0-9a-f]{6}$/iu

test("Wikijump brand static SVG assets exist and are self-contained accessible vectors", () => {
  const assetPaths = [
    WIKIJUMP_BRAND.assets.logoMark,
    WIKIJUMP_BRAND.assets.logoWordmark,
    WIKIJUMP_BRAND.assets.favicon
  ]

  for (const webPath of assetPaths) {
    assert.ok(
      webPath.startsWith("/wikijump/brand/") && webPath.endsWith(".svg"),
      `expected brand SVG path under /wikijump/brand/: ${webPath}`
    )
    const diskPath = join(FRAMERAIL_ROOT, "static", webPath.slice(1))
    assert.ok(existsSync(diskPath), `missing brand asset on disk: ${diskPath}`)

    const markup = readFileSync(diskPath, "utf8")
    assert.match(markup, /<svg\b[^>]*viewBox="0 0 \d+ \d+"[^>]*>/u)
    assert.match(markup, /role="img"/u)
    assert.match(markup, /aria-labelledby="[^"]+"/u)
    assert.match(markup, /<title id="[^"]+">[^<]+<\/title>/u)
    assert.doesNotMatch(markup, /<script\b/iu)
    assert.doesNotMatch(markup, /javascript:/iu)
    assert.doesNotMatch(markup, /https?:\/\/(?!www\.w3\.org\/2000\/svg)/iu)
  }
})

test("Wikijump brand token kit defines valid hex palette, copy, and CSS custom properties", () => {
  for (const [key, value] of Object.entries(WIKIJUMP_BRAND.colors)) {
    assert.match(value, HEX_COLOR, `brand color ${key} must be a 6-digit hex value`)
  }

  assert.equal(WIKIJUMP_BRAND.copy.name, "Wikijump")
  assert.ok(WIKIJUMP_BRAND.copy.tagline.length >= 10)
  assert.ok(WIKIJUMP_BRAND.copy.poweredBy.includes("Wikijump"))
  assert.equal(WIKIJUMP_BRAND.copy.logoAlt, "Wikijump")
  assert.equal(WIKIJUMP_BRAND.assets.faviconType, "image/svg+xml")

  const cssProps = brandCssCustomProperties()
  assert.equal(cssProps["--wj-brand-primary"], WIKIJUMP_BRAND.colors.primary)
  assert.equal(cssProps["--wj-brand-primary-bright"], WIKIJUMP_BRAND.colors.primaryBright)
  assert.equal(cssProps["--wj-brand-ink-inverse"], WIKIJUMP_BRAND.colors.inkInverse)

  const brandScss = readFileSync(
    join(FRAMERAIL_ROOT, "src/lib/css/themes/_brand.scss"),
    "utf8"
  )
  for (const [prop, value] of Object.entries(cssProps)) {
    assert.ok(
      brandScss.includes(`${prop}: ${value};`),
      `_brand.scss must stay synchronized with token ${prop}`
    )
  }
})

test("resolveNativeFavicon preserves site favicon and falls back to Wikijump SVG favicon", () => {
  const siteFavicon = { href: "/local--favicon/favicon.gif", type: "image/gif" }
  assert.deepEqual(resolveNativeFavicon(siteFavicon), siteFavicon)
  assert.deepEqual(resolveNativeFavicon(null), {
    href: "/wikijump/brand/favicon.svg",
    type: "image/svg+xml"
  })
})

test("native layout and WikijumpLogo wire brand favicon, theme-color, and accessible inline SVG", () => {
  const layout = readFileSync(
    join(FRAMERAIL_ROOT, "src/routes/(native)/+layout.svelte"),
    "utf8"
  )
  assert.ok(layout.includes("WikijumpLogo"))
  assert.ok(layout.includes("resolveNativeFavicon"))
  assert.ok(layout.includes('name="theme-color"'))
  assert.ok(layout.includes("nativeFavicon.href"))

  const logoComponent = readFileSync(
    join(FRAMERAIL_ROOT, "src/lib/brand/WikijumpLogo.svelte"),
    "utf8"
  )
  assert.doesNotMatch(
    logoComponent,
    /xmlns="http:\/\/www\.w3\.org\/2000\/svg"/u,
    "inline HTML SVG in Svelte templates must omit xmlns"
  )
  assert.ok(logoComponent.includes('aria-hidden={showWordmark ? "true" : undefined}'))
  assert.ok(logoComponent.includes('role={showWordmark ? undefined : "img"}'))
})
