import assert from "node:assert/strict"
import {cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from "node:fs"
import path from "node:path"
import os from "node:os"
import {pathToFileURL} from "node:url"
import test from "node:test"
import {fileURLToPath} from "node:url"

import {validateSpecificationCorpus} from "../../scripts/check-wikidot-spec-corpus.mjs"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")

test("the converted syntax and data-form specification corpus is schema-valid and catalog-complete", () => {
  assert.deepEqual(validateSpecificationCorpus(), [])
  const syntax = JSON.parse(readFileSync(path.join(root, "docs/wikidot-specifications/conformance/syntax-data-forms.json"), "utf8"))
  const modules = JSON.parse(readFileSync(path.join(root, "docs/wikidot-specifications/conformance/modules.json"), "utf8"))
  assert.equal(syntax.features.length, 63)
  assert.equal(syntax.features.reduce((count, feature) => count + feature.evidence.length, 0), 68)
  const finalSpecs = JSON.parse(readFileSync(path.join(root, "docs/wikidot-specifications/conformance/platform-api-site-structure-layout.json"), "utf8"))
  assert.equal(modules.features.length, 81)
  assert.equal(modules.features.reduce((count, feature) => count + feature.evidence.length, 0), 80)
  assert.equal(finalSpecs.features.length, 73)
  assert.equal(finalSpecs.features.reduce((count, feature) => count + feature.evidence.length, 0), 85)
  assert.ok([...syntax.features, ...modules.features, ...finalSpecs.features].every((feature) => feature.evidence.every((evidence) => evidence.lines.length > 0)))
})

test("the specification corpus validator rejects conversion drift", () => {
  const temporary = mkdtempSync(path.join(os.tmpdir(), "wikidot-spec-corpus-"))
  try {
    cpSync(path.join(root, "docs/wikidot-specifications"), path.join(temporary, "docs/wikidot-specifications"), {recursive: true})
    const artifactPath = path.join(temporary, "docs/wikidot-specifications/conformance/syntax-data-forms.json")
    const artifact = JSON.parse(readFileSync(artifactPath, "utf8"))
    artifact.features[0].evidence[0].lines.pop()
    writeFileSync(artifactPath, JSON.stringify(artifact))
    assert.notDeepEqual(validateSpecificationCorpus(pathToFileURL(`${temporary}/`)), [])
  } finally {
    rmSync(temporary, {recursive: true, force: true})
  }
})

test("specification corpus changes select the workflow policy harness in local and targeted CI", () => {
  const classifier = readFileSync(path.join(root, ".github/scripts/classify-changes.mjs"), "utf8")
  const workflow = readFileSync(path.join(root, ".github/workflows/pr-checks.yml"), "utf8")
  assert.match(classifier, /docs\/wikidot-specifications\//u)
  assert.match(workflow, /docs\/wikidot-specifications\/\*\) policy=1/u)
  assert.match(workflow, /wikidot-spec-corpus\.test\.mjs/u)
})
