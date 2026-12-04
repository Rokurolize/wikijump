import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import path from "node:path"
import test from "node:test"
import { fileURLToPath } from "node:url"

import {
  checkDeviationRegistry,
  deviationRegistryProblems,
  loadDeviationRegistry
} from "../scripts/check-ftml-boundary-deviations.mjs"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const registry = loadDeviationRegistry(root)
const clone = () => JSON.parse(JSON.stringify(registry))

test("the FTML boundary deviation registry is valid", () => {
  assert.doesNotThrow(() => checkDeviationRegistry(root))
  assert.deepEqual(deviationRegistryProblems(root, registry), [])
})

test("duplicate deviation ids are rejected", () => {
  const changed = clone()
  changed.deviations[1].id = changed.deviations[0].id
  assert.ok(deviationRegistryProblems(root, changed).some((problem) => problem.includes("duplicate id")))
})

test("missing notes and source paths are rejected", () => {
  const missingNote = clone()
  missingNote.deviations[0].note = "docs/ftml-boundary-deviations/missing.md"
  assert.ok(deviationRegistryProblems(root, missingNote).some((problem) => problem.includes("missing note")))

  const missingSource = clone()
  missingSource.deviations[0].shim.source_paths[0] = "deepwell/src/missing.rs"
  assert.ok(deviationRegistryProblems(root, missingSource).some((problem) => problem.includes("missing source path")))
})

test("machine-owned migration and review fields are required", () => {
  const missingMigration = clone()
  missingMigration.deviations[0].migration_condition = ""
  assert.ok(deviationRegistryProblems(root, missingMigration).some((problem) => problem.includes("migration_condition")))

  const noPinReview = clone()
  noPinReview.deviations[0].review_trigger.ftml_pin = false
  assert.ok(deviationRegistryProblems(root, noPinReview).some((problem) => problem.includes("ftml_pin")))
})

test("registered notes cannot duplicate machine-owned sections", () => {
  const note = `${readFileSync(new URL(`../../${registry.deviations[0].note}`, import.meta.url), "utf8")}\n## Migration condition\n\nduplicated prose\n`
  assert.ok(deviationRegistryProblems(root, registry, {[registry.deviations[0].note]: note}).some((problem) => problem.includes("duplicates machine-owned section")))
})

test("shim symbols must be named by the note and present in source", () => {
  const missingSymbol = clone()
  missingSymbol.deviations[0].shim.symbols[0] = "missing_shim_symbol"
  const problems = deviationRegistryProblems(root, missingSymbol)
  assert.ok(problems.some((problem) => problem.includes("note does not name shim symbol")))
  assert.ok(problems.some((problem) => problem.includes("sources do not contain shim symbol")))
})
