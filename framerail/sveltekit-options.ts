import adapter from "@sveltejs/adapter-node"
import type { Config } from "@sveltejs/kit/vite"
import { createHash } from "node:crypto"
import { readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "fs"
import { tmpdir } from "os"
import { dirname, join, resolve } from "path"
import { sveltePreprocess } from "svelte-preprocess"
import { fileURLToPath } from "url"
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
const CURRENT_SITE_MAIN_ORIGIN = "https://wikijump-current-site-main.invalid"
const WIKIDOT_LEGACY_IMAGE_SOURCES: CspSources = ["https://d3g0gp89917ko0.cloudfront.net"]
const WIKIDOT_LEGACY_SCRIPT_SOURCES: CspSources = []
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
  "https://upload.wikimedia.org"
]
const WIKIDOT_MEDIA_FRAME_SOURCES: CspSources = [
  "https://www.youtube.com",
  "https://embed.acast.com"
]
const WIKIDOT_STYLE_SOURCES = auditedExternalAssetOrigins("styles") as CspSources
const WIKIDOT_FONT_SOURCES = auditedExternalAssetOrigins("fonts") as CspSources

const deploymentEnvironment = parseDeploymentEnvironment()
const domains = platformDomains({ deploymentEnvironment })
const LOCAL_SCP_FILE_ASSET_SOURCES = LOCAL_SCP_FILE_ASSET_SITES.map((site) =>
  platformHttpsOrigin(`${site}.${domains.files}`, domains)
) as CspSources
const LOCAL_SCP_MAIN_ASSET_SOURCES = LOCAL_SCP_FILE_ASSET_SITES.map((site) =>
  platformHttpsOrigin(`${site}.${domains.main}`, domains)
) as CspSources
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
  return ["self", ...WIKIDOT_LEGACY_SCRIPT_SOURCES]
}

function mediaSources(): CspSources {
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
  // YouTube/Acast remain the only external embeds.
  return ["self", CURRENT_SITE_FILE_ORIGIN, ...WIKIDOT_MEDIA_FRAME_SOURCES]
}

const options: Config = {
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
