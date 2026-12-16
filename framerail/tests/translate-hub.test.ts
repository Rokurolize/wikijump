import assert from "node:assert/strict"
import test from "node:test"
import {
  compareUrl,
  sourceDiffUrl,
  defaults,
  limit,
  normalizeSlug,
  readRecent,
  remember,
  saveRecent
} from "../src/lib/translate-hub.ts"
import { parseParallelCompareParams } from "../src/lib/translate-compare.ts"

const pair = {
  sourceSite: defaults.sourceSite,
  targetSite: defaults.targetSite,
  slug: "theme:basalt",
  offset: 0,
  fragment: "見出し 1"
}

test("normalizes pasted slugs and page URLs without accepting unrelated paths", () => {
  for (const value of [
    " /Theme:Basalt/ ",
    "https://scp-wiki.wikidot.com/theme%3Abasalt/offset/2?q=x#top",
    "theme:basalt#top"
  ]) {
    assert.equal(normalizeSlug(value), pair.slug)
  }
  for (const value of ["", "/", "bad slug", "%zz", "https://", "a/b"]) {
    assert.equal(normalizeSlug(value), "")
  }
})

test("launch URL round trips through the compare parser", () => {
  const url = new URL(compareUrl(pair), "https://example.org")
  assert.equal(url.pathname, "/translate/compare")
  assert.deepEqual(parseParallelCompareParams(url.searchParams, url.hash), {
    ...defaults,
    sourceSlug: pair.slug,
    targetSlug: pair.slug,
    offset: 0,
    fragment: pair.fragment
  })
})

test("recent pairs retain direction and replace previous positions, newest first", () => {
  const reverse = { ...pair, sourceSite: pair.targetSite, targetSite: pair.sourceSite }
  const updated = { ...pair, offset: 5 }
  assert.deepEqual(remember([reverse, pair], updated), [updated, reverse])
  const many = Array.from({ length: limit + 2 }, (_, i) => ({ ...pair, slug: String(i) }))
  assert.equal(remember(many, pair).length, limit)
  let data = ""
  const storage = {
    setItem: (_key: string, value: string) => {
      data = value
    },
    getItem: () => data
  }
  assert.ok(saveRecent([pair, pair, ...many], storage))
  assert.deepEqual(readRecent(storage), [pair, ...many.slice(0, limit - 1)])
  saveRecent([], storage)
  assert.deepEqual(readRecent(storage), [])
})

test("handles SSR, blocked storage and invalid records", () => {
  const fail = () => {
    throw new Error("blocked")
  }
  assert.deepEqual(readRecent(), [])
  assert.deepEqual(readRecent({ getItem: fail }), [])
  assert.equal(saveRecent([], { setItem: fail }), false)
  for (const raw of [
    "{",
    "{}",
    JSON.stringify([
      null,
      {},
      { ...pair, fragment: "\ud800" },
      { ...pair, sourceSite: "unknown" },
      { ...pair, offset: 100 }
    ])
  ]) {
    assert.deepEqual(readRecent({ getItem: () => raw }), [])
  }
})

test("hub source diff uses the same sites and slugs as compare", () => {
  const diff = new URL(sourceDiffUrl(pair), "https://example.org")
  const compare = new URL(compareUrl(pair), diff)
  assert.equal(diff.pathname, "/translate/source-diff")
  compare.searchParams.delete("offset")
  assert.equal(diff.search, compare.search)
  assert.equal(diff.hash, "")
})
