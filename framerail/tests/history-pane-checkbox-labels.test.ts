import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

const REVISION_FILTER_IDS = [
  "rev-type-all",
  "rev-type-source",
  "rev-type-title",
  "rev-type-move",
  "rev-type-tags",
  "rev-type-meta",
  "rev-type-files"
] as const

test("HistoryPane associates every revision filter checkbox with a label", async () => {
  const source = await readFile(
    new URL("../src/routes/(app)/[slug]/[...extra]/HistoryPane.svelte", import.meta.url),
    "utf8"
  )

  for (const id of REVISION_FILTER_IDS) {
    const pattern = new RegExp(
      `<label\\s+for="${id}"[^>]*>[\\s\\S]*?<input[\\s\\S]*?id="${id}"[\\s\\S]*?</label>`
    )
    assert.match(source, pattern, `expected <label for="${id}"> wrapping #${id}`)
  }
})
