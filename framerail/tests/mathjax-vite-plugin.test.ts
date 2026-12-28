import assert from "node:assert/strict"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import test from "node:test"

import {
  MATHJAX_BASE_PATH,
  MATHJAX_SCRIPT_PATH
} from "../src/lib/wikidot/mathjax-assets.ts"
import { mathJaxAssets, mathJaxPlugin } from "../src/lib/wikidot/mathjax-vite-plugin.ts"
import { WIKIDOT_MATHJAX_CONFIG } from "../src/lib/wikidot/wikidot-math.ts"

type Middleware = (
  request: { url?: string },
  response: { setHeader(name: string, value: string): void; end(body: Buffer): void },
  next: () => void
) => void

test("everything Wikidot's configuration names is published, with the license", () => {
  const assets = mathJaxAssets()
  const { extensions, jax, TeX } = WIKIDOT_MATHJAX_CONFIG
  for (const path of [
    "LICENSE",
    ...jax.flatMap((name) => [`jax/${name}/config.js`, `jax/${name}/jax.js`]),
    ...extensions.map((name) => `extensions/${name}`),
    ...TeX.extensions.map((name) => `extensions/TeX/${name}`),
    "fonts/HTML-CSS/TeX/woff/MathJax_Main-Regular.woff"
  ]) {
    assert.ok(assets.has(`${MATHJAX_BASE_PATH}/${path}`), path)
  }
})

test("a different installed MathJax version is rejected", () => {
  const directory = mkdtempSync(join(tmpdir(), "wikijump-mathjax-"))
  try {
    const manifest = join(directory, "package.json")
    writeFileSync(manifest, JSON.stringify({ version: "4.0.0" }))
    assert.throws(() => mathJaxAssets(manifest), /4\.0\.0 is installed/u)
  } finally {
    rmSync(directory, { recursive: true })
  }
})

test("the development server serves only published files", () => {
  let middleware: Middleware | undefined
  const { configureServer } = mathJaxPlugin() as unknown as {
    configureServer: (server: unknown) => void
  }
  configureServer({
    middlewares: { use: (handler: Middleware) => (middleware = handler) }
  })

  const get = (url?: string) => {
    const result = { body: "", contentType: "", passed: false }
    middleware?.(
      { url },
      {
        setHeader: (_name, value) => (result.contentType = value),
        end: (body) => (result.body = body.toString())
      },
      () => (result.passed = true)
    )
    return result
  }

  const script = get(`${MATHJAX_SCRIPT_PATH}?V=2.7.7`)
  assert.match(script.contentType, /^text\/javascript/u)
  assert.match(script.body, /MathJax/u)
  assert.match(get(`${MATHJAX_BASE_PATH}/LICENSE`).contentType, /^text\/plain/u)
  assert.equal(get(`${MATHJAX_BASE_PATH}/../package.json`).passed, true)
  assert.equal(get().passed, true)
})

test("only the client build emits the assets", () => {
  const emittedBy = (name: string) => {
    const emitted: string[] = []
    const { generateBundle } = mathJaxPlugin() as unknown as {
      generateBundle: (this: unknown) => void
    }
    generateBundle.call({
      environment: { name },
      emitFile: ({ fileName }: { fileName: string }) => emitted.push(fileName)
    })
    return emitted
  }
  assert.ok(emittedBy("client").includes(MATHJAX_SCRIPT_PATH.slice(1)))
  assert.deepEqual(emittedBy("ssr"), [])
})
