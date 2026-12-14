import assert from "node:assert/strict"
import test from "node:test"

import {
  ALLOWED_MIRROR_SITES,
  JP_DUMMY_SITE_UNIX,
  OFFICIAL_WIKIDOT_BRANCHES,
  rewriteWikidotUrlToWikijump,
} from "../scripts/official-branches.mjs"

test("registers all 17 official Wikidot branches and excludes self-hosted RU", () => {
  assert.equal(OFFICIAL_WIKIDOT_BRANCHES.length, 17)
  const codes = new Set(OFFICIAL_WIKIDOT_BRANCHES.map((b) => b.code))
  assert.equal(codes.has("ru"), false)
  for (const code of [
    "cn", "cs", "de", "en", "es", "fr", "id", "int", "it",
    "jp", "ko", "pl", "pt-br", "th", "ua", "vn", "zh-tr",
  ]) {
    assert.equal(codes.has(code), true, `missing branch ${code}`)
  }
  assert.equal(ALLOWED_MIRROR_SITES.has(JP_DUMMY_SITE_UNIX), true)
  assert.equal(ALLOWED_MIRROR_SITES.has("scp-id"), true)
  assert.equal(ALLOWED_MIRROR_SITES.has("scp-wiki"), true)
  assert.equal(ALLOWED_MIRROR_SITES.has("scp-jp"), true)
})

test("rewrites Wikidot page and forum permalinks preserving exact thread and post anchors", () => {
  const origins = {
    "scp-wiki": "https://scp-wiki.wikijump.local",
    "scp-jp": "https://scp-jp.wikijump.local",
  }

  assert.equal(
    rewriteWikidotUrlToWikijump("https://scp-wiki.wikidot.com/scp-173", origins),
    "https://scp-wiki.wikijump.local/scp-173"
  )
  assert.equal(
    rewriteWikidotUrlToWikijump("https://scp-wiki.wikidot.com/forum/t-76692/scp-173#post-326022", origins),
    "https://scp-wiki.wikijump.local/forum/t-76692/scp-173#post-326022"
  )
  assert.equal(
    rewriteWikidotUrlToWikijump("https://scp-jp.wikidot.com/scp-173", origins),
    "https://scp-jp.wikijump.local/scp-173"
  )
  assert.equal(
    rewriteWikidotUrlToWikijump("https://scp-jp.wikidot.com/forum/t-689246/scp-173#post-1841643", origins),
    "https://scp-jp.wikijump.local/forum/t-689246/scp-173#post-1841643"
  )
})

test("rejects non-Wikidot hosts such as RU scpfoundation.net", () => {
  assert.throws(
    () => rewriteWikidotUrlToWikijump("https://scpfoundation.net/main", {}),
    /Unsupported non-Wikidot host/
  )
})
