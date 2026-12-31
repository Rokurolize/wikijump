import { strict as assert } from "node:assert"
import test from "node:test"

const previousFramerailEnvironment = process.env.FRAMERAIL_ENV
process.env.FRAMERAIL_ENV = "local"
const { default: config } = await import("../sveltekit-options.ts")
const { AUDITED_EXTERNAL_ASSET_ORIGINS } =
  await import("../src/lib/server/audited-external-asset-origins.ts")
const { LOCAL_MIRROR_FILE_ASSET_SITES, platformDomains } =
  await import("../src/lib/server/platform-domains.ts")
if (previousFramerailEnvironment === undefined) {
  delete process.env.FRAMERAIL_ENV
} else {
  process.env.FRAMERAIL_ENV = previousFramerailEnvironment
}
const { EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH } =
  await import("../src/lib/wikidot/wikidot-iframe-autoresize.ts")
const directives = config.csp?.directives
if (!directives) throw new Error("CSP directives are missing")

const expectedNonLocalFrameSources = [
  "self",
  "https://wikijump-current-site.invalid",
  "https://www.youtube.com",
  "https://player.vimeo.com",
  "https://embed.acast.com",
  "https://drizzles.scp-jp.org",
  "https://data.scp-jp.com",
  "https://rtas.wikidot.com",
  "https://scp-jp.github.io"
]
const expectedNonLocalMediaSources = [
  "self",
  "https://wikijump-current-site.invalid",
  "https://wikijump-current-site-main.invalid"
]
const localMirrorOrigins = (domains: { files: string; main: string }) =>
  LOCAL_MIRROR_FILE_ASSET_SITES.flatMap((site) => [
    `https://${site}.${domains.files}`,
    `https://${site}.${domains.main}`
  ])
const assertNoLocalMirrorSources = (
  sources: readonly string[],
  domains: { files: string; main: string },
  label: string
) => {
  for (const source of sources) {
    assert(!source.includes(`.${domains.files}`), `${label} leaked ${source}`)
    assert(!source.includes(`.${domains.main}`), `${label} leaked ${source}`)
  }
  for (const origin of localMirrorOrigins(domains)) {
    assert(!sources.includes(origin), `${label} leaked ${origin}`)
  }
}

test("local included components can load styles and fonts from the reviewed mirrors", () => {
  for (const origin of [
    "https://scp-wiki.wjfiles.localhost",
    "https://scp-jp.wjfiles.localhost",
    "https://scpko.wjfiles.localhost",
    "https://scp-wiki-cn.wjfiles.localhost",
    "https://etinjat.wjfiles.localhost",
    "https://evernight-aquarium.wjfiles.localhost",
    "https://scp-int.wjfiles.localhost",
    "https://scp-wiki.wikijump.localhost",
    "https://scp-jp.wikijump.localhost",
    "https://scpko.wikijump.localhost",
    "https://scp-wiki-cn.wikijump.localhost",
    "https://etinjat.wikijump.localhost",
    "https://evernight-aquarium.wikijump.localhost",
    "https://scp-int.wikijump.localhost"
  ] as const) {
    for (const directive of ["style-src", "font-src", "frame-src"] as const) {
      assert(directives[directive]?.includes(origin), `${directive} needs ${origin}`)
    }
    for (const directive of ["script-src", "connect-src"] as const) {
      assert(!directives[directive]?.includes(origin), `${directive} excludes ${origin}`)
    }
  }
})

