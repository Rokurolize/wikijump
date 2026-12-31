import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import test from "node:test"

import { encodeWikidotSlugPath } from "../src/lib/wikidot/page-slug-path.ts"

test("encodeWikidotSlugPath preserves plain slugs and Wikidot category colons", () => {
  assert.equal(encodeWikidotSlugPath("scp-173"), "scp-173")
  assert.equal(
    encodeWikidotSlugPath("fragment:page-tree-child"),
    "fragment:page-tree-child"
  )
  assert.equal(encodeWikidotSlugPath("a:b:c"), "a:b:c")
  assert.equal(encodeWikidotSlugPath(""), "")
})

test("encodeWikidotSlugPath percent-encodes URL-significant and non-ASCII characters", () => {
  assert.equal(
    encodeWikidotSlugPath("cat:foo bar#hash?q=1%20/tail"),
    "cat:foo%20bar%23hash%3Fq%3D1%2520%2Ftail"
  )
  assert.equal(
    encodeWikidotSlugPath("日本語:ページ"),
    "%E6%97%A5%E6%9C%AC%E8%AA%9E:%E3%83%9A%E3%83%BC%E3%82%B8"
  )
})

test("ParentGraph encodes detail.slug before resolving the route href", () => {
  const source = readFileSync(
    resolve("src/routes/(app)/[slug]/[...extra]/ParentGraph.svelte"),
    "utf8"
  )
  assert.match(
    source,
    /import \{ encodeWikidotSlugPath \} from "\$lib\/wikidot\/page-slug-path"/u
  )
  assert.match(
    source,
    /href=\{resolveWikidotPageRoute\(encodeWikidotSlugPath\(detail\.slug\)\)\}/u
  )
})
