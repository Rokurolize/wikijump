import assert from "node:assert/strict"
import test from "node:test"

import {
  addTagsToList,
  computeTagDiff,
  DEFAULT_PAGE_TAGS_HELP_COPY,
  parseTagsInput,
  resolvePageTagsHelpCopy,
  toggleTagInList
} from "../src/lib/tag-editor.ts"
import { buildAdvancedTagSearchQuery } from "../src/lib/tag-search.ts"

test("parseTagsInput lowercases, splits whitespace/commas, and deduplicates", () => {
  assert.deepEqual(parseTagsInput(" SCP, safe  SCP  euclid "), ["scp", "safe", "euclid"])
})

test("computeTagDiff separates added, removed, and unchanged tags", () => {
  const diff = computeTagDiff(["scp", "safe", "horror"], ["scp", "euclid", "horror"])
  assert.deepEqual(diff, {
    added: ["euclid"],
    removed: ["safe"],
    unchanged: ["scp", "horror"],
    hasChanges: true
  })
})

test("toggleTagInList and addTagsToList update selections cleanly", () => {
  assert.deepEqual(toggleTagInList(["scp", "safe"], "safe"), ["scp"])
  assert.deepEqual(toggleTagInList(["scp"], "Keter"), ["scp", "keter"])
  assert.deepEqual(addTagsToList(["scp"], "safe, scp euclid"), ["scp", "safe", "euclid"])
})

test("resolvePageTagsHelpCopy prefers site custom copy and falls back to default", () => {
  assert.equal(resolvePageTagsHelpCopy(null), DEFAULT_PAGE_TAGS_HELP_COPY)
  assert.equal(resolvePageTagsHelpCopy("   "), DEFAULT_PAGE_TAGS_HELP_COPY)
  assert.equal(
    resolvePageTagsHelpCopy("  See /tag-guide for approved tags.  "),
    "See /tag-guide for approved tags."
  )
})

test("buildAdvancedTagSearchQuery builds unified tag, author, date, and text queries", () => {
  assert.equal(
    buildAdvancedTagSearchQuery({
      includeTags: ["SCP"],
      excludeTags: ["joke"],
      anyOfTagGroups: [["horror", "mystery"]],
      xorTagGroups: [["safe", "euclid", "keter"]],
      authors: ["alice", "bob"],
      categories: ["_default"],
      createdAfter: "2025-01-01",
      updatedBefore: "2026-12-10",
      textQuery: "containment"
    }),
    "+scp -joke horror|mystery safe^euclid^keter author:alice,bob category:_default created>=2025-01-01 updated<=2026-12-10 containment"
  )
})