test("local mirror style, font and frame grants do not reach other deployments", async () => {
  const previousEnv = {
    FRAMERAIL_ENV: process.env.FRAMERAIL_ENV,
    WIKIJUMP_MAIN_DOMAIN: process.env.WIKIJUMP_MAIN_DOMAIN,
    WIKIJUMP_FILES_DOMAIN: process.env.WIKIJUMP_FILES_DOMAIN
  }
  try {
    for (const environment of ["dev", "prod"] as const) {
      delete process.env.WIKIJUMP_MAIN_DOMAIN
      delete process.env.WIKIJUMP_FILES_DOMAIN
      process.env.FRAMERAIL_ENV = environment
      const { default: other } = await import(
        `../sveltekit-options.ts?mirror-assets=${environment}`
      )
      const domains = platformDomains({ deploymentEnvironment: environment })
      assert.deepEqual(
        other.csp.directives["frame-src"],
        expectedNonLocalFrameSources,
        `${environment} frame-src must equal the non-local list`
      )
      for (const directive of ["style-src", "font-src", "frame-src"] as const) {
        assertNoLocalMirrorSources(
          other.csp.directives[directive],
          domains,
          `${environment} ${directive}`
        )
      }

      process.env.WIKIJUMP_MAIN_DOMAIN = "wikijump.localhost"
      process.env.WIKIJUMP_FILES_DOMAIN = "wjfiles.localhost"
      const { default: localhostDomainsOptions } = await import(
        `../sveltekit-options.ts?mirror-assets=${environment}-localhost-domains`
      )
      const localhostDomains = platformDomains({
        deploymentEnvironment: environment
      })
      assert.equal(localhostDomains.main, "wikijump.localhost")
      assert.equal(localhostDomains.files, "wjfiles.localhost")
      assert.deepEqual(
        localhostDomainsOptions.csp.directives["frame-src"],
        expectedNonLocalFrameSources,
        `${environment} frame-src must ignore fixed localhost domains`
      )
      for (const directive of ["style-src", "font-src", "frame-src"] as const) {
        const sources = localhostDomainsOptions.csp.directives[directive]
        assertNoLocalMirrorSources(
          sources,
          localhostDomains,
          `${environment} localhost-domain ${directive}`
        )
        assert(
          !sources.some((source: string) => source.includes(".wjfiles.localhost")),
          `${environment} localhost-domain ${directive} must exclude local files hosts`
        )
        assert(
          !sources.some((source: string) => source.includes(".wikijump.localhost")),
          `${environment} localhost-domain ${directive} must exclude local main hosts`
        )
      }
    }
  } finally {
    for (const [name, value] of Object.entries(previousEnv)) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  }
})

test("script-src admits only self and the [[html]] autoresize script in every deployment", async () => {
  const previous = process.env.FRAMERAIL_ENV
  try {
    for (const environment of ["local", "dev", "prod"]) {
      process.env.FRAMERAIL_ENV = environment
      const { default: other } = await import(
        `../sveltekit-options.ts?script-sources=${environment}`
      )
      assert.deepEqual(other.csp.directives["script-src"], [
        "self",
        EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH
      ])
      assert.equal(other.csp.directives["script-src-elem"], undefined)
      assert.equal(other.csp.directives["script-src-attr"], undefined)
    }
  } finally {
    if (previous === undefined) delete process.env.FRAMERAIL_ENV
    else process.env.FRAMERAIL_ENV = previous
  }
})

test("media-src admits the viewed site origins and reviewed local mirrors", () => {
  const media = directives["media-src"]
  assert(media, "media-src directive is missing")
  for (const source of [
    "self",
    "https://wikijump-current-site.invalid",
    "https://wikijump-current-site-main.invalid"
  ] as const) {
    assert(media.includes(source), `media-src needs ${source}`)
  }
  for (const origin of [
    "https://scp-wiki.wjfiles.localhost",
    "https://scp-jp.wjfiles.localhost",
    "https://scpko.wjfiles.localhost",
    "https://scp-wiki-cn.wjfiles.localhost",
    "https://etinjat.wjfiles.localhost",
    "https://evernight-aquarium.wjfiles.localhost",
    "https://scp-int.wjfiles.localhost",
    "https://scp-wiki.wikijump.localhost",
    "https://scp-jp.wikijump.localhost"
  ] as const) {
    assert(media.includes(origin), `media-src needs ${origin}`)
  }
  assert(!media.includes("https:"), "media-src must not widen to https:")
  assert(!media.includes("data:"), "media-src must not admit data: media")
  for (const directive of ["script-src", "connect-src"] as const) {
    assert(
      !directives[directive]?.includes("https://wikijump-current-site.invalid"),
      `${directive} stays on self`
    )
  }
})

