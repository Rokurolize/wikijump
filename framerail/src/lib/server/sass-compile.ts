import { createHash } from "node:crypto"

import * as sass from "sass"

import { createByteLimitedLru } from "./cache/article-response/local-lru.ts"

export const MAX_SASS_SOURCE_BYTES = 200_000
export const MAX_SASS_CACHE_ENTRIES = 32
export const MAX_SASS_CACHE_BYTES = 2_000_000
export const SASS_CACHE_TTL_MS = 5 * 60 * 1000
export const MAX_SASS_CONCURRENT_COMPILES = 4

export type SassSyntax = "scss" | "indented"
export type SassOutputStyle = "expanded" | "compressed"

export interface SassCompileRequest {
  source: string
  syntax?: SassSyntax
  style?: SassOutputStyle
}

export type SassCompileResult =
  | {
      ok: true
      css: string
      syntax: SassSyntax
      style: SassOutputStyle
    }
  | {
      ok: false
      status: number
      error: string
      line?: number
      column?: number
    }

const blockedFilesystemImporter: sass.Importer<"sync"> = {
  canonicalize(url) {
    throw new Error(`External or filesystem Sass imports are not permitted: ${url}`)
  },
  load() {
    return null
  }
}

const sassCache = createByteLimitedLru<Extract<SassCompileResult, { ok: true }>>({
  now: () => Date.now(),
  ttlMs: SASS_CACHE_TTL_MS,
  maxEntries: MAX_SASS_CACHE_ENTRIES,
  maxBytes: MAX_SASS_CACHE_BYTES
})
let activeSassCompiles = 0

const sassCacheKey = (source: string, syntax: SassSyntax, style: SassOutputStyle) =>
  `${syntax}:${style}:${createHash("sha256").update(source).digest("hex")}`

export const sassCompileOverloadResult = (
  activeCompiles: number
): Extract<SassCompileResult, { ok: false }> | undefined => {
  if (activeCompiles < MAX_SASS_CONCURRENT_COMPILES) return undefined
  return {
    ok: false,
    status: 503,
    error: "Sass compiler is busy. Please retry shortly."
  }
}

export function compileSassSource(
  request: SassCompileRequest,
  activeCompilesForTest = activeSassCompiles
): SassCompileResult {
  if (typeof request.source !== "string") {
    return { ok: false, status: 400, error: "Sass source must be a string." }
  }
  const byteLength = Buffer.byteLength(request.source, "utf8")
  if (byteLength > MAX_SASS_SOURCE_BYTES) {
    return {
      ok: false,
      status: 413,
      error: `Sass source exceeds maximum size of ${MAX_SASS_SOURCE_BYTES} bytes.`
    }
  }

  const syntax: SassSyntax = request.syntax === "indented" ? "indented" : "scss"
  const style: SassOutputStyle =
    request.style === "compressed" ? "compressed" : "expanded"
  const key = sassCacheKey(request.source, syntax, style)
  const cached = sassCache.get(key)
  if (cached !== null) return cached
  const overload = sassCompileOverloadResult(activeCompilesForTest)
  if (overload) return overload

  activeSassCompiles += 1
  const result = compileSassUncached(request.source, syntax, style, key)
  activeSassCompiles -= 1
  return result
}

const compileSassUncached = (
  source: string,
  syntax: SassSyntax,
  style: SassOutputStyle,
  key: string
): SassCompileResult => {
  try {
    const compiled = sass.compileString(source, {
      syntax,
      style,
      importers: [blockedFilesystemImporter],
      loadPaths: []
    })
    const result: Extract<SassCompileResult, { ok: true }> = {
      ok: true,
      css: compiled.css,
      syntax,
      style
    }
    sassCache.insert(key, result, Buffer.byteLength(result.css, "utf8"))
    return result
  } catch (error) {
    if (error instanceof sass.Exception) {
      const start = error.span?.start
      return {
        ok: false,
        status: 400,
        error: error.sassMessage || error.message,
        line: start !== undefined ? start.line + 1 : undefined,
        column: start !== undefined ? start.column + 1 : undefined
      }
    }
    return {
      ok: false,
      status: 400,
      error: error instanceof Error ? error.message : "Sass compilation failed."
    }
  }
}
