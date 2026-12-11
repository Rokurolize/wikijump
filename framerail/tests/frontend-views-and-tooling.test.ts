import assert from "node:assert/strict"
import { access, readFile } from "node:fs/promises"
import { resolve } from "node:path"
import { test } from "node:test"
import { fileURLToPath } from "node:url"

import { MIGRATED_FRONTEND_VIEWS } from "../src/lib/frontend-views.ts"
import vitestConfig from "../vitest.config.ts"

const framerailRoot = fileURLToPath(new URL("..", import.meta.url))

test("all migrated frontend views in the registry exist on disk", async () => {
  assert.ok(MIGRATED_FRONTEND_VIEWS.length >= 7)
  for (const view of MIGRATED_FRONTEND_VIEWS) {
    await access(resolve(framerailRoot, view.sourceFile))
  }
})

test("ftml-components package exposes styles and component entrypoint", async () => {
  const pkgRaw = await readFile(
    resolve(framerailRoot, "packages/ftml-components/package.json"),
    "utf8"
  )
  const pkg = JSON.parse(pkgRaw) as { name: string; exports: Record<string, string> }
  assert.equal(pkg.name, "@wikijump/ftml-components")
  assert.equal(pkg.exports["./lib/index.css"], "./src/styles/index.scss")
  await access(resolve(framerailRoot, "packages/ftml-components/src/styles/index.scss"))
  await access(resolve(framerailRoot, "packages/ftml-components/src/styles/_body.scss"))
  await access(resolve(framerailRoot, "packages/ftml-components/src/styles/_math.scss"))
})

test("vitest configuration targets Framerail unit tests", () => {
  assert.deepEqual(vitestConfig.test.include, ["tests/**/*.test.{ts,js}"])
  assert.equal(vitestConfig.test.environment, "node")
})