test("local mirror media grants do not reach other deployments", async () => {
  const previousEnv = {
    FRAMERAIL_ENV: process.env.FRAMERAIL_ENV,
    WIKIJUMP_MAIN_DOMAIN: process.env.WIKIJUMP_MAIN_DOMAIN,
    WIKIJUMP_FILES_DOMAIN: process.env.WIKIJUMP_FILES_DOMAIN
  }
  try {
    for (const environment of ["dev", "prod"] as const) {
      delete process.env.WIKIJUMP_MAIN_DOMAIN
      delete process.env.WIKIJUMP_FILES_DOMAIN
      process.env.FRAMERAIL_ENV = environment
      const { default: other } = await import(
        `../sveltekit-options.ts?media-assets=${environment}`
      )
      const media = other.csp.directives["media-src"]
      const domains = platformDomains({ deploymentEnvironment: environment })
      assert.deepEqual(
        media,
        expectedNonLocalMediaSources,
        `${environment} media-src must equal the non-local list`
      )
      assertNoLocalMirrorSources(media, domains, `${environment} media-src`)
      assert(
        !media.includes("https:"),
        `${environment} media-src must not widen to https:`
      )

      process.env.WIKIJUMP_MAIN_DOMAIN = "wikijump.localhost"
      process.env.WIKIJUMP_FILES_DOMAIN = "wjfiles.localhost"
      const { default: localhostDomainsOptions } = await import(
        `../sveltekit-options.ts?media-assets=${environment}-localhost-domains`
      )
      const localhostMedia = localhostDomainsOptions.csp.directives["media-src"]
      const localhostDomains = platformDomains({
        deploymentEnvironment: environment
      })
      assert.equal(localhostDomains.main, "wikijump.localhost")
      assert.equal(localhostDomains.files, "wjfiles.localhost")
      assert.deepEqual(
        localhostMedia,
        expectedNonLocalMediaSources,
        `${environment} media-src must ignore fixed localhost domains`
      )
      assertNoLocalMirrorSources(
        localhostMedia,
        localhostDomains,
        `${environment} localhost-domain media-src`
      )
      assert(
        !localhostMedia.some((source: string) => source.includes(".wjfiles.localhost")),
        `${environment} localhost-domain media-src must exclude local files hosts`
      )
      assert(
        !localhostMedia.some((source: string) => source.includes(".wikijump.localhost")),
        `${environment} localhost-domain media-src must exclude local main hosts`
      )
    }
  } finally {
    for (const [name, value] of Object.entries(previousEnv)) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  }
})

