import { fork } from "node:child_process"
import type { ChildProcess } from "node:child_process"
import { createHash } from "node:crypto"
import { existsSync } from "node:fs"
import { dirname, resolve } from "node:path"

import { createByteLimitedLru } from "./cache/article-response/local-lru.ts"

export const MAX_SASS_SOURCE_BYTES = 200_000
export const MAX_SASS_OUTPUT_BYTES = 2_000_000
export const MAX_SASS_CACHE_ENTRIES = 32
export const MAX_SASS_CACHE_BYTES = 2_000_000
export const SASS_CACHE_TTL_MS = 5 * 60 * 1000
export const MAX_SASS_CONCURRENT_COMPILES = 1
export const SASS_COMPILE_TIMEOUT_MS = 5_000
export const SASS_WORKER_OLD_GENERATION_MB = 128
export const SASS_WORKER_YOUNG_GENERATION_MB = 16
export const MAX_SASS_COMPILES_PER_CLIENT = 6
export const SASS_CLIENT_RATE_WINDOW_MS = 60_000
const MAX_TRACKED_SASS_CLIENTS = 4_096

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

interface SassClientWindow {
  count: number
  startedAt: number
}

const sassCache = createByteLimitedLru<Extract<SassCompileResult, { ok: true }>>({
  now: () => Date.now(),
  ttlMs: SASS_CACHE_TTL_MS,
  maxEntries: MAX_SASS_CACHE_ENTRIES,
  maxBytes: MAX_SASS_CACHE_BYTES
})
const sassClientWindows = new Map<string, SassClientWindow>()
let activeSassCompiles = 0

const sassCacheKey = (source: string, syntax: SassSyntax, style: SassOutputStyle) =>
  `${syntax}:${style}:${createHash("sha256").update(source).digest("hex")}`

const findSassWorkerPath = () => {
  let directory = import.meta.dirname
  while (true) {
    const candidate = resolve(directory, "src/lib/server/sass-compile-worker.ts")
    if (existsSync(candidate)) return candidate
    const parent = dirname(directory)
    if (parent === directory) {
      throw new Error("Sass compiler worker is missing from the Framerail runtime.")
    }
    directory = parent
  }
}

const SASS_WORKER_PATH = findSassWorkerPath()

const sassResourceLimitResult = (): Extract<SassCompileResult, { ok: false }> => ({
  ok: false,
  status: 503,
  error: "Sass compilation exceeded its resource limits."
})

const isSassCompileResult = (value: unknown): value is SassCompileResult => {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false
  const result = value as Record<string, unknown>
  if (result.ok === true) {
    return (
      typeof result.css === "string" &&
      Buffer.byteLength(result.css, "utf8") <= MAX_SASS_OUTPUT_BYTES &&
      (result.syntax === "scss" || result.syntax === "indented") &&
      (result.style === "expanded" || result.style === "compressed")
    )
  }
  return (
    result.ok === false &&
    (result.status === 400 || result.status === 413) &&
    typeof result.error === "string" &&
    (result.line === undefined ||
      (typeof result.line === "number" && Number.isSafeInteger(result.line))) &&
    (result.column === undefined ||
      (typeof result.column === "number" && Number.isSafeInteger(result.column)))
  )
}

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

export const sassClientRateLimitResult = (
  clientId: string,
  now = Date.now()
): Extract<SassCompileResult, { ok: false }> | undefined => {
  const current = sassClientWindows.get(clientId)
  if (!current || now - current.startedAt >= SASS_CLIENT_RATE_WINDOW_MS) {
    sassClientWindows.delete(clientId)
    while (sassClientWindows.size >= MAX_TRACKED_SASS_CLIENTS) {
      const oldest = sassClientWindows.keys().next().value
      if (oldest === undefined) break
      sassClientWindows.delete(oldest)
    }
    sassClientWindows.set(clientId, { count: 1, startedAt: now })
    return undefined
  }
  if (current.count >= MAX_SASS_COMPILES_PER_CLIENT) {
    return {
      ok: false,
      status: 429,
      error: "Sass compilation rate limit exceeded. Please retry shortly."
    }
  }
  current.count += 1
  return undefined
}

export async function compileSassSource(
  request: SassCompileRequest,
  activeCompilesForTest = activeSassCompiles
): Promise<SassCompileResult> {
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
  try {
    const result = await compileSassUncached(request.source, syntax, style)
    if (result.ok) {
      sassCache.insert(key, result, Buffer.byteLength(result.css, "utf8"))
    }
    return result
  } finally {
    activeSassCompiles -= 1
  }
}

const compileSassUncached = (
  source: string,
  syntax: SassSyntax,
  style: SassOutputStyle
): Promise<SassCompileResult> =>
  new Promise((resolveResult) => {
    let child: ChildProcess
    try {
      child = fork(SASS_WORKER_PATH, {
        env: { NODE_ENV: process.env.NODE_ENV ?? "production" },
        execArgv: [
          `--max-old-space-size=${SASS_WORKER_OLD_GENERATION_MB}`,
          `--max-semi-space-size=${SASS_WORKER_YOUNG_GENERATION_MB}`
        ],
        serialization: "json",
        stdio: ["ignore", "ignore", "ignore", "ipc"]
      })
    } catch {
      resolveResult(sassResourceLimitResult())
      return
    }

    let settled = false
    const complete = (result: SassCompileResult, terminate: boolean) => {
      if (settled) return
      settled = true
      clearTimeout(timeout)
      if (terminate) child.kill("SIGKILL")
      resolveResult(result)
    }
    const timeout = setTimeout(
      () => complete(sassResourceLimitResult(), true),
      SASS_COMPILE_TIMEOUT_MS
    )

    child.once("message", (message: unknown) => {
      complete(
        isSassCompileResult(message) ? message : sassResourceLimitResult(),
        true
      )
    })
    child.once("error", () => complete(sassResourceLimitResult(), true))
    child.once("exit", () => complete(sassResourceLimitResult(), false))
    child.send(
      { source, syntax, style, maxOutputBytes: MAX_SASS_OUTPUT_BYTES },
      (error) => {
        if (error) complete(sassResourceLimitResult(), true)
      }
    )
  })
