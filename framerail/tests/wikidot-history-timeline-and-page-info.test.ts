import assert from "node:assert/strict"
import test from "node:test"

import { mergeWikidotHistoryTimeline } from "../src/lib/server/wikidot-history-timeline.ts"

import {
  buildWikidotPageInfoParts,
  buildWikidotPageInfoText,
  encodeWikidotDateFormat,
  formatWikidotRelativeAge,
  formatWikidotSourceDate,
  WIKIDOT_PAGE_INFO_DATE_FORMAT
} from "../src/lib/wikidot/wikidot-page-info.ts"

type PageRevision = Parameters<typeof mergeWikidotHistoryTimeline>[0][number]
type FileRevision = Parameters<typeof mergeWikidotHistoryTimeline>[1][number]

const author = {
  "user-id": 11,
  "user-slug": "timeline-editor",
  "user-name": "Timeline Editor",
  "user-karma": 3,
  "user-avatar-data": "",
  "user-profile-url": "https://www.wikidot.com/user:info/timeline-editor"
}

const pageRevision = (overrides: Partial<PageRevision> = {}): PageRevision => ({
  revision_id: 100,
  revision_number: 10,
  created_at: "2026-01-01T00:00:00Z",
  page_id: 7,
  site_id: 1,
  user_id: 11,
  author,
  changes: ["wikitext"],
  comments: null,
  ...overrides
})

const fileRevision = (overrides: Partial<FileRevision> = {}): FileRevision => ({
  revision_id: 200,
  revision_number: 0,
  revision_type: "regular",
  created_at: "2026-01-01T00:00:01Z",
  file_id: 4,
  page_id: 7,
  site_id: 1,
  user_id: 11,
  author,
  changes: ["blob"],
  comments: null,
  ...overrides
})

test("merges an empty history without inventing rows", () => {
  assert.deepEqual(mergeWikidotHistoryTimeline([], [], 0), [])
})

test("keeps page rows ordered newest first and assigns descending timeline numbers", () => {
  const history = mergeWikidotHistoryTimeline(
    [
      pageRevision({
        revision_id: 9,
        revision_number: 2,
        created_at: "2026-01-02T00:00:00Z"
      }),
      pageRevision({
        revision_id: 8,
        revision_number: 1,
        created_at: "2026-01-01T00:00:00Z"
      }),
      pageRevision({
        revision_id: 7,
        revision_number: 3,
        created_at: "2026-01-01T00:00:00Z"
      })
    ],
    [],
    8
  )

  assert.deepEqual(
    history.map(({ history_kind, revision_id, history_row_id, timeline_number }) => [
      history_kind,
      revision_id,
      history_row_id,
      timeline_number
    ]),
    [
      ["page", 9, "9", 7],
      ["page", 8, "8", 6],
      ["page", 7, "7", 5]
    ]
  )
})

test("uses the surrounding page revision for fast file attribution", () => {
  const history = mergeWikidotHistoryTimeline(
    [
      pageRevision({
        revision_id: 10,
        revision_number: 1,
        created_at: "2026-01-01T00:00:00Z"
      }),
      pageRevision({
        revision_id: 20,
        revision_number: 2,
        created_at: "2026-01-01T00:00:01Z"
      }),
      pageRevision({
        revision_id: 30,
        revision_number: 3,
        created_at: "2026-01-03T00:00:00Z"
      })
    ],
    [
      fileRevision({ revision_id: 20, created_at: "2026-01-02T00:00:00Z" }),
      fileRevision({ revision_id: 40, created_at: "2026-01-04T00:00:00Z" })
    ],
    5
  )

  assert.deepEqual(
    history.map((entry) => [
      entry.history_kind,
      entry.revision_id,
      entry.page_revision_number,
      entry.history_action_revision_id,
      entry.history_row_id,
      entry.changes
    ]),
    [
      ["file", 40, 3, 30, "40", ["files"]],
      ["page", 30, 3, undefined, "30", ["wikitext"]],
      ["file", 20, 2, 20, "file-20", ["files"]],
      ["page", 20, 2, undefined, "20", ["wikitext"]],
      ["page", 10, 1, undefined, "10", ["wikitext"]]
    ]
  )
  assert.deepEqual(history[0].changes, ["files"])
  assert.equal(history[0].wikitext, null)
  assert.equal(history[0].compiled_body_html, null)
  assert.equal(history[0].compiled_body_styles, null)
  assert.equal(history[0].compiled_top_bar_html, null)
  assert.equal(history[0].compiled_side_bar_html, null)
  assert.equal(history[0].compiled_at, null)
  assert.equal(history[0].compiled_generator, null)
})

