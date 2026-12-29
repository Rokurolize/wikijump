import assert from "node:assert/strict"
import test from "node:test"

import { mergeWikidotHistoryTimeline } from "../src/lib/server/wikidot-history-timeline.ts"
import {
  renderWikidotPageRevisionList,
  type WikidotHistoryRevision
} from "../src/lib/server/ajax-module-connector-page-reads.ts"

const author = {
  "user-id": 52,
  "user-slug": "file-editor",
  "user-name": "File Editor",
  "user-karma": 0,
  "user-avatar-data": "",
  "user-profile-url": "https://www.wikidot.com/user:info/file-editor"
}

test("places the captured file deletion between page rows 38 and 36", () => {
  const pageRevisions = [
    {
      revision_id: 100,
      revision_number: 40,
      created_at: "2026-09-25T03:24:31Z",
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: "Newer page edit"
    },
    {
      revision_id: 103,
      revision_number: 39,
      created_at: "2026-09-03T15:48:56Z",
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: "Newer page edit"
    },
    {
      revision_id: 102,
      revision_number: 38,
      created_at: "2026-08-11T13:33:07Z",
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: "Newer page edit"
    },
    {
      revision_id: 101,
      revision_number: 37,
      created_at: "2024-02-21T12:34:20Z",
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: "Newer page edit"
    },
    {
      revision_id: 99,
      revision_number: 35,
      created_at: "2022-04-12T05:14:31Z",
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: "Page revision 36"
    }
  ]
  const fileRevisions = [
    {
      revision_id: 100,
      revision_number: 0,
      revision_type: "delete",
      created_at: "2022-04-12T05:15:25Z",
      file_id: 3,
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["blob"],
      comments: 'File "image.png" deleted'
    }
  ]

  const history = mergeWikidotHistoryTimeline(pageRevisions, fileRevisions, 42)
  assert.deepEqual(
    history.slice(3, 6).map((entry) => [entry.history_kind, entry.timeline_number]),
    [
      ["page", 38],
      ["file", 37],
      ["page", 36]
    ]
  )
  assert.equal(history[4].page_revision_number, 35)
  assert.equal(history[4].history_action_revision_id, 99)
  assert.deepEqual(history[4].changes, ["files"])
  assert.equal(history[4].history_row_id, "file-100")
})

const referenceMergeWikidotHistoryTimeline = (
  pageRevisions: Parameters<typeof mergeWikidotHistoryTimeline>[0],
  fileRevisions: Parameters<typeof mergeWikidotHistoryTimeline>[1],
  totalRevisionCount: number
): ReturnType<typeof mergeWikidotHistoryTimeline> => {
  const pages = pageRevisions.map((revision) => ({
    ...revision,
    history_kind: "page" as const,
    history_row_id: String(revision.revision_id),
    page_revision_number: revision.revision_number
  }))
  const files = fileRevisions.map((revision) => {
    const eventTime = Date.parse(revision.created_at)
    const pageRevisionAtEvent =
      [...pageRevisions]
        .filter((pageRevision) => Date.parse(pageRevision.created_at) <= eventTime)
        .sort((a, b) => Date.parse(b.created_at) - Date.parse(a.created_at))[0] ??
      [...pageRevisions].sort(
        (a, b) => Date.parse(a.created_at) - Date.parse(b.created_at)
      )[0]

    return {
      ...revision,
      history_kind: "file" as const,
      history_row_id: String(revision.revision_id),
      page_revision_number: pageRevisionAtEvent?.revision_number ?? null,
      history_action_revision_id: pageRevisionAtEvent?.revision_id ?? null,
      changes: ["files"],
      comments: revision.comments,
      wikitext: null,
      compiled_body_html: null,
      compiled_body_styles: null,
      compiled_top_bar_html: null,
      compiled_side_bar_html: null,
      compiled_at: null,
      compiled_generator: null
    }
  })

  const timeline = [...pages, ...files].sort((a, b) => {
    const timeDifference = Date.parse(b.created_at) - Date.parse(a.created_at)
    if (timeDifference !== 0) return timeDifference
    if (a.history_kind !== b.history_kind) {
      return a.history_kind === "page" ? -1 : 1
    }
    return b.revision_id - a.revision_id
  })

  const pageIds = new Set(pages.map((revision) => revision.history_row_id))
  const seenIds = new Set<string>()
  return timeline.map((revision, index) => {
    let historyRowId = revision.history_row_id
    if (
      revision.history_kind === "file" &&
      (pageIds.has(historyRowId) || seenIds.has(historyRowId))
    ) {
      historyRowId = `file-${historyRowId}`
    }
    seenIds.add(historyRowId)
    return {
      ...revision,
      history_row_id: historyRowId,
      timeline_number: totalRevisionCount - index - 1
    }
  })
}

