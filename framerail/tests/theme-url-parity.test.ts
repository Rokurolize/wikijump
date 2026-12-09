import assert from "node:assert/strict"
import { describe, it } from "node:test"

import {
  builtInThemeAssetUrls,
  builtInThemeHeadHtml,
  normalizeModuleThemePreviewUrl,
  normalizeThemePreviewUrl,
  normalizeThemeSetting
} from "../src/lib/site-settings.ts"
import { localizeWikidotThemeUrl } from "../src/lib/wikidot/wikidot-styleframe-contract.ts"

describe("protocol-relative Wikidot branch theme URLs localize like absolute ones", () => {
  it("rewrites // branch hosts onto the current site files host", () => {
    assert.equal(
      localizeWikidotThemeUrl(
        "//scp-jp.wikidot.com/local--code/theme:x/1",
        "https://scp-jp.wikijump.com"
      ),
      "https://scp-jp.wjfiles.com/local--code/theme:x/1"
    )
    assert.equal(
      localizeWikidotThemeUrl(
        "//scp-wiki.wdfiles.com/local--code/theme:basalt/1",
        "https://scp-wiki.wikijump.localhost:18443"
      ),
      "https://scp-wiki.wjfiles.localhost:18443/local--code/theme:basalt/1"
    )
    assert.equal(
      localizeWikidotThemeUrl(
        "//scp-wiki-cn.wdfiles.com/local--code/theme:x/1?ver=2#frag",
        "https://scp-wiki-cn.wikijump.dev:8443"
      ),
      "https://scp-wiki-cn.wjfiles.dev:8443/local--code/theme:x/1?ver=2#frag"
    )
  })

  it("leaves non-branch and spoofed protocol-relative URLs untouched", () => {
    const origin = "https://scp-jp.wikijump.com"
    for (const url of [
      "//cdn.scpwiki.com/theme/en/basalt/normalize-min.css",
      "//evil.example/local--code/theme:x/1",
      "//scp-jp.wikidot.com.evil.com/local--code/theme:x/1",
      "//a.b.wikidot.com/local--code/theme:x/1",
      "//scp-jp.wikidot.com/other/theme:x/1",
      "//u:p@scp-jp.wikidot.com/local--code/theme:x/1"
    ]) {
      assert.equal(localizeWikidotThemeUrl(url, origin), url, url)
    }
    // Untouched without a trusted https platform origin (same rule as absolute URLs).
    const branch = "//scp-jp.wikidot.com/local--code/theme:x/1"
    for (const badOrigin of [null, undefined, "", "http://scp-jp.wikijump.com"]) {
      assert.equal(localizeWikidotThemeUrl(branch, badOrigin), branch, String(badOrigin))
    }
  })
})

describe("http external themes on wdfiles hosts upgrade instead of falling back to Sigma", () => {
  it("upgrades http wdfiles theme URLs to https", () => {
    assert.deepEqual(
      normalizeThemeSetting({
        type: "external",
        url: "http://scp-wiki.wdfiles.com/local--code/theme:x/1"
      }),
      { type: "external", url: "https://scp-wiki.wdfiles.com/local--code/theme:x/1" }
    )
    assert.equal(
      normalizeThemePreviewUrl(
        "http://sandbox-for-codex.wdfiles.com/local--code/theme/1"
      ),
      "https://sandbox-for-codex.wdfiles.com/local--code/theme/1"
    )
  })

  it("keeps every other http rejection intact", () => {
    const builtIn = { type: "built_in", id: 1 }
    for (const url of [
      "http://cdn.scpwiki.com/site.css",
      "http://themes.example/a.css",
      "http://scp-wiki.wdfiles.com.evil.example/local--code/theme:x/1",
      "http://user:password@scp-wiki.wdfiles.com/local--code/theme:x/1",
      "http://scp-wiki.wdfiles.com:8443/local--code/theme:x/1",
      "http://scp-jp-sigma10.wjfiles.localhost:28443/a.css"
    ]) {
      assert.deepEqual(
        normalizeThemeSetting(
          { type: "external", url },
          "scp-jp-sigma10.wjfiles.localhost:28443"
        ),
        builtIn,
        url
      )
    }
    assert.equal(
      normalizeThemePreviewUrl("http://cdn.scpwiki.com/theme/preview.css"),
      null
    )
  })
})

describe("module theme preview URLs reject embedded credentials", () => {
  it("returns null for credential-bearing URLs", () => {
    for (const value of [
      "https://u:p@cdn.scpwiki.com/x.css",
      "https://user@cdn.scpwiki.com/x.css",
      "http://u:p@oxygennine.github.io/Peroxide/peroxide.css"
    ]) {
      assert.equal(normalizeModuleThemePreviewUrl(value), null, value)
    }
  })

  it("keeps plain http/https module preview URLs and scheme rejections", () => {
    assert.equal(
      normalizeModuleThemePreviewUrl("http://cdn.scpwiki.com/theme.css"),
      "http://cdn.scpwiki.com/theme.css"
    )
    assert.equal(
      normalizeModuleThemePreviewUrl("https://cdn.scpwiki.com/theme.css"),
      "https://cdn.scpwiki.com/theme.css"
    )
    for (const value of ["data:text/css,body{}", "ftp://example.test/x.css", ""]) {
      assert.equal(normalizeModuleThemePreviewUrl(value), null, String(value))
    }
  })
})

describe("built-in theme variant assets use https URLs", () => {
  it("emits only https asset URLs and @imports", () => {
    for (const id of [1, 6651, 3, 162746]) {
      for (const url of builtInThemeAssetUrls({ type: "built_in", id })) {
        assert.equal(url.startsWith("https://"), true, url)
      }
      assert.doesNotMatch(builtInThemeHeadHtml({ type: "built_in", id }), /http:\/\//u)
    }
    assert.equal(
      builtInThemeAssetUrls({ type: "built_in", id: 6651 })[0],
      "https://d3g0gp89917ko0.cloudfront.net/v--7690939296dc/common--theme/base/css/style.css"
    )
  })
})