test("allows captured Wikidot legacy asset origins in local CSP", () => {
  assert.equal(directives["upgrade-insecure-requests"], true)
  assert(directives["style-src"]?.some((source) => source === "https://cdn.jsdelivr.net"))
  assert(!directives["style-src"]?.some((source) => source === "https:"))
  assert(directives["font-src"]?.some((source) => source === "https://cdn.jsdelivr.net"))
  assert(
    directives["img-src"]?.some(
      (source) => source === "https://d3g0gp89917ko0.cloudfront.net"
    )
  )
  for (const origin of [
    "https://scp-wiki.wikidot.com",
    "https://www.wikidot.com",
    "https://scp-jp-storage.wikidot.com",
    "https://scpsandboxcn.wikidot.com",
    "https://scpko.wikidot.com"
  ]) {
    assert(directives["img-src"]?.some((source) => source === origin))
  }
  assert(
    directives["img-src"]?.some(
      (source) => source === "https://d2qhngyckgiutd.cloudfront.net"
    )
  )
  for (const origin of [
    "https://nu-scptheme.github.io",
    "https://scpwiki.github.io",
    "https://upload.wikimedia.org"
  ]) {
    assert(
      directives["img-src"]?.some((source) => source === origin),
      origin
    )
  }
  assert(directives["style-src"]?.includes("https://use.typekit.net"))
  assert(directives["font-src"]?.includes("https://use.typekit.net"))
  assert(directives["style-src"]?.includes("https://p.typekit.net"))
  assert(!directives["font-src"]?.includes("https://p.typekit.net"))
  for (const origin of [
    "https://scp-wiki.wjfiles.localhost",
    "https://scp-jp.wjfiles.localhost",
    "https://scpko.wjfiles.localhost",
    "https://scp-wiki-cn.wjfiles.localhost",
    "https://etinjat.wjfiles.localhost",
    "https://evernight-aquarium.wjfiles.localhost",
    "https://scp-int.wjfiles.localhost"
  ]) {
    assert(directives["img-src"]?.some((source) => source === origin))
  }
  assert(
    directives["style-src"]?.some((source) => source === "https://nu-scptheme.github.io")
  )
  assert(
    directives["style-src"]?.some((source) => source === "https://fonts.googleapis.com")
  )
  assert(
    !directives["script-src"]?.some(
      (source) => source === "https://d3g0gp89917ko0.cloudfront.net"
    )
  )
  for (const origin of ["https://fonts.gstatic.com", "https://nu-scptheme.github.io"]) {
    assert(directives["font-src"]?.some((source) => source === origin))
  }
  for (const origin of ["https://rokurolize.github.io"]) {
    assert(directives["style-src"]?.some((source) => source === origin))
    assert(directives["font-src"]?.some((source) => source === origin))
  }
  for (const directive of ["style-src", "font-src", "img-src"] as const) {
    assert(
      directives[directive]?.some((source) => source === "https://fastly.jsdelivr.net"),
      `${directive} admits the audited jsDelivr Fastly edge host`
    )
  }
  for (const directive of ["style-src", "img-src"] as const) {
    assert(
      directives[directive]?.some((source) => source === "https://hormress.github.io"),
      `${directive} admits the audited Parallel theme host`
    )
  }
  assert(
    !directives["font-src"]?.some((source) => source === "https://hormress.github.io"),
    "font-src does not admit the Parallel theme host (no font use observed)"
  )
  assert(
    directives["style-src"]?.some(
      (source) => source === "https://jonuarlreden.github.io"
    ),
    "style-src admits the audited Polished Basalt theme host"
  )
  for (const directive of ["font-src", "img-src"] as const) {
    assert(
      !directives[directive]?.some(
        (source) => source === "https://jonuarlreden.github.io"
      ),
      `${directive} does not admit the Polished Basalt theme host (styles only)`
    )
  }
  for (const origin of [
    "https://cdn.mer.run",
    "https://lemoncat233.github.io",
    "https://bhl.scpwikicn.com"
  ]) {
    assert(
      directives["img-src"]?.some((source) => source === origin),
      `img-src admits the evidenced image host ${origin}`
    )
    assert(
      !directives["font-src"]?.some((source) => source === origin),
      `font-src does not admit ${origin} (no font use observed)`
    )
  }
  for (const origin of [
    "https://hoah.backroomswiki.cn",
    "https://cdn.jsdmirror.com",
    "https://3nkv.github.io",
    "https://chinese-fonts-cdn.deno.dev",
    "https://crimone.github.io",
    "https://fontsapi.zeoseven.com",
    "https://github.backroomswiki.cn",
    "https://lemoncat233.github.io",
    "https://oxygennine.github.io",
    "https://use.fontawesome.com",
    "https://xcninety.github.io",
    "https://pokm.wikidot.com",
    "https://scp-wiki-cn.wikidot.com"
  ]) {
    assert(
      directives["style-src"]?.some((source) => source === origin),
      `style-src admits the audited theme stylesheet host ${origin}`
    )
    for (const directive of ["font-src", "script-src"] as const) {
      assert(
        !directives[directive]?.some((source) => source === origin),
        `${directive} does not admit the styles-only host ${origin}`
      )
    }
  }
  assert(
    directives["style-src"]?.some((source) => source === "https://bhl.scpwikicn.com"),
    "style-src admits the audited Black Highlighter CN host"
  )
  assert(
    directives["style-src"]?.some((source) => source === "https://kanekoliku.github.io"),
    "style-src admits the audited unmodified Basalt core CSS host"
  )
  for (const directive of [
    "font-src",
    "img-src",
    "script-src",
    "connect-src",
    "frame-src"
  ] as const) {
    assert(
      !directives[directive]?.some((source) => source === "https://kanekoliku.github.io"),
      `${directive} does not admit the styles-only Basalt core CSS host`
    )
  }
  assert(
    !directives["style-src"]?.some((source) => source === "https://cdn.mer.run"),
    "style-src does not admit the image-only host https://cdn.mer.run"
  )
  const classifiedDecorationGrant = AUDITED_EXTERNAL_ASSET_ORIGINS.find(
    (entry) => entry.origin === "https://indestructibletype-fonthosting.github.io"
  )
  assert(classifiedDecorationGrant, "classified-decoration origin is not audited")
  assert.equal(classifiedDecorationGrant.styles, true)
  assert.equal(classifiedDecorationGrant.fonts, true)
  for (const [directive, granted] of [
    ["style-src", classifiedDecorationGrant.styles],
    ["font-src", classifiedDecorationGrant.fonts]
  ] as const) {
    assert.equal(
      directives[directive]?.some(
        (source) => source === classifiedDecorationGrant.origin
      ),
      granted
    )
  }
  for (const sources of [
    directives["img-src"],
    directives["script-src"],
    directives["connect-src"],
    directives["frame-src"],
    directives["style-src"],
    directives["font-src"]
  ]) {
    assert(!sources?.some((source) => source === "https://*.wikidot.com"))
  }
  for (const directive of ["img-src", "style-src", "font-src"] as const) {
    assert(
      directives[directive]?.some(
        (source) => source === "https://wikijump-current-site-main.invalid"
      ),
      `${directive} admits the site's main-domain origin placeholder`
    )
  }
  assert(
    directives["img-src"]?.some(
      (source) => source === "https://wikijump-current-site.invalid"
    )
  )
  assert(
    directives["style-src"]?.some(
      (source) => source === "https://wikijump-current-site.invalid"
    )
  )
  assert(
    directives["font-src"]?.some(
      (source) => source === "https://wikijump-current-site.invalid"
    )
  )
  assert(
    !directives["img-src"]?.some((source) => source === "https://*.wjfiles.localhost")
  )
  assert(
    !directives["style-src"]?.some((source) => source === "https://*.wjfiles.localhost")
  )
  assert(
    !directives["font-src"]?.some((source) => source === "https://*.wjfiles.localhost")
  )
  assert.deepEqual(directives["frame-src"], [
    "self",
    "https://wikijump-current-site.invalid",
    "https://www.youtube.com",
    "https://player.vimeo.com",
    "https://embed.acast.com",
    "https://drizzles.scp-jp.org",
    "https://data.scp-jp.com",
    "https://rtas.wikidot.com",
    "https://scp-jp.github.io",
    "https://scp-wiki.wjfiles.localhost",
    "https://scp-jp.wjfiles.localhost",
    "https://scpko.wjfiles.localhost",
    "https://scp-wiki-cn.wjfiles.localhost",
    "https://etinjat.wjfiles.localhost",
    "https://evernight-aquarium.wjfiles.localhost",
    "https://scp-int.wjfiles.localhost",
    "https://scp-cs.wjfiles.localhost",
    "https://scp-wiki-de.wjfiles.localhost",
    "https://lafundacionscp.wjfiles.localhost",
    "https://fondationscp.wjfiles.localhost",
    "https://scp-id.wjfiles.localhost",
    "https://fondazionescp.wjfiles.localhost",
    "https://scp-pl.wjfiles.localhost",
    "https://scp-pt-br.wjfiles.localhost",
    "https://scp-th.wjfiles.localhost",
    "https://scp-ukrainian.wjfiles.localhost",
    "https://scp-vn.wjfiles.localhost",
    "https://scp-zh-tr.wjfiles.localhost",
    "https://scp-wiki.wikijump.localhost",
    "https://scp-jp.wikijump.localhost",
    "https://scpko.wikijump.localhost",
    "https://scp-wiki-cn.wikijump.localhost",
    "https://etinjat.wikijump.localhost",
    "https://evernight-aquarium.wikijump.localhost",
    "https://scp-int.wikijump.localhost",
    "https://scp-cs.wikijump.localhost",
    "https://scp-wiki-de.wikijump.localhost",
    "https://lafundacionscp.wikijump.localhost",
    "https://fondationscp.wikijump.localhost",
    "https://scp-id.wikijump.localhost",
    "https://fondazionescp.wikijump.localhost",
    "https://scp-pl.wikijump.localhost",
    "https://scp-pt-br.wikijump.localhost",
    "https://scp-th.wikijump.localhost",
    "https://scp-ukrainian.wikijump.localhost",
    "https://scp-vn.wikijump.localhost",
    "https://scp-zh-tr.wikijump.localhost"
  ])
  assert(directives["script-src"]?.includes("self"))
})

