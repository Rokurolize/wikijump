import adapter from "@sveltejs/adapter-node"
import type { Config } from "@sveltejs/kit/vite"
import { createHash } from "node:crypto"
import { readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "fs"
import { tmpdir } from "os"
import { dirname, join, resolve } from "path"
import { sveltePreprocess } from "svelte-preprocess"
import { fileURLToPath } from "url"
import { EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH } from "./src/lib/wikidot/wikidot-iframe-autoresize.ts"
import {
  csrfTrustedOrigins,
  parseDeploymentEnvironment
} from "./src/lib/server/deployment-environment.ts"
import { auditedExternalAssetOrigins } from "./src/lib/server/audited-external-asset-origins.ts"
import {
  LOCAL_MIRROR_FILE_ASSET_SITES,
  platformDomains,
  platformHttpsOrigin
} from "./src/lib/server/platform-domains.ts"

// The former only works on node 20.11+
const __dirname = import.meta.dirname ?? dirname(fileURLToPath(import.meta.url))

function resolveAssets() {
  try {
    const globalAssets = statSync(resolve(__dirname, "../assets"))
    if (globalAssets.isDirectory()) return resolve(__dirname, "../assets")
    else return resolve(__dirname, "src/assets")
  } catch {
    return resolve(__dirname, "src/assets")
  }
}

function resolveFontAssetVersion(): string {
  const fontsDir = resolve(__dirname, "static/fonts")
  const files: string[] = []
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
      a.name.localeCompare(b.name)
    )) {
      const full = join(dir, entry.name)
      if (entry.isDirectory()) walk(full)
      else if (entry.name.endsWith(".woff2")) files.push(full)
    }
  }
  walk(fontsDir)
  const hash = createHash("sha256")
  for (const file of files) hash.update(readFileSync(file))
  return hash.digest("hex").slice(0, 16)
}

export const FONT_ASSET_VERSION = resolveFontAssetVersion()

const fontVersionFile = resolve(__dirname, "src/lib/css/abstracts/_font-version.scss")
const fontVersionSource = `$font-version: "${FONT_ASSET_VERSION}";\n`
try {
  if (readFileSync(fontVersionFile, "utf8") !== fontVersionSource) {
    writeFileSync(fontVersionFile, fontVersionSource)
  }
} catch {
  writeFileSync(fontVersionFile, fontVersionSource)
}

type CspDirectives = NonNullable<NonNullable<Config["csp"]>["directives"]>
type CspSources = NonNullable<CspDirectives["img-src"]>