test("matches the reference merge for randomized ordering, ties, and invalid times", () => {
  let seed = 9377
  const random = (limit: number) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    return seed % limit
  }
  const base = Date.parse("2026-01-01T00:00:00Z")
  const timestamps = Array.from({ length: 8 }, (_, index) =>
    new Date(base + index * 61_000).toISOString()
  )

  for (let iteration = 0; iteration < 150; iteration += 1) {
    const pageCount = random(11)
    const fileCount = random(11)
    const pageRevisions = Array.from({ length: pageCount }, (_, index) => ({
      revision_id: 100 + random(6),
      revision_number: pageCount - index,
      created_at: timestamps[random(timestamps.length)],
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: random(2) === 0 ? null : `page ${iteration}`
    }))
    const fileRevisions = Array.from({ length: fileCount }, (_, index) => ({
      revision_id: 100 + random(6),
      revision_number: 0,
      revision_type: random(2) === 0 ? "regular" : "delete",
      created_at: timestamps[random(timestamps.length)],
      file_id: 3 + index,
      page_id: 7,
      site_id: 1,
      user_id: 52,
      author,
      changes: ["blob"],
      comments: random(2) === 0 ? null : `file ${iteration}`
    }))
    if (iteration % 10 === 4 && pageRevisions.length > 0) {
      pageRevisions[random(pageRevisions.length)].created_at = "not a date"
    }
    if (iteration % 10 === 7 && fileRevisions.length > 0) {
      fileRevisions[random(fileRevisions.length)].created_at = "not a date"
    }
    const totalRevisionCount = pageCount + fileCount + random(5)

    assert.deepEqual(
      mergeWikidotHistoryTimeline(pageRevisions, fileRevisions, totalRevisionCount),
      referenceMergeWikidotHistoryTimeline(
        pageRevisions,
        fileRevisions,
        totalRevisionCount
      ),
      `iteration ${iteration}`
    )
  }

  const largePageRevisions = Array.from({ length: 100 }, (_, index) => ({
    revision_id: 300 + random(40),
    revision_number: 100 - index,
    created_at: timestamps[random(timestamps.length)],
    page_id: 7,
    site_id: 1,
    user_id: 52,
    author,
    changes: ["wikitext"],
    comments: null
  }))
  const largeFileRevisions = Array.from({ length: 100 }, (_, index) => ({
    revision_id: 300 + random(40),
    revision_number: 0,
    revision_type: "regular",
    created_at: timestamps[random(timestamps.length)],
    file_id: index,
    page_id: 7,
    site_id: 1,
    user_id: 52,
    author,
    changes: ["blob"],
    comments: null
  }))
  assert.deepEqual(
    mergeWikidotHistoryTimeline(largePageRevisions, largeFileRevisions, 200),
    referenceMergeWikidotHistoryTimeline(largePageRevisions, largeFileRevisions, 200)
  )
})

test("renders a file event as the observed seven-cell F row without page rollback", () => {
  const body = renderWikidotPageRevisionList([
    {
      revision_id: 101,
      revision_number: 36,
      timeline_number: 38,
      history_kind: "page",
      history_row_id: "101",
      created_at: "2022-04-12T05:16:00Z",
      user_id: 52,
      author,
      changes: ["wikitext"],
      comments: "Latest page edit"
    },
    {
      revision_id: 100,
      revision_number: 0,
      timeline_number: 37,
      history_kind: "file",
      history_row_id: "100",
      history_action_revision_id: 101,
      created_at: "2022-04-12T05:15:25Z",
      user_id: 52,
      author,
      changes: ["files"],
      comments: 'File "image.png" deleted'
    }
  ] as unknown as WikidotHistoryRevision[])

  const row = /<tr id="revision-row-100">([\s\S]*?)<\/tr>/u.exec(body)?.[1]
  assert.ok(row)
  assert.equal([...row.matchAll(/<td\b/gu)].length, 7)
  assert.match(row, /<td>37\.<\/td>/u)
  assert.match(
    row,
    /<span class="spantip" title="file\/attachment operations">F<\/span>/u
  )
  assert.match(
    row,
    /class="optionstd"><a title="View page revision" href="javascript:;" onclick="showVersion\(101\)">V<\/a> <a title="View source of the revision" href="javascript:;" onclick="showSource\(101\)">S<\/a><\/td>/u
  )
  assert.doesNotMatch(row, />R<\/a>/u)
  assert.match(row, /class="printuser avatarhover"/u)
  assert.match(row, /class="odate time_1649740525/u)
  assert.match(row, /File &quot;image\.png&quot; deleted/u)
})
