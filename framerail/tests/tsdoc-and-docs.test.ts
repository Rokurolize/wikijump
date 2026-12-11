import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { describe, it } from "node:test"

import { lintTsdocSource, validateTsdocComment } from "../../scripts/tsdoc-lint.mjs"
import {
  API_ENDPOINT_DOCS,
  COMPONENT_DOCS,
  DEVELOPER_DOC_SECTIONS
} from "../src/lib/docs/developer-docs.ts"
import {
  filterRosettaEntries,
  MEDIAWIKI_ROSETTA_ENTRIES
} from "../src/lib/docs/mediawiki-rosetta.ts"

describe("TSDoc conformance linter (#3104)", () => {
  it("accepts valid TSDoc and flags JSDoc syntax violations", () => {
    const valid = validateTsdocComment(
      "Computes sum.\n * @param a - First operand\n * @returns Sum of operands"
    )
    assert.deepEqual(valid, [])

    const invalid = validateTsdocComment(
      "Bad JSDoc.\n * @param {number} a First operand\n * @return {number} sum\n * @bogustag x"
    )
    assert.ok(
      invalid.length >= 3,
      `Expected >=3 TSDoc issues, got: ${invalid.join("; ")}`
    )
  })

  it("passes cleanly on new editor and docs TypeScript modules", () => {
    for (const rel of [
      "../src/lib/editor/rtl-locale.ts",
      "../src/lib/editor/state.ts",
      "../src/lib/editor/settings.ts",
      "../src/lib/docs/mediawiki-rosetta.ts",
      "../src/lib/docs/developer-docs.ts"
    ]) {
      const src = readFileSync(resolve(import.meta.dirname, rel), "utf8")
      const diags = lintTsdocSource(src)
      assert.deepEqual(diags, [], `TSDoc issues in ${rel}: ${JSON.stringify(diags)}`)
    }
  })
})

describe("Developer documentation portal & MediaWiki Rosetta (#3102, #3267)", () => {
  it("exposes all core developer documentation sections and API/component refs", () => {
    assert.ok(DEVELOPER_DOC_SECTIONS.length >= 7)
    assert.ok(API_ENDPOINT_DOCS.some((e) => e.method === "openapi_spec"))
    assert.ok(API_ENDPOINT_DOCS.some((e) => e.method === "wikigrep_search"))
    assert.ok(COMPONENT_DOCS.some((c) => c.name === "WikitextEditor"))
    assert.ok(COMPONENT_DOCS.some((c) => c.name === "SheafSettingsMenu"))
  })

  it("provides searchable MediaWiki to Wikijump FTML Rosetta mappings", () => {
    assert.ok(MEDIAWIKI_ROSETTA_ENTRIES.length >= 20)
    const mathHits = filterRosettaEntries("latex")
    assert.ok(mathHits.some((e) => e.wikijump.includes("[[math]]")))
    const templateHits = filterRosettaEntries("infobox")
    assert.ok(templateHits.some((e) => e.wikijump.includes("[[include")))
    assert.equal(filterRosettaEntries("").length, MEDIAWIKI_ROSETTA_ENTRIES.length)
  })
})
