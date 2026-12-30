import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import path from "node:path"
import test from "node:test"
import { fileURLToPath } from "node:url"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const source = readFileSync(path.join(root, "scripts/preflight.sh"), "utf8")

test("checkpoint preflight defaults to parallel groups", () => {
  assert.match(source, /if \[\[ -z "\$\{JOBS\}" \]\]; then\n  JOBS=0\nfi/u)
  assert.doesNotMatch(source, /^\s+JOBS=1$/mu)
  assert.match(source, /0: all; the default in/u)
})

test("final preflight caps small Rust cargo jobs and gives Deepwell the rest", () => {
  assert.match(
    source,
    /if \[\[ "\$\{MODE\}" == "final" \]\]; then\n  if \[\[ "\$\{TOTAL_CARGO_BUILD_JOBS\}" -ge 8 \]\]; then\n    SMALL_RUST_CARGO_BUILD_JOBS=4\n  else\n    SMALL_RUST_CARGO_BUILD_JOBS=\$\(\(TOTAL_CARGO_BUILD_JOBS \/ 4\)\)/u
  )
  assert.match(
    source,
    /DEEPWELL_CARGO_BUILD_JOBS=\$\(\(TOTAL_CARGO_BUILD_JOBS - SMALL_RUST_CARGO_BUILD_JOBS\)\)\n  if \[\[ "\$\{DEEPWELL_CARGO_BUILD_JOBS\}" -lt 1 \]\]; then\n    DEEPWELL_CARGO_BUILD_JOBS=1/u
  )
  assert.equal((source.match(/export CARGO_BUILD_JOBS="\$\{DEEPWELL_CARGO_BUILD_JOBS\}"/gu) ?? []).length, 1)
  assert.equal((source.match(/export CARGO_BUILD_JOBS="\$\{SMALL_RUST_CARGO_BUILD_JOBS\}"/gu) ?? []).length, 2)
})

test("framerail lint mirrors the cached parallel CI lint tools", () => {
  assert.ok(source.includes(
    "pnpm --dir framerail exec prettier --cache --cache-strategy content --cache-location node_modules/.cache/prettier/.prettier-cache --check ."
  ))
  assert.ok(source.includes(
    "pnpm --dir framerail exec eslint --cache --cache-strategy content --cache-location node_modules/.cache/eslint/.eslintcache ."
  ))
  assert.ok(source.includes("pnpm --dir framerail exec stylelint"))
  assert.ok(source.includes("pnpm --dir framerail exec tsc -p tsconfig.node-runtime.json"))
  assert.match(source, /run "framerail lint" check_framerail_lint/u)
  assert.doesNotMatch(source, /pnpm --dir framerail lint/u)
})
