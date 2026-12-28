import { readdirSync, readFileSync, statSync } from "node:fs"
import { createRequire } from "node:module"
import { dirname, extname, join, relative } from "node:path"

import type { Plugin } from "vite"

import { MATHJAX_BASE_PATH, MATHJAX_VERSION } from "./mathjax-assets.ts"

/**
 * The parts of the MathJax package reachable from Wikidot's configuration:
 * its TeX input, the renderers and languages its context menu offers, and
 * the default TeX fonts. The alternative math fonts have no menu entry
 * there.
 */
const PUBLISHED_PATHS = [
  "LICENSE",
  "MathJax.js",
  "extensions",
  "fonts/HTML-CSS/TeX/otf",
  "fonts/HTML-CSS/TeX/woff",
  "jax/element",
  "jax/input/TeX",
  "jax/output/CommonHTML",
  "jax/output/HTML-CSS/autoload",
  "jax/output/HTML-CSS/config.js",
  "jax/output/HTML-CSS/fonts/STIX",
  "jax/output/HTML-CSS/fonts/TeX",
  "jax/output/HTML-CSS/imageFonts.js",
  "jax/output/HTML-CSS/jax.js",
  "jax/output/NativeMML",
  "jax/output/PlainSource",
  "jax/output/PreviewHTML",
  "jax/output/SVG/autoload",
  "jax/output/SVG/config.js",
  "jax/output/SVG/fonts/TeX",
  "jax/output/SVG/jax.js",
  "localization"
]

const CONTENT_TYPES: Record<string, string> = {
  ".js": "text/javascript; charset=utf-8",
  ".mp3": "audio/mpeg",
  ".ogg": "audio/ogg",
  ".otf": "font/otf",
  ".woff": "font/woff"
}

const listFiles = (path: string): string[] =>
  statSync(path).isDirectory()
    ? readdirSync(path).flatMap((name) => listFiles(join(path, name)))
    : [path]

/** Maps each served URL path to its file in the installed package. */
export function mathJaxAssets(
  manifestPath = createRequire(import.meta.url).resolve("mathjax/package.json")
): Map<string, string> {
  const { version } = JSON.parse(readFileSync(manifestPath, "utf8")) as {
    version: string
  }
  if (version !== MATHJAX_VERSION) {
    throw new Error(
      `Wikidot renders math with MathJax ${MATHJAX_VERSION}, but ${version} is installed`
    )
  }
  const root = dirname(manifestPath)
  return new Map(
    PUBLISHED_PATHS.flatMap((path) => listFiles(join(root, path))).map((file) => [
      `${MATHJAX_BASE_PATH}/${relative(root, file).replaceAll("\\", "/")}`,
      file
    ])
  )
}

/** Serves MathJax from Wikijump's own origin, in development and in builds. */
export function mathJaxPlugin(): Plugin {
  const assets = mathJaxAssets()
  return {
    name: "wikijump-mathjax",
    configureServer(server) {
      server.middlewares.use((request, response, next) => {
        const file = assets.get(request.url?.split("?", 1)[0] ?? "")
        if (!file) return next()
        response.setHeader(
          "Content-Type",
          CONTENT_TYPES[extname(file)] ?? "text/plain; charset=utf-8"
        )
        response.end(readFileSync(file))
      })
    },
    generateBundle() {
      if (this.environment.name !== "client") return
      for (const [url, file] of assets) {
        this.emitFile({
          type: "asset",
          fileName: url.slice(1),
          source: readFileSync(file)
        })
      }
    }
  }
}