const CURRENT_SITE_FILE_ORIGIN = "https://wikijump-current-site.invalid"
// Re-owned `local--code`/`local--files` URLs can be emitted on the site's own
// main-domain origin, not only on the files host; materializeSiteCsp replaces
// this placeholder with that origin per response.
const CURRENT_SITE_MAIN_ORIGIN = "https://wikijump-current-site-main.invalid"
const WIKIDOT_LEGACY_IMAGE_SOURCES: CspSources = ["https://d3g0gp89917ko0.cloudfront.net"]
const WIKIDOT_LEGACY_SCRIPT_SOURCES: CspSources = []
// The read-only local mirrors (LOCAL_MIRROR_FILE_ASSET_SITES in
// platform-domains.js) are this local environment's own file hosts
// (standing: `scp-wiki.wjfiles.localhost`; local development:
// `scp-wiki.wjfiles.dev.localhost:18443`).
const LOCAL_SCP_FILE_ASSET_SITES = LOCAL_MIRROR_FILE_ASSET_SITES
const WIKIDOT_IMAGE_SOURCES: CspSources = [
  "https://scp-wiki.wikidot.com",
  "https://www.wikidot.com",
  "https://scp-jp-storage.wikidot.com",
  "https://scpsandboxcn.wikidot.com",
  // The KO branch main domain: theme:cyber-specter-jp references its
  // header and background images as absolute local--files URLs on
  // scpko.wikidot.com (43 such references across the Sigma-10
  // composition), and live Wikidot serves the page with those URLs
  // unrewritten and loads them; the staff-lab Sigma-10 site's img-src
  // omitted the host during the 2026-11-17 check-wiki parity sweep,
  // CSP-blocking both images on theme:cyber-specter-jp. The sibling
  // branch main domains above are admitted the same way.
  "https://scpko.wikidot.com",
  "https://*.wdfiles.com",
  "https://cdn.scpwiki.com",
  "https://sigma9.scpwikicn.com",
  "https://grombald.github.io",
  "https://fondationscp.github.io",
  "https://cdn.jsdelivr.net",
  // jsDelivr's Fastly edge host also serves theme logo and icon images that
  // theme stylesheets reference as CSS image URLs: the walk-in-the-dark
  // theme's header logos (Etinjat/CSS LOGO_YXH_red.svg and LOGO_CN_white.svg,
  // consumed through its --logo-image custom property) and the
  // brokedown-database theme's LOGO_SCP.svg icon. Live Wikidot loads them;
  // the staff-lab Sigma-10 site's img-src omitted the host during the
  // 2026-11-17 check-wiki parity sweep.
  "https://fastly.jsdelivr.net",
  // The Parallel theme family's logo images live on its author's GitHub
  // Pages host: the theme stylesheets reference Parallel/images/
  // parallel-theme-logo.svg, parallel-theme-logo-zh.svg and
  // project-parallel.svg, plus the SCP logo pair (SCP/image/logo/main/
  // white.svg and black.svg), as CSS image URLs and image content. Live
  // Wikidot loads them; the staff-lab Sigma-10 site's img-src omitted the
  // host during the 2026-11-17 check-wiki parity sweep. The same host's
  // stylesheets are audited in audited-external-asset-origins.ts.
  "https://hormress.github.io",
  // Image CDN hotlinked by the peroxide, rima and ink theme pages:
  // theme:peroxide-jp and theme:rima-jp embed their screenshot galleries
  // as [[image]] content from this host (hash-named PNGs under /i/2026/),
  // and theme:ink-jp does the same for two images. Live Wikidot loads
  // them; the staff-lab Sigma-10 site's img-src omitted the host during
  // the 2026-11-17 check-wiki parity sweep, breaking all 17 images on
  // each of the peroxide and rima pages.
  "https://cdn.mer.run",
  // GitHub Pages host of the Suprematism theme's author:
  // theme:suprematism-jp embeds its preview screenshots and the Malevich
  // "White on White" image from this host (supreroomartists/Suprematism/)
  // as [[image]] and image-block content, and theme:trauma-jp references
  // the same Malevich image. Live Wikidot loads them; the staff-lab
  // Sigma-10 site's img-src omitted the host during the 2026-11-17
  // check-wiki parity sweep, breaking all 11 images on suprematism-jp.
  "https://lemoncat233.github.io",
  // Black Highlighter's CN distribution host: theme:betwixt,
  // theme:kitchen-jp and theme:waxed-oxidized-cut-copper-slab-jp embed
  // its /img/logo.svg through component:image-block. Live Wikidot loads
  // it; the staff-lab Sigma-10 site's img-src omitted the host during
  // the 2026-11-17 check-wiki parity sweep. The same host's stylesheets
  // are audited in audited-external-asset-origins.ts.
  "https://bhl.scpwikicn.com",
  "https://scp-wiki-cdn.nyc3.cdn.digitaloceanspaces.com",
  "https://d2qhngyckgiutd.cloudfront.net",
  // Header logos and decorative images that theme stylesheets reference from
  // their GitHub Pages hosts and from Wikimedia Commons. Live Wikidot loads
  // each (retained observations:
  // install/local/wikidot-verification/artifacts/theme-sweep-external-origins-20261019.json
  // and, for the SCP-JP host,
  // install/local/wikidot-verification/artifacts/scp-jp-external-origins-20261025.json).
  "https://nu-scptheme.github.io",
  "https://scp-jp.github.io",
  "https://scpwiki.github.io",
  "https://upload.wikimedia.org",
  // Hotlinked content images recorded by the 2027-01-01 17-branch Standing
  // sweep: Imgur, Postimages, and pic.in.th images on branch pages, Creative
  // Commons license badges and icons on lafundacionscp, scp-cs and scp-vn,
  // Grombald/Common-Theme logo SVGs on fondazionescp, and a local--files image
  // on www.lafundacionscp.com referenced by lafundacionscp.
  "https://i.imgur.com",
  "https://imgur.com",
  "https://i.postimg.cc",
  "https://img1.pic.in.th",
  "https://img2.pic.in.th",
  "https://mirrors.creativecommons.org",
  "https://i.creativecommons.org",
  "https://raw.githubusercontent.com",
  "https://www.lafundacionscp.com"
]
const WIKIDOT_MEDIA_FRAME_SOURCES: CspSources = [
  "https://www.youtube.com",
  "https://player.vimeo.com",
  "https://embed.acast.com"
]
// Official-branch iframe hosts recorded by the 2027-01-01 17-branch Standing
// sweep: drizzles.scp-jp.org and data.scp-jp.com on scp-jp, rtas.wikidot.com
// on the touhei article surface, and scp-jp.github.io on breaddddd-art-3.
const WIKIDOT_BRANCH_FRAME_SOURCES: CspSources = [
  "https://drizzles.scp-jp.org",
  "https://data.scp-jp.com",
  "https://rtas.wikidot.com",
  "https://scp-jp.github.io"
]
// External stylesheet and font origins are not maintained inline: they come
// from the audited registry so every allowlisted origin carries its own
// retained provenance and the policy can never be widened by an
// author-supplied `@import` URL.
const WIKIDOT_STYLE_SOURCES = auditedExternalAssetOrigins("styles") as CspSources
const WIKIDOT_FONT_SOURCES = auditedExternalAssetOrigins("fonts") as CspSources

