import assert from "node:assert/strict"
import { test } from "node:test"

import {
  wikidotHistoryActionTitles,
  wikidotHistoryHeaders,
  wikidotRevisionDate,
  wikidotRevisionFlags
} from "../src/lib/wikidot-history-contract.ts"

test("wikidotHistoryHeaders selects English by default and falls back for unknown locales", () => {
  const english = ["rev.", "", "flags", "actions", "by", "date", "comments"]
  assert.deepEqual(wikidotHistoryHeaders(undefined), english)
  assert.deepEqual(wikidotHistoryHeaders(null), english)
  assert.deepEqual(wikidotHistoryHeaders("en"), english)
  assert.deepEqual(wikidotHistoryHeaders("fr"), english)
})

test("wikidotHistoryHeaders selects Japanese locale", () => {
  assert.deepEqual(wikidotHistoryHeaders("ja"), [
    "rev.",
    "",
    "フラグ",
    "アクション",
    "by",
    "日付",
    "コメント"
  ])
  assert.deepEqual(wikidotHistoryHeaders("ja-JP"), [
    "rev.",
    "",
    "フラグ",
    "アクション",
    "by",
    "日付",
    "コメント"
  ])
})

test("wikidotHistoryActionTitles selects English by default and falls back for unknown locales", () => {
  const english = {
    view: "View page revision",
    source: "View source of the revision",
    rollback: "Revert to revision"
  }
  assert.deepEqual(wikidotHistoryActionTitles(undefined), english)
  assert.deepEqual(wikidotHistoryActionTitles(null), english)
  assert.deepEqual(wikidotHistoryActionTitles("en"), english)
  assert.deepEqual(wikidotHistoryActionTitles("fr"), english)
})

test("wikidotHistoryActionTitles selects Japanese locale", () => {
  const japanese = {
    view: "リビジョンを閲覧",
    source: "リビジョンのソースを閲覧",
    rollback: "リビジョンの差し戻し"
  }
  assert.deepEqual(wikidotHistoryActionTitles("ja"), japanese)
  assert.deepEqual(wikidotHistoryActionTitles("ja-JP"), japanese)
})

test("wikidotRevisionFlags returns file-history flag", () => {
  assert.deepEqual(wikidotRevisionFlags({ history_kind: "file" }, "en"), [
    { code: "F", title: "file/attachment operations" }
  ])
  assert.deepEqual(wikidotRevisionFlags({ history_kind: "file" }, "ja"), [
    { code: "F", title: "ファイル/添付操作" }
  ])
})

test("wikidotRevisionFlags returns create and move flags", () => {
  assert.deepEqual(wikidotRevisionFlags({ revision_type: "create" }, "en"), [
    { code: "N", title: "new page created" }
  ])
  assert.deepEqual(wikidotRevisionFlags({ revision_type: "create" }, "ja"), [
    { code: "N", title: "新しいページ" }
  ])
  assert.deepEqual(wikidotRevisionFlags({ revision_type: "move" }, "en"), [
    { code: "R", title: "Page renamed" }
  ])
  assert.deepEqual(wikidotRevisionFlags({ revision_type: "move" }, "ja"), [
    { code: "R", title: "ページ名が変更されました" }
  ])
})

test("wikidotRevisionFlags combines source, tags, and files flags with locale-sensitive titles", () => {
  const revision = { changes: ["wikitext", "tags", "files"] }
  assert.deepEqual(wikidotRevisionFlags(revision, "en"), [
    { code: "S", title: "content source text changed" },
    { code: "A", title: "tags changed" },
    { code: "F", title: "file/attachment operations" }
  ])
  assert.deepEqual(wikidotRevisionFlags(revision, "ja"), [
    { code: "S", title: "コンテンツソースが変更されました" },
    { code: "A", title: "タグが変更されました" },
    { code: "F", title: "ファイル/添付操作" }
  ])
})

test("wikidotRevisionDate returns UTC timestamp, text, and class for valid dates", () => {
  assert.deepEqual(wikidotRevisionDate("2023-05-09T14:03:00Z"), {
    timestamp: 1683640980,
    text: "09 May 2023 14:03",
    className: "odate time_1683640980 format_%25e%20%25b%20%25Y%7Cagohover"
  })
  const fromDate = wikidotRevisionDate(new Date("2024-01-02T03:04:05Z"))
  assert.deepEqual(fromDate, {
    timestamp: 1704164645,
    text: "02 Jan 2024 03:04",
    className: "odate time_1704164645 format_%25e%20%25b%20%25Y%7Cagohover"
  })
})

test("wikidotRevisionDate returns null for invalid dates", () => {
  assert.equal(wikidotRevisionDate("not-a-date"), null)
  assert.equal(wikidotRevisionDate(new Date("invalid")), null)
})