test("falls back to the earliest page for a prehistory file and null for an empty page set", () => {
  const earliest = pageRevision({
    revision_id: 51,
    revision_number: 5,
    created_at: "2026-01-02T00:00:00Z"
  })
  const history = mergeWikidotHistoryTimeline(
    [earliest, pageRevision({ revision_id: 52, created_at: "2026-01-03T00:00:00Z" })],
    [
      fileRevision({ revision_id: 61, created_at: "2026-01-01T00:00:00Z" }),
      fileRevision({ revision_id: 62, created_at: "not a date" })
    ],
    4
  )

  assert.equal(
    history.find((entry) => entry.revision_id === 61)?.history_action_revision_id,
    51
  )
  assert.equal(
    history.find((entry) => entry.revision_id === 62)?.history_action_revision_id,
    51
  )
  assert.equal(history.find((entry) => entry.revision_id === 62)?.page_revision_number, 5)
  assert.equal(
    mergeWikidotHistoryTimeline(
      [],
      [fileRevision({ created_at: "2026-01-01T00:00:00Z" })],
      1
    )[0].history_action_revision_id,
    null
  )

  const invalidPageHistory = mergeWikidotHistoryTimeline(
    [
      pageRevision({ revision_id: 53, created_at: "not a date" }),
      pageRevision({ revision_id: 54, created_at: "2026-01-02T00:00:00Z" })
    ],
    [fileRevision({ revision_id: 63, created_at: "2026-01-01T00:00:00Z" })],
    3
  )
  assert.equal(
    invalidPageHistory.find((entry) => entry.revision_id === 63)
      ?.history_action_revision_id,
    53
  )
})

test("uses the slow attribution path when a page timestamp is invalid", () => {
  const history = mergeWikidotHistoryTimeline(
    [
      pageRevision({ revision_id: 71, revision_number: 7, created_at: "not a date" }),
      pageRevision({
        revision_id: 72,
        revision_number: 8,
        created_at: "2026-01-02T00:00:00Z"
      }),
      pageRevision({
        revision_id: 74,
        revision_number: 9,
        created_at: "2026-01-02T12:00:00Z"
      })
    ],
    [fileRevision({ revision_id: 73, created_at: "2026-01-03T00:00:00Z" })],
    3
  )

  assert.equal(
    history.find((entry) => entry.history_kind === "file")?.history_action_revision_id,
    74
  )
  assert.equal(
    history.find((entry) => entry.history_kind === "file")?.page_revision_number,
    9
  )
})

test("uses slow attribution for an invalid file timestamp and preserves duplicate file ids", () => {
  const history = mergeWikidotHistoryTimeline(
    [pageRevision({ revision_id: 81, created_at: "2026-01-01T00:00:00Z" })],
    [
      fileRevision({ revision_id: 81, created_at: "not a date" }),
      fileRevision({ revision_id: 81, created_at: "not a date", file_id: 9 })
    ],
    3
  )

  assert.deepEqual(
    history
      .filter((entry) => entry.history_kind === "file")
      .map((entry) => entry.history_row_id),
    ["file-81", "file-81"]
  )
  assert.deepEqual(
    history
      .filter((entry) => entry.history_kind === "file")
      .map((entry) => entry.page_revision_number),
    [10, 10]
  )
})