test("admits the verified branch frame origins and rejects unrelated embeds", () => {
  for (const origin of [
    "https://drizzles.scp-jp.org",
    "https://data.scp-jp.com",
    "https://rtas.wikidot.com"
  ] as const) {
    assert(directives["frame-src"]?.includes(origin), `frame-src admits ${origin}`)
    for (const directive of [
      "script-src",
      "connect-src",
      "img-src",
      "style-src",
      "font-src"
    ] as const) {
      assert(
        !directives[directive]?.includes(origin),
        `${directive} does not admit frame-only host ${origin}`
      )
    }
  }
  assert(
    directives["frame-src"]?.includes("https://scp-jp.github.io"),
    "frame-src admits the SCP-JP GitHub Pages frame host"
  )
  for (const directive of ["script-src", "connect-src"] as const) {
    assert(
      !directives[directive]?.includes("https://scp-jp.github.io"),
      `${directive} does not admit the SCP-JP GitHub Pages host`
    )
  }
  for (const origin of ["https://example.invalid", "https://evil.wikidot.com"] as const) {
    assert(!directives["frame-src"]?.includes(origin), `frame-src rejects ${origin}`)
  }
})

test("admits the verified branch content image origins only in img-src", () => {
  for (const origin of [
    "https://i.imgur.com",
    "https://imgur.com",
    "https://i.postimg.cc",
    "https://img1.pic.in.th",
    "https://img2.pic.in.th",
    "https://mirrors.creativecommons.org",
    "https://i.creativecommons.org",
    "https://raw.githubusercontent.com",
    "https://www.lafundacionscp.com"
  ] as const) {
    assert(directives["img-src"]?.includes(origin), `img-src admits ${origin}`)
    for (const directive of [
      "script-src",
      "connect-src",
      "frame-src",
      "style-src",
      "font-src"
    ] as const) {
      assert(
        !directives[directive]?.includes(origin),
        `${directive} does not admit image-only host ${origin}`
      )
    }
  }
  for (const origin of [
    "https://example.invalid",
    "https://imgur.com.evil.example"
  ] as const) {
    assert(!directives["img-src"]?.includes(origin), `img-src rejects ${origin}`)
  }
})

