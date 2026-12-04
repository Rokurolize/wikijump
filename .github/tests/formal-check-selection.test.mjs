import assert from "node:assert/strict"
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs"
import test from "node:test"
import { loadManifest, selectFormalChecks } from "../../install/local/formal/select-checks.mjs"

const manifest = loadManifest()
const byId = new Map(manifest.checks.map((check) => [check.id, check]))

test("covered product paths select their owning checks without mutations", () => {
  const selection = selectFormalChecks(["deepwell/src/services/page/service.rs"], manifest)
  assert.deepEqual(selection, {
    checks: ["content-graph", "edit-lock", "page-lifecycle"],
    mutations: [],
  })
})

test("formal implementation changes select the owning normal and mutation proof", () => {
  const selection = selectFormalChecks(["install/local/formal/page-lifecycle/extract.py"], manifest)
  assert.deepEqual(selection.checks, ["page-lifecycle"])
  assert.deepEqual(selection.mutations, ["page-lifecycle"])
})

test("nested rerender formal implementation belongs to the jobs check", () => {
  const selection = selectFormalChecks(["install/local/formal/rerender-lifecycle/TextBlockReplace.tla"], manifest)
  assert.deepEqual(selection.checks, ["jobs-import-rerender"])
  assert.deepEqual(selection.mutations, ["jobs-import-rerender"])
})

test("skill maintenance selects the owning normal and mutation proof", () => {
  const selection = selectFormalChecks([".claude/skills/verify-content-graph/SKILL.md"], manifest)
  assert.deepEqual(selection.checks, ["content-graph"])
  assert.deepEqual(selection.mutations, ["content-graph"])
})

test("selection infrastructure selects every normal check and no mutation proof", () => {
  const selection = selectFormalChecks(["install/local/formal/checks.json"], manifest)
  assert.equal(selection.checks.length, manifest.checks.length)
  assert.deepEqual(selection.mutations, [])
})

test("unrelated paths select no formal check", () => {
  assert.deepEqual(selectFormalChecks(["framerail/package.json"], manifest), { checks: [], mutations: [] })
})

test("manifest names executable checks, existing inputs, and unique ids", () => {
  assert.equal(manifest.schema, "wikijump.formal-checks.v1")
  assert.equal(new Set(manifest.checks.map((check) => check.id)).size, manifest.checks.length)
  for (const check of manifest.checks) {
    assert.ok(existsSync(check.script), check.script)
    assert.ok(statSync(check.script).mode & 0o111, check.script)
    assert.equal(new Set(check.paths).size, check.paths.length, check.id)
    for (const path of check.paths) assert.ok(existsSync(path), path)
    for (const directory of check.formalDirs) assert.ok(existsSync(directory), directory)
    if (check.skill) assert.ok(existsSync(check.skill), check.skill)
  }
})

test("extractor source-path references are owned by the manifest", () => {
  const pattern = /["']((?:deepwell|framerail|wws|install|locales|scripts)\/[^"']+\.(?:rs|ts|py|mjs|sh|yaml|yml|toml|json|sql))["']/gu
  for (const check of manifest.checks) {
    for (const directory of check.formalDirs) {
      const extractor = `${directory}extract.py`
      if (!existsSync(extractor)) continue
      const source = readFileSync(extractor, "utf8")
      for (const match of source.matchAll(pattern)) {
        assert.ok(check.paths.includes(match[1]), `${extractor} references unowned ${match[1]}`)
      }
    }
  }
})

test("verification skills bind to exactly the checks that declare them", () => {
  const skills = readdirSync(".claude/skills").filter((name) => name.startsWith("verify-"))
  for (const skill of skills) {
    const path = `.claude/skills/${skill}/SKILL.md`
    const owners = manifest.checks.filter((check) => check.skill === path)
    assert.equal(owners.length, 1, path)
  }
  assert.ok(byId.has("jobs-import-rerender"))
})