test("orders page and file rows by kind when their timestamps tie", () => {
  const history = mergeWikidotHistoryTimeline(
    [pageRevision({ revision_id: 91, created_at: "2026-01-01T00:00:00Z" })],
    [fileRevision({ revision_id: 92, created_at: "2026-01-01T00:00:00Z" })],
    2
  )
  assert.deepEqual(
    history.map((entry) => [entry.history_kind, entry.revision_id]),
    [
      ["page", 91],
      ["file", 92]
    ]
  )
})

test("formats Wikidot dates in the Wikidot source time zone", () => {
  assert.equal(
    formatWikidotSourceDate(Date.parse("2026-03-31T15:01:00Z")),
    "1 Apr 2026, 00:01"
  )

  assert.equal(formatWikidotSourceDate(0), "1 Jan 1970, 09:00")

  const originalFind = Array.prototype.find
  try {
    Array.prototype.find = (() => undefined) as unknown as typeof Array.prototype.find
    assert.equal(formatWikidotSourceDate(0), "0 undefined , 00:00")

    Array.prototype.find = (() => ({
      value: "24"
    })) as unknown as typeof Array.prototype.find
    assert.equal(formatWikidotSourceDate(0), "24 undefined 24, 00:24")
  } finally {
    Array.prototype.find = originalFind
  }
})

test("formats every relative-age unit and locale branch", () => {
  assert.equal(formatWikidotRelativeAge(-1, "en"), "less than a minute ago")
  assert.equal(formatWikidotRelativeAge(0, "ja-JP"), "less than a minute 前")
  assert.equal(formatWikidotRelativeAge(60_000, null), "1 minute ago")
  assert.equal(formatWikidotRelativeAge(2 * 60_000, "jp"), "2 minutes 前")
  assert.equal(formatWikidotRelativeAge(60 * 60_000, "en"), "1 hour ago")
  assert.equal(formatWikidotRelativeAge(2 * 60 * 60_000, "ja_corrections"), "2 hours 前")
  assert.equal(formatWikidotRelativeAge(24 * 60 * 60_000, "en"), "1 day ago")
  assert.equal(formatWikidotRelativeAge(2 * 24 * 60 * 60_000, "ja"), "2 days 前")
})

test("encodes reserved bytes and preserves unreserved ASCII", () => {
  assert.equal(
    encodeWikidotDateFormat(`${WIKIDOT_PAGE_INFO_DATE_FORMAT}日本語~._-A09`),
    "%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29%E6%97%A5%E6%9C%AC%E8%AA%9E~._-A09"
  )
})

test("builds English and Japanese page-info parts and rejects invalid dates", () => {
  const updatedAt = "2026-01-01T00:00:00Z"
  const english = buildWikidotPageInfoParts({
    revision: 7,
    updatedAt,
    now: Date.parse(updatedAt) + 60_000
  })
  assert.deepEqual(english, {
    text: "page revision: 7, last edited: 1 Jan 2026, 09:00 (1 minute ago)",
    date: {
      prefix: "page revision: 7, last edited: ",
      text: "1 Jan 2026, 09:00 (1 minute ago)",
      epochSeconds: 1767225600,
      className:
        "odate time_1767225600 format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29"
    }
  })
  assert.equal(
    buildWikidotPageInfoText({
      revision: 8,
      updatedAt,
      now: Date.parse(updatedAt),
      locale: "ja_JP"
    }),
    "ページリビジョン: 8, 最終更新: 1 Jan 2026, 09:00 (less than a minute 前)"
  )
  assert.equal(buildWikidotPageInfoText({ revision: 1, updatedAt: "invalid" }), null)
  assert.equal(buildWikidotPageInfoParts({ revision: 1, updatedAt: "invalid" }), null)
})