test("admits the verified branch stylesheet origins only in style-src", () => {
  for (const origin of [
    "https://scp-zhtr.github.io",
    "https://interwiki.scpwikicn.com",
    "https://wanderers-library.wikidot.com",
    "https://wanderers-library-pl.wikidot.com"
  ] as const) {
    const entry = AUDITED_EXTERNAL_ASSET_ORIGINS.find(
      (candidate) => candidate.origin === origin
    )
    assert(entry, `${origin} is audited`)
    assert.equal(entry.styles, true)
    assert.equal(entry.fonts, false)
    assert(directives["style-src"]?.includes(origin), `style-src admits ${origin}`)
    for (const directive of [
      "script-src",
      "connect-src",
      "frame-src",
      "img-src",
      "font-src"
    ] as const) {
      assert(
        !directives[directive]?.includes(origin),
        `${directive} does not admit styles-only host ${origin}`
      )
    }
  }
})

test("allows every origin required by the official branch themes", () => {
  for (const origin of [
    "https://sigma9.scpwikicn.com",
    "https://grombald.github.io",
    "https://fondationscp.github.io",
    "https://scpwiki.github.io"
  ] as const) {
    assert(directives["style-src"]?.includes(origin), `style-src admits ${origin}`)
    assert(directives["img-src"]?.includes(origin), `img-src admits ${origin}`)
  }
  assert(directives["font-src"]?.includes("https://themes.googleusercontent.com"))
  assert(directives["img-src"]?.includes("https://cdn.jsdelivr.net"))
})

test("all official branch hosts can serve local theme assets without script grants", () => {
  const sites = [
    "scp-wiki",
    "scp-jp",
    "scp-wiki-cn",
    "scp-cs",
    "scp-wiki-de",
    "lafundacionscp",
    "fondationscp",
    "scp-id",
    "scp-int",
    "fondazionescp",
    "scpko",
    "scp-pl",
    "scp-pt-br",
    "scp-th",
    "scp-ukrainian",
    "scp-vn",
    "scp-zh-tr"
  ]
  for (const site of sites) {
    for (const domain of ["wjfiles.localhost", "wikijump.localhost"]) {
      const origin = `https://${site}.${domain}` as const
      for (const key of ["style-src", "img-src", "font-src"] as const) {
        assert(directives[key]?.includes(origin), `${key} needs ${origin}`)
      }
      assert(!directives["script-src"]?.includes(origin))
    }
  }
})
