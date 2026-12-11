#!/usr/bin/env node
import { spawnSync } from "node:child_process"
import { mkdirSync } from "node:fs"
import { dirname, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..")
const framerailDir = resolve(root, "framerail")
const coverageDir = resolve(framerailDir, "coverage")
mkdirSync(coverageDir, { recursive: true })

const args = process.argv.slice(2)
const targets = args.length > 0 ? args : ["tests/wave28-core-sweep.test.ts"]
const lcovPath = resolve(coverageDir, "lcov.info")

const result = spawnSync(
  process.execPath,
  [
    "--experimental-test-coverage",
    "--test",
    "--test-reporter=lcov",
    `--test-reporter-destination=${lcovPath}`,
    "--test-reporter=spec",
    "--test-reporter-destination=stdout",
    ...targets
  ],
  { cwd: framerailDir, stdio: "inherit" }
)

process.exit(result.status ?? 1)
