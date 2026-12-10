import * as sass from "sass"

export const MAX_SASS_SOURCE_BYTES = 200_000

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

export function compileSassSource(request: SassCompileRequest): SassCompileResult {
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

  try {
    const compiled = sass.compileString(request.source, {
      syntax,
      style,
      importers: [blockedFilesystemImporter],
      loadPaths: []
    })
    return {
      ok: true,
      css: compiled.css,
      syntax,
      style
    }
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
