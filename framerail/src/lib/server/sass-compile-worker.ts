import * as sass from "sass"

import type {
  SassCompileRequest,
  SassCompileResult,
  SassOutputStyle,
  SassSyntax
} from "./sass-compile.ts"

interface SassWorkerRequest extends SassCompileRequest {
  maxOutputBytes: number
  style: SassOutputStyle
  syntax: SassSyntax
}

const blockedFilesystemImporter: sass.Importer<"sync"> = {
  canonicalize(url) {
    throw new Error(`External or filesystem Sass imports are not permitted: ${url}`)
  },
  load() {
    return null
  }
}

const sendResult = (result: SassCompileResult) => {
  if (!process.send) {
    process.exitCode = 1
    return
  }
  process.send(result, (error) => {
    if (error) process.exitCode = 1
    process.disconnect()
  })
}

const isWorkerRequest = (value: unknown): value is SassWorkerRequest => {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false
  const request = value as Record<string, unknown>
  return (
    typeof request.source === "string" &&
    (request.syntax === "scss" || request.syntax === "indented") &&
    (request.style === "expanded" || request.style === "compressed") &&
    typeof request.maxOutputBytes === "number" &&
    Number.isSafeInteger(request.maxOutputBytes) &&
    request.maxOutputBytes > 0
  )
}

process.once("message", (message: unknown) => {
  if (!isWorkerRequest(message)) {
    sendResult({ ok: false, status: 400, error: "Invalid Sass compiler request." })
    return
  }

  try {
    const compiled = sass.compileString(message.source, {
      syntax: message.syntax,
      style: message.style,
      importers: [blockedFilesystemImporter],
      loadPaths: []
    })
    if (Buffer.byteLength(compiled.css, "utf8") > message.maxOutputBytes) {
      sendResult({
        ok: false,
        status: 413,
        error: `Sass output exceeds maximum size of ${message.maxOutputBytes} bytes.`
      })
      return
    }
    sendResult({
      ok: true,
      css: compiled.css,
      syntax: message.syntax,
      style: message.style
    })
  } catch (error) {
    if (error instanceof sass.Exception) {
      const start = error.span?.start
      sendResult({
        ok: false,
        status: 400,
        error: error.sassMessage || error.message,
        line: start !== undefined ? start.line + 1 : undefined,
        column: start !== undefined ? start.column + 1 : undefined
      })
      return
    }
    sendResult({
      ok: false,
      status: 400,
      error: error instanceof Error ? error.message : "Sass compilation failed."
    })
  }
})
