import assert from "node:assert/strict"
import {readFileSync, writeFileSync, mkdtempSync, rmSync} from "node:fs"
import {tmpdir} from "node:os"
import path from "node:path"
import test from "node:test"
import {spawnSync} from "node:child_process"
import {loadManifest, selectChecks} from "../../install/local/wikidot-verification/select-compat-checks.mjs"

test("manifest schema and gate identities are stable", () => {
  const manifest = loadManifest()
  assert.equal(manifest.schema, "wikijump.compat-checks.v1")
  assert.deepEqual(manifest.checks.map((check) => check.id), [
    "corpus-pinned-literals",
    "network-replay",
    "offline-syntax",
    "offline-products",
    "offline-browser",
    "wikijump-identifier-leaks"
  ])
  for (const check of manifest.checks) {
    assert.ok(Array.isArray(check.command) && check.command.length > 0, check.id)
    assert.ok(check.modes.includes("final"), check.id)
    assert.ok(check.prefixes.length > 0, check.id)
  }
})

test("rendered construct paths select the compatibility gates", () => {
  assert.deepEqual(selectChecks(["deepwell/src/services/render/html_text.rs"]), {
    checks: ["corpus-pinned-literals", "offline-syntax", "offline-products", "wikijump-identifier-leaks"]
  })
  assert.deepEqual(selectChecks(["framerail/src/lib/css/components/page.css"]), {
    checks: ["offline-products", "offline-browser"]
  })
})

test("verification harness paths select the network-denial and replay tests", () => {
  assert.deepEqual(selectChecks(["install/local/wikidot-verification/tests/browser-request-gate.test.mjs"]), {
    checks: ["network-replay"]
  })
  assert.deepEqual(selectChecks(["scripts/run-test-no-external-network.sh"]), {
    checks: ["network-replay"]
  })
})

test("selector reads newline and NUL separated path files", (t) => {
  const dir = mkdtempSync(path.join(tmpdir(), "compat-select-"))
  t.after(() => rmSync(dir, {recursive: true, force: true}))
  for (const [name, separator] of [["newline", "\n"], ["nul", "\0"]]) {
    const file = path.join(dir, name)
    writeFileSync(file, ["deepwell/src/services/render/html_text.rs", "install/local/wikidot-verification/tests/x.test.mjs", ""].join(separator))
    const result = spawnSync(process.execPath, ["install/local/wikidot-verification/select-compat-checks.mjs", "--paths-file", file], {encoding: "utf8"})
    assert.equal(result.status, 0, result.stderr)
    assert.deepEqual(JSON.parse(result.stdout), {
      checks: ["corpus-pinned-literals", "network-replay", "offline-syntax", "offline-products", "wikijump-identifier-leaks"]
    })
  }
})

test("the checked-in corpus pinned literal gate is strict and self-contained", () => {
  const manifest = loadManifest()
  const check = manifest.checks.find((entry) => entry.id === "corpus-pinned-literals")
  assert.ok(check.command.includes("--strict"))
  assert.ok(check.command.includes("install/local/wikidot-verification/fixtures/syntax-differential/preview-references.jsonl"))
  assert.equal(JSON.parse(readFileSync("install/local/wikidot-verification/compat-checks.json", "utf8")).schema, "wikijump.compat-checks.v1")
})
