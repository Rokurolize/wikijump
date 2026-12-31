import assert from "node:assert/strict"
import { describe, it } from "node:test"

import {
  builtInThemeAssetDirs,
  builtInThemeAssetUrls,
  builtInThemeHeadHtml,
  customThemeHeadHtml,
  extractCssAssetUrls,
  googleAnalyticsHeadHtml,
  googleAnalyticsQueueScript,
  isGoogleAnalyticsProfile,
  localizeSiteFileUrl,
  localizeSiteFileUrlsInCss,
  normalizeGoogleAnalyticsSettings,
  normalizeModuleThemePreviewUrl,
  normalizeThemePreviewUrl,
  normalizeThemeSetting,
  parseSiteFileReference,
  resolveExternalThemeHref,
  resolveThemePreviewUrl,
  siteFilePresenceKey
} from "../src/lib/site-settings.ts"

const SITE = { slug: "scp-wiki", from_wikidot: true }
const FILES = "scp-wiki.wjfiles.localhost"
const PRESENT = () => true
const ABSENT = () => false

describe("site settings edge cases", () => {
  it("rejects Wdfiles references for viewed sites with malformed slugs", () => {
    const url = "https://scp-wiki.wdfiles.com/local--files/component:theme/font.css"
    for (const site of [
      { slug: 123, from_wikidot: true },
      { slug: null, from_wikidot: true },
      { slug: undefined, from_wikidot: true },
      { slug: "", from_wikidot: true },
      { slug: "SCP-Wiki", from_wikidot: true },
      { slug: "scp wiki", from_wikidot: true },
      { slug: "scp_wiki", from_wikidot: true }
    ]) {
      assert.equal(parseSiteFileReference(url, site), null, JSON.stringify(site))
    }
    assert.deepEqual(
      parseSiteFileReference(
        "  https://scp-wiki.wikidot.com/local--files/i/d.png?download=true  ",
        SITE
      ),
      {
        page: "i",
        name: "d.png",
        rest: "/local--files/i/d.png?download=true"
      }
    )
    assert.equal(
      parseSiteFileReference("https://scp_wiki.wdfiles.com/local--files/i/d.png", {
        slug: "scp_wiki",
        from_wikidot: true
      }),
      null
    )
  })

  it("rejects malformed and off-policy site file references", () => {
    const local = "https://scp-wiki.wdfiles.com/local--files/a/b.css"
    assert.deepEqual(
      parseSiteFileReference("//scp-wiki.wdfiles.com/local--files/a/b.css", SITE),
      { page: "a", name: "b.css", rest: "/local--files/a/b.css" }
    )
    for (const rawUrl of [null, 42, "   ", "not a url"]) {
      assert.equal(parseSiteFileReference(rawUrl, SITE), null, String(rawUrl))
    }
    for (const rawUrl of [
      "ftp://scp-wiki.wdfiles.com/local--files/a/b.css",
      "https://user@scp-wiki.wdfiles.com/local--files/a/b.css",
      "https://user:pass@scp-wiki.wdfiles.com/local--files/a/b.css",
      "https://scp-wiki.wdfiles.com:8443/local--files/a/b.css",
      "https://www.wikidot.com/local--files/a/b.css",
      "https://www.wdfiles.com/local--files/a/b.css",
      "https://scp-wiki.wdfiles.com/local--code/a/b.css",
      "https://scp-wiki.wdfiles.com/local--files/a",
      "https://scp-wiki.wdfiles.com/local--files/a/",
      "https://scp-wiki.wdfiles.com/local--files//b.css",
      "https://scp-wiki.wdfiles.com/local--files/a/b/c.css"
    ]) {
      assert.equal(parseSiteFileReference(rawUrl, SITE), null, rawUrl)
    }
    for (const site of [
      { slug: "scp-wiki", from_wikidot: false },
      { slug: "scp-wiki", from_wikidot: "true" },
      null,
      undefined
    ]) {
      assert.equal(parseSiteFileReference(local, site), null, JSON.stringify(site))
    }
  })

  it("keeps non-string custom CSS untouched", () => {
    assert.equal(localizeSiteFileUrlsInCss(undefined, SITE, FILES), "")
    assert.equal(localizeSiteFileUrlsInCss(null, SITE, FILES), null)
    assert.equal(localizeSiteFileUrlsInCss(42, SITE, FILES), 42)
    assert.equal(localizeSiteFileUrlsInCss(false, SITE, FILES), false)
  })

  it("rejects malformed own-files authorities for external themes", () => {
    const builtIn = { type: "built_in", id: 1 }
    const ported =
      "https://scp-jp-sigma10.wjfiles.localhost:28443/local--code/component:theme/1"
    for (const authority of [
      null,
      42,
      "",
      "   ",
      ":28443",
      "scp-jp-sigma10.wjfiles.localhost:",
      "scp-jp-sigma10.wjfiles.localhost:abc",
      "scp-jp-sigma10.wjfiles.localhost:28443/",
      "scp-jp-sigma10.wjfiles.localhost:28443://",
      "user@scp-jp-sigma10.wjfiles.localhost:28443",
      "https://scp-jp-sigma10.wjfiles.localhost:28443"
    ]) {
      assert.deepEqual(
        normalizeThemeSetting({ type: "external", url: ported }, authority),
        builtIn,
        String(authority)
      )
    }
    assert.deepEqual(
      normalizeThemeSetting(
        { type: "external", url: ported },
        "  SCP-JP-SIGMA10.WJFILES.LOCALHOST:28443  "
      ),
      { type: "external", url: ported }
    )
  })

  it("normalizes malformed built-in, external, and custom theme settings", () => {
    const builtIn = { type: "built_in", id: 1 }
    for (const theme of [
      { type: "built_in", id: 0 },
      { type: "built_in", id: -4 },
      { type: "built_in", id: 1.5 },
      { type: "built_in", id: Number.NaN },
      { type: "built_in", id: Number.POSITIVE_INFINITY },
      { type: "built_in", id: Number.MAX_SAFE_INTEGER + 1 },
      { type: "built_in", id: "1" },
      { type: "built_in" },
      { type: "external" },
      { type: "external", url: "https:////" },
      { type: "custom" },
      { type: "custom", css: 42 },
      { type: "unknown" },
      null,
      undefined
    ]) {
      assert.deepEqual(normalizeThemeSetting(theme), builtIn, JSON.stringify(theme))
    }
    assert.deepEqual(normalizeThemeSetting({ type: "custom", css: "a".repeat(65_535) }), {
      type: "custom",
      css: "a".repeat(65_535)
    })
    assert.deepEqual(
      normalizeThemeSetting({ type: "custom", css: "a".repeat(65_536) }),
      builtIn
    )
    assert.deepEqual(
      normalizeThemeSetting({
        type: "custom",
        css: ".x{}/* </StYlE><script>x</script> */"
      }),
      builtIn
    )
    assert.deepEqual(
      normalizeThemeSetting({
        type: "external",
        url: "http://SCP-WIKI.WDFILES.com/local--code/theme:x/1"
      }),
      {
        type: "external",
        url: "https://scp-wiki.wdfiles.com/local--code/theme:x/1"
      }
    )
  })

  it("normalizes module preview URLs with credentials and odd schemes", () => {
    for (const value of [null, undefined, 42, {}, []]) {
      assert.equal(normalizeModuleThemePreviewUrl(value), null, String(value))
    }
    assert.equal(
      resolveThemePreviewUrl(true, "https://cdn.scpwiki.com/a.css"),
      "https://cdn.scpwiki.com/a.css"
    )
    assert.equal(resolveThemePreviewUrl(true, "https://themes.example/a.css"), null)
    assert.equal(resolveThemePreviewUrl(false, "https://cdn.scpwiki.com/a.css"), null)
    assert.equal(resolveThemePreviewUrl(undefined, "https://cdn.scpwiki.com/a.css"), null)
    assert.equal(normalizeModuleThemePreviewUrl("https://user@example.test/a.css"), null)
    assert.equal(
      normalizeModuleThemePreviewUrl("https://user:pass@example.test/a.css"),
      null
    )
    assert.equal(
      normalizeModuleThemePreviewUrl("http://example.test/a.css"),
      "http://example.test/a.css"
    )
    assert.equal(
      normalizeModuleThemePreviewUrl("HTTPS://EXAMPLE.TEST/a.css"),
      "https://example.test/a.css"
    )
    assert.equal(normalizeModuleThemePreviewUrl("//example.test/a.css"), null)
    assert.equal(normalizeModuleThemePreviewUrl("blob:https://example.test/x"), null)
    assert.equal(normalizeThemePreviewUrl("//cdn.scpwiki.com/a.css"), null)
    assert.equal(
      normalizeThemePreviewUrl("  https://cdn.scpwiki.com/a.css  "),
      "https://cdn.scpwiki.com/a.css"
    )
  })

  it("renders custom theme head HTML only for accepted custom CSS", () => {
    assert.equal(customThemeHeadHtml({ type: "built_in", id: 1 }), "")
    assert.equal(
      customThemeHeadHtml({ type: "external", url: "https://cdn.scpwiki.com/a.css" }),
      ""
    )
    assert.equal(customThemeHeadHtml({ type: "custom", css: "</style>" }), "")
    assert.equal(
      customThemeHeadHtml({ type: "custom", css: ".x{color:red}" }, SITE, FILES),
      "<style data-wikidot-site-theme>.x{color:red}</style>"
    )
    assert.equal(
      customThemeHeadHtml(
        {
          type: "custom",
          css: ".x{background:url(https://scp-wiki.wdfiles.com/local--files/i/d.png)}"
        },
        SITE,
        FILES,
        PRESENT
      ),
      "<style data-wikidot-site-theme>.x{background:url(https://scp-wiki.wjfiles.localhost/local--files/i/d.png)}</style>"
    )
  })

  it("accepts only strict local-file presence answers and trims the authority", () => {
    const url = "https://scp-wiki.wdfiles.com/local--files/a/b.css"
    assert.equal(
      localizeSiteFileUrl(url, SITE, "  scp-wiki.wjfiles.localhost  ", PRESENT),
      "https://scp-wiki.wjfiles.localhost/local--files/a/b.css"
    )
    assert.equal(
      localizeSiteFileUrl(url, SITE, FILES, () => 1),
      null
    )
    assert.equal(
      localizeSiteFileUrl(url, SITE, FILES, () => "true"),
      null
    )
    assert.equal(localizeSiteFileUrl(url, SITE, "   ", PRESENT), null)
    assert.equal(localizeSiteFileUrl(url, SITE, 42, PRESENT), null)
    assert.equal(
      localizeSiteFileUrl("https://example.test/not-files", SITE, FILES, PRESENT),
      null
    )
    assert.equal(
      localizeSiteFileUrl(url, SITE, FILES, () => {
        throw new Error("presence lookup failed")
      }),
      null
    )
    let received: [string, string] | null = null
    assert.equal(
      localizeSiteFileUrl(url, SITE, FILES, (page, name) => {
        received = [page, name]
        return true
      }),
      "https://scp-wiki.wjfiles.localhost/local--files/a/b.css"
    )
    assert.deepEqual(received, ["a", "b.css"])
  })

  it("collects CSS asset URLs from repeated and mixed-case declarations", () => {
    const css = [
      "URL(https://scp-wiki.wdfiles.com/local--files/i/a.png)",
      "url('https://scp-wiki.wdfiles.com/local--files/i/a.png')",
      "@IMPORT url(https://scp-wiki.wdfiles.com/local--files/t/b.css);",
      '@import "https://scp-wiki.wdfiles.com/local--files/t/c.css";',
      'url() @import ""'
    ].join("\n")
    const expected = [
      "https://scp-wiki.wdfiles.com/local--files/i/a.png",
      "https://scp-wiki.wdfiles.com/local--files/t/b.css",
      "https://scp-wiki.wdfiles.com/local--files/t/c.css"
    ]
    assert.deepEqual(extractCssAssetUrls(css), expected)
    assert.deepEqual(extractCssAssetUrls(css), expected)
    assert.deepEqual(extractCssAssetUrls(""), [])
    assert.deepEqual(extractCssAssetUrls(undefined), [])
  })

  it("rewrites every matching CSS occurrence and preserve unmatched text", () => {
    const css = [
      "a{background:URL(https://scp-wiki.wdfiles.com/local--files/i/a.png)}",
      "b{background:url('https://scp-wiki.wdfiles.com/local--files/i/a.png')}",
      "c{background:url(https://scp-wiki.wdfiles.com/local--files/i/missing.png)}",
      '@import "https://scp-wiki.wdfiles.com/local--files/t/b.css";'
    ].join("\n")
    assert.equal(
      localizeSiteFileUrlsInCss(css, SITE, FILES, (page, name) => name !== "missing.png"),
      [
        "a{background:URL(https://scp-wiki.wjfiles.localhost/local--files/i/a.png)}",
        "b{background:url('https://scp-wiki.wjfiles.localhost/local--files/i/a.png')}",
        "c{background:url(https://scp-wiki.wdfiles.com/local--files/i/missing.png)}",
        '@import "https://scp-wiki.wjfiles.localhost/local--files/t/b.css";'
      ].join("\n")
    )
  })

  it("resolves external theme hrefs through local file rewriting", () => {
    assert.equal(
      resolveExternalThemeHref({ type: "built_in", id: 1 }, SITE, FILES, PRESENT),
      null
    )
    assert.equal(
      resolveExternalThemeHref({ type: "custom", css: ".x{}" }, SITE, FILES, PRESENT),
      null
    )
    assert.equal(
      resolveExternalThemeHref(
        { type: "external", url: "https://themes.example/a.css" },
        SITE,
        FILES,
        PRESENT
      ),
      null
    )
    const wdfiles = "https://scp-wiki.wdfiles.com/local--files/theme/a.css"
    assert.equal(
      resolveExternalThemeHref({ type: "external", url: wdfiles }, SITE, FILES, PRESENT),
      "https://scp-wiki.wjfiles.localhost/local--files/theme/a.css"
    )
    assert.equal(
      resolveExternalThemeHref({ type: "external", url: wdfiles }, SITE, FILES, ABSENT),
      wdfiles
    )
    assert.equal(
      resolveExternalThemeHref({ type: "external", url: wdfiles }, SITE, FILES),
      wdfiles
    )
  })

  it("falls back to base assets for unknown built-in theme ids", () => {
    assert.deepEqual(builtInThemeAssetDirs({ type: "built_in", id: 1 }), ["base"])
    assert.deepEqual(builtInThemeAssetDirs({ type: "built_in", id: 9_999_999 }), ["base"])
    assert.deepEqual(builtInThemeAssetDirs({ type: "custom", css: ".x{}" }), [])
    assert.deepEqual(
      builtInThemeAssetDirs({ type: "external", url: "https://cdn.scpwiki.com/a.css" }),
      []
    )
    assert.deepEqual(builtInThemeAssetUrls({ type: "built_in", id: 1 }), [
      "https://d3g0gp89917ko0.cloudfront.net/v--7690939296dc/common--theme/base/css/style.css"
    ])
    assert.equal(builtInThemeHeadHtml({ type: "built_in", id: 1 }), "")
    assert.equal(
      builtInThemeHeadHtml({ type: "built_in", id: 162746 }),
      '<style type="text/css" id="internal-style">\n@import url(https://d3g0gp89917ko0.cloudfront.net/v--7690939296dc/common--theme/bootstrap-base/css/style.css);\n</style>'
    )
    assert.equal(builtInThemeHeadHtml({ type: "built_in", id: 9_999_999 }), "")
    assert.equal(builtInThemeHeadHtml({ type: "custom", css: ".x{}" }), "")
    assert.equal(builtInThemeAssetUrls({ type: "custom", css: ".x{}" }).length, 0)
  })

  it("keys site file presence only for non-empty strings", () => {
    assert.equal(siteFilePresenceKey("a", 42), null)
    assert.equal(siteFilePresenceKey(42, "a"), null)
    assert.equal(siteFilePresenceKey(undefined, undefined), null)
    assert.equal(siteFilePresenceKey("page", "name"), "page\0name")
  })

  it("validates Google Analytics profiles without accepting trailing data", () => {
    assert.equal(isGoogleAnalyticsProfile("UA-123-45"), true)
    assert.equal(isGoogleAnalyticsProfile("UA-123-45\n"), false)
    assert.equal(isGoogleAnalyticsProfile("UA-123-45-6"), false)
    assert.equal(isGoogleAnalyticsProfile("UA--45"), false)
    assert.equal(isGoogleAnalyticsProfile("ua-123-45"), false)
    assert.equal(isGoogleAnalyticsProfile(null), false)
    assert.equal(isGoogleAnalyticsProfile(123), false)
    assert.deepEqual(normalizeGoogleAnalyticsSettings(null), {
      enabled: false,
      profile: null
    })
    assert.deepEqual(
      normalizeGoogleAnalyticsSettings({ enabled: "true", profile: "UA-1-2\n" }),
      { enabled: false, profile: null }
    )
    assert.deepEqual(
      normalizeGoogleAnalyticsSettings({ enabled: true, profile: "UA-1-2" }),
      { enabled: true, profile: "UA-1-2" }
    )
    assert.equal(googleAnalyticsQueueScript({ enabled: true, profile: "UA-1-2\n" }), "")
    assert.equal(googleAnalyticsQueueScript(null), "")
    assert.equal(googleAnalyticsHeadHtml(null), "")
    assert.equal(googleAnalyticsHeadHtml({ enabled: false, profile: "UA-1-2" }), "")
    assert.equal(
      googleAnalyticsHeadHtml({ enabled: true, profile: "UA-1-2" }),
      "<script>globalThis._gaq=globalThis._gaq||[];\n_gaq.push(['userTracker._setAccount', 'UA-1-2']);\n_gaq.push(['userTracker._trackPageview']);</script>"
    )
  })
})