const deploymentEnvironment = parseDeploymentEnvironment()
const domains = platformDomains({ deploymentEnvironment })
const LOCAL_SCP_FILE_ASSET_SOURCES = LOCAL_SCP_FILE_ASSET_SITES.map((site) =>
  platformHttpsOrigin(`${site}.${domains.files}`, domains)
) as CspSources
// The same reviewed mirrors, on the main-domain authority: the files host
// answers requests outside its registered routes with a redirect to the
// site's main-domain authority, so a cross-site re-owned URL can reach it
// there too.
const LOCAL_SCP_MAIN_ASSET_SOURCES = LOCAL_SCP_FILE_ASSET_SITES.map((site) =>
  platformHttpsOrigin(`${site}.${domains.main}`, domains)
) as CspSources
const LOCAL_MIRROR_FRAME_SOURCES_BY_ENVIRONMENT: Record<
  "local" | "dev" | "prod",
  CspSources
> = {
  local: [...LOCAL_SCP_FILE_ASSET_SOURCES, ...LOCAL_SCP_MAIN_ASSET_SOURCES],
  dev: [],
  prod: []
}
const testOutDir =
  process.env.NODE_TEST_CONTEXT || process.env.FRAMERAIL_SHARED_VITE_SERVER
    ? resolve(tmpdir(), `wikijump-framerail-svelte-kit-test-${process.pid}`)
    : null

if (testOutDir) {
  let cleaned = false
  const cleanup = () => {
    if (cleaned) return
    cleaned = true
    rmSync(testOutDir, { recursive: true, force: true })
  }
  process.once("exit", cleanup)
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) {
    process.once(signal, () => {
      cleanup()
      process.kill(process.pid, signal)
    })
  }
}

function imageSources(): CspSources {
  const sources: CspSources = [
    "self",
    "data:",
    "blob:",
    CURRENT_SITE_FILE_ORIGIN,
    CURRENT_SITE_MAIN_ORIGIN,
    ...WIKIDOT_IMAGE_SOURCES
  ]

  if (deploymentEnvironment === "local") {
    sources.push(...LOCAL_SCP_FILE_ASSET_SOURCES)
    sources.push(...LOCAL_SCP_MAIN_ASSET_SOURCES)
    sources.push(...WIKIDOT_LEGACY_IMAGE_SOURCES)
  }

  return sources
}

function styleSources(): CspSources {
  const sources: CspSources = [
    "self",
    "unsafe-inline",
    CURRENT_SITE_FILE_ORIGIN,
    CURRENT_SITE_MAIN_ORIGIN,
    ...WIKIDOT_STYLE_SOURCES
  ]
  if (deploymentEnvironment === "local") {
    sources.push(...LOCAL_SCP_FILE_ASSET_SOURCES)
    sources.push(...LOCAL_SCP_MAIN_ASSET_SOURCES)
  }
  return sources
}

