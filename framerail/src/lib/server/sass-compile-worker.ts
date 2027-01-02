import * as sass from "sass"

import {
  MAX_SASS_ERROR_BYTES,
  MAX_SASS_OUTPUT_BYTES,
  MAX_SASS_SOURCE_BYTES
} from "./sass-compile-protocol.ts"
import type { SassCompileRequest, SassCompileResult } from "./sass-compile-protocol.ts"

export const blockedFilesystemImporter: sass.Importer<"sync"> = {
  canonicalize(url) {
    throw new Error(`External or filesystem Sass imports are not permitted: ${url}`)
  },
  load() {
    return null
  }
}

const isWorkerRequest = (value: unknown): value is Required<SassCompileRequest> => {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false
  const request = value as Record<string, unknown>
  return (
    typeof request.source === "string" &&
    Buffer.byteLength(request.source, "utf8") <= MAX_SASS_SOURCE_BYTES &&
    (request.syntax === "scss" || request.syntax === "indented") &&
    (request.style === "expanded" || request.style === "compressed")
  )
}

export function compileWorkerRequest(message: unknown): SassCompileResult {
  if (!isWorkerRequest(message)) {
    return { ok: false, status: 400, error: "Invalid Sass compiler request." }
  }

  const { source, syntax, style } = message
  try {
    const { css } = sass.compileString(source, {
      syntax,
      style,
      importers: [blockedFilesystemImporter],
      loadPaths: []
    })
    if (Buffer.byteLength(css, "utf8") > MAX_SASS_OUTPUT_BYTES) {
      return {
        ok: false,
        status: 413,
        error: `Sass output exceeds maximum size of ${MAX_SASS_OUTPUT_BYTES} bytes.`
      }
    }
    return { ok: true, css, syntax, style }
  } catch (error) {
    return sassCompileError(error)
  }
}

export function sassCompileError(error: unknown): SassCompileResult {
  if (!(error instanceof sass.Exception)) {
    return { ok: false, status: 400, error: "Sass compilation failed." }
  }
  const start = error.span?.start
  const diagnostic = error.sassMessage || error.message
  return {
    ok: false,
    status: 400,
    error:
      Buffer.byteLength(diagnostic, "utf8") <= MAX_SASS_ERROR_BYTES
        ? diagnostic
        : "Sass diagnostic exceeds maximum size.",
    line: start !== undefined ? start.line + 1 : undefined,
    column: start !== undefined ? start.column + 1 : undefined
  }
}

process.once("message", (message: unknown) => {
  process.send?.(compileWorkerRequest(message), () => process.disconnect?.())
})
