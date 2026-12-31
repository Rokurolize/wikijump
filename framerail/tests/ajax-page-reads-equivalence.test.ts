import assert from "node:assert/strict"
import test from "node:test"

import * as current from "../src/lib/server/ajax-module-connector-page-reads.ts"
import * as baseline from "./fixtures/ajax-page-reads-before-label-cache.ts"
import { seededRandom } from "./seeded-random.ts"

const random = seededRandom(9)
const integer = (limit: number) => Math.floor(random() * limit)
const pick = <T>(items: readonly T[]): T => items[integer(items.length)]
const list = <T>(limit: number, item: () => T) =>
  Array.from({ length: integer(limit) }, item)
const text = () =>
  pick([
    "",
    "plain",
    " spaced ",
    'O\'Neil & <b>"Sons"</b>',
    "&amp; &#39; $& $1",
    "back\\slash\r\nnewline",
    "日本語'\"<>&",
    "é𝄞"
  ])

const revision = (): current.WikidotHistoryRevision => ({
  revision_id: integer(1_000_000),
  revision_type: pick(["create", "move", "regular"]),
  revision_number: integer(50),
  timeline_number: pick([undefined, 0, integer(50)]),
  history_kind: pick([undefined, "page", "file"]),
  history_row_id: pick([undefined, `file-'${integer(99)}"`]),
  history_action_revision_id: pick([undefined, null, integer(99)]),
  created_at: pick(["2023-11-14T22:46:40Z", "1999-01-02T03:04:05Z", "invalid"]),
  user_id: integer(99_999),
  author: pick([
    null,
    {
      "user-id": integer(99_999),
      "user-slug": text(),
      "user-name": text(),
      "user-karma": integer(8) - 1,
      "user-avatar-data": pick(["", "http://a.example/?a=1&b='2'", text()]),
      "user-profile-url": pick(["http://www.wikidot.com/user:info/a'b", text()])
    }
  ]),
  changes: list(4, () => pick(["wikitext", "tags", "files", "title", "slug"])),
  comments: pick([null, text()]),
  slug: pick([undefined, null, text()]),
  wikitext: pick([null, text()]),
  compiled_body_html: pick([null, `<p>${text()}</p>`])
})

const file = (): current.WikidotPageFileListItem => ({
  file_id: integer(9_999),
  name: text(),
  mime: pick(["image/png", "text/x-'a\"&<b>"]),
  size: pick([0, 1, 1_023, 1_024, 5_000_000]),
  content_type_label: pick([undefined, null, " ", text()]),
  content_type_description: pick([undefined, null, " ", text()])
})

const vote = (): current.WikidotWhoRatedVote => ({
  user_id: integer(99_999),
  user: pick([
    null,
    { "user-id": integer(99_999), "user-name": text(), "user-slug": text() }
  ]),
  value: pick([1, -1])
})

type Renderers = typeof current
const assertSameBytes = (render: (renderers: Renderers) => string) => {
  assert.equal(render(current), render(baseline))
}

test("every page-read renderer keeps its output bytes for seeded inputs", () => {
  for (let index = 0; index < 5_000; index += 1) {
    const revisions = list(6, revision)
    const locale = pick([undefined, "en", "ja", "ja-JP", "JA", "de", ""])
    assertSameBytes((page) => page.renderWikidotPageRevisionList(revisions, locale))

    const [single = revision()] = revisions
    assertSameBytes((page) => page.renderWikidotPageRevisionSource(single))
    assertSameBytes((page) => page.renderWikidotPageRevisionVersion(single))

    const files = list(5, file)
    const slug = text()
    const options = pick([
      undefined,
      { pageId: integer(99) },
      { pageId: 0.5, totalCount: integer(3), totalBytes: integer(9_999) }
    ])
    assertSameBytes((page) => page.renderWikidotPageFiles(slug, files, options))

    const votes = list(5, vote)
    assertSameBytes((page) => page.renderWikidotWhoRated(votes))

    const tags = list(5, () => ({
      name: text(),
      content: text(),
      all_pages: random() < 0.5
    }))
    assertSameBytes((page) => page.renderWikidotEditMeta(tags))

    const source = text() + text()
    assertSameBytes((page) => page.renderWikidotViewSource(source))
    assertSameBytes((page) => page.renderWikidotForumPostSource(pick([source])))
  }
  assertSameBytes((page) => page.renderWikidotForumPostSource(null))
  assertSameBytes((page) => page.renderWikidotWhoRatedUnavailable())
})

test("an unencodable page slug fails only when a file row needs it", () => {
  const options = { totalCount: 1, totalBytes: 1 }
  for (const page of [baseline, current]) {
    assert.match(page.renderWikidotPageFiles("\ud800", [], options), /Total files: 1/u)
    assert.throws(
      () => page.renderWikidotPageFiles("\ud800", [file()], options),
      URIError
    )
  }
})

test("history labels do not leak between alternating locales", () => {
  const revisions = [
    { ...revision(), revision_type: "create", history_kind: "page" as const },
    { ...revision(), revision_type: "create", history_kind: "page" as const }
  ]
  for (const locale of ["en", "ja", "en", "ja"]) {
    const html = current.renderWikidotPageRevisionList(revisions, locale)
    assert.equal(html, baseline.renderWikidotPageRevisionList(revisions, locale))
    assert.equal(html.includes("新しいページ"), locale === "ja")
    assert.equal(html.includes("new page created"), locale === "en")
  }
})