function fontSources(): CspSources {
  // The viewed site's own files host serves the site theme's @font-face
  // payload (e.g. Sigma-10), exactly as it serves its styles and images:
  // materializeSiteCsp replaces this placeholder with the canonical and
  // request-port forms per response. Without it, font-src carries only the
  // mirror origins while style-src and img-src admit the viewed site.
  const sources: CspSources = [
    "self",
    "data:",
    CURRENT_SITE_FILE_ORIGIN,
    CURRENT_SITE_MAIN_ORIGIN,
    ...WIKIDOT_FONT_SOURCES
  ]
  if (deploymentEnvironment === "local") {
    sources.push(...LOCAL_SCP_FILE_ASSET_SOURCES)
    sources.push(...LOCAL_SCP_MAIN_ASSET_SOURCES)
  }
  return sources
}

function scriptSources(): CspSources {
  return ["self", EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH, ...WIKIDOT_LEGACY_SCRIPT_SOURCES]
}

function mediaSources(): CspSources {
  // Audio elements emitted by the html5player snippet point at the viewed
  // site's files origin (rewritten from wdfiles/local--files URLs) or at its
  // main origin for site-relative sources; the local mirrors serve cross-site
  // re-owned media in local deployments only.
  const sources: CspSources = ["self", CURRENT_SITE_FILE_ORIGIN, CURRENT_SITE_MAIN_ORIGIN]
  if (deploymentEnvironment === "local") {
    sources.push(...LOCAL_SCP_FILE_ASSET_SOURCES)
    sources.push(...LOCAL_SCP_MAIN_ASSET_SOURCES)
  }
  return sources
}

function frameSources(): CspSources {
  // The [[html]] block fallback iframe is emitted with a same-origin src
  // (`/<slug>/html/<n>`) that redirects to the site's file origin, where the
  // block is hosted. Chromium re-checks frame-src on every redirect hop, so
  // without the per-site file origin (materialized per response by
  // `materializeSiteCsp`) every html block fails with `ERR_BLOCKED_BY_CSP`.
  // Local mirror origins allow cross-site re-owned components such as
  // component:carousel iframes in local deployments.
  return [
    "self",
    CURRENT_SITE_FILE_ORIGIN,
    ...WIKIDOT_MEDIA_FRAME_SOURCES,
    ...WIKIDOT_BRANCH_FRAME_SOURCES,
    ...LOCAL_MIRROR_FRAME_SOURCES_BY_ENVIRONMENT[deploymentEnvironment]
  ]
}

/**
 * Options for the `sveltekit()` Vite plugin (SvelteKit 3 no longer reads
 * `svelte.config.js`). Kept in a plain module, rather than inline in
 * `vite.config.ts`, so the CSP/CSRF policy tests can import it without
 * loading Vite.
 */
const options: Config = {
  // Consult https://github.com/sveltejs/svelte-preprocess
  // for more information about preprocessors
  preprocess: sveltePreprocess({
    scss: {
      prependData: `$font-version: "${FONT_ASSET_VERSION}";\n`
    }
  }),
  adapter: adapter(),
  ...(testOutDir ? { outDir: testOutDir } : {}),
  csrf: {
    trustedOrigins: csrfTrustedOrigins({ deploymentEnvironment })
  },
  csp: {
    mode: "auto",
    directives: {
      "default-src": ["self"],
      "base-uri": ["self"],
      "object-src": ["none"],
      "frame-ancestors": ["none"],
      "form-action": ["self"],
      "img-src": imageSources(),
      "font-src": fontSources(),
      "style-src": styleSources(),
      "script-src": scriptSources(),
      "frame-src": frameSources(),
      "media-src": mediaSources(),
      "connect-src": ["self"],
      "worker-src": ["self", "blob:"],
      "manifest-src": ["self"],
      "upgrade-insecure-requests": true
    }
  },
  alias: {
    // SvelteKit 3 removed the built-in $lib alias (module_removed_lib); keep it
    // rather than rewriting every import to #lib.
    "$lib": resolve(__dirname, "src/lib"),
    "$static": resolve(__dirname, "static"),
    "$assets": resolveAssets()
  }
}

export default options
