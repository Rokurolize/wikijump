import assert from "node:assert/strict"
import test from "node:test"

import {
  resolveWikidotHashMagicPagePane,
  resolveWikidotHashMagicSiteToolsReport
} from "../src/lib/wikidot/wikidot-hash-magic.ts"

test("resolves the existing history and files panes case-insensitively", () => {
  assert.equal(
    resolveWikidotHashMagicPagePane("https://example.test/page#_HiStOrY"),
    "history"
  )
  assert.equal(
    resolveWikidotHashMagicPagePane("https://example.test/page#_FILES"),
    "files"
  )
})

test("matches Wikidot's word command and ignores a non-word suffix", () => {
  for (const href of [
    "https://example.test/page#_history/p/2",
    "https://example.test/page#_history?view=all",
    "https://example.test/page#_history%2Fp%2F2",
    "https://example.test/page#_history-extra"
  ]) {
    assert.equal(resolveWikidotHashMagicPagePane(href), "history", href)
  }

  assert.equal(
    resolveWikidotHashMagicPagePane("https://example.test/page#prefix#_files/ignored"),
    "files"
  )
})

test("resolves the verified edit-page and edit-tags commands case-insensitively", () => {
  for (const [hash, pane] of [
    ["#_editpage", "edit-page"],
    ["#_edittags", "edit-tags"],
    ["#_EditPage", "edit-page"],
    ["#_EDITPAGE", "edit-page"],
    ["#_EditTags", "edit-tags"]
  ] as const) {
    assert.equal(
      resolveWikidotHashMagicPagePane(`https://example.test/page${hash}`),
      pane,
      hash
    )
  }

  assert.equal(
    resolveWikidotHashMagicPagePane("https://example.test/page#_editpage/extra"),
    "edit-page"
  )
})

test("resolves the verified Site Tools Hash Magic commands case-insensitively", () => {
  for (const [hash, pane] of [
    ["#_sitetools", "site-tools"],
    ["#_wantedpages", "wanted-pages"],
    ["#_orphanedpages", "orphaned-pages"],
    ["#_draftpages", "draft-pages"],
    ["#_SiteTools", "site-tools"],
    ["#_WANTEDPAGES", "wanted-pages"],
    ["#_OrphanedPages", "orphaned-pages"],
    ["#_DraftPages", "draft-pages"]
  ] as const) {
    assert.equal(
      resolveWikidotHashMagicPagePane(`https://example.test/page${hash}`),
      pane,
      hash
    )
  }

  assert.equal(
    resolveWikidotHashMagicPagePane("https://example.test/page#_wantedpages/extra"),
    "wanted-pages"
  )
})

test("selects the Site Tools report only for report Hash Magic commands", () => {
  for (const [hash, report] of [
    ["#_wantedpages", "wanted-pages"],
    ["#_orphanedpages", "orphaned-pages"],
    ["#_draftpages", "draft-pages"],
    ["#_WANTEDPAGES", "wanted-pages"]
  ] as const) {
    assert.equal(
      resolveWikidotHashMagicSiteToolsReport(`https://example.test/page${hash}`),
      report,
      hash
    )
  }

  for (const href of [
    "https://example.test/page#_sitetools",
    "https://example.test/page#_history",
    "https://example.test/page#_files",
    "https://example.test/page#_editpage",
    "https://example.test/page#_edittags",
    "https://example.test/page#_nonexistent",
    "https://example.test/page"
  ]) {
    assert.equal(resolveWikidotHashMagicSiteToolsReport(href), null, href)
  }
})

test("does not widen word continuations or unsupported Hash Magic commands", () => {
  for (const href of [
    "https://example.test/page",
    "https://example.test/page#history",
    "https://example.test/page#_historyextra",
    "https://example.test/page#_history_extra",
    "https://example.test/page#_sitetool",
    "https://example.test/page#_wantedpage",
    "https://example.test/page#_orphanedpage",
    "https://example.test/page#_draftpage",
    "https://example.test/page#_",
    "https://example.test/page#_nonexistent",
    "https://example.test/page#_backlinks",
    "https://example.test/page#_viewsource",
    "https://example.test/page#_edit-page",
    "https://example.test/page#_edittag"
  ]) {
    assert.equal(resolveWikidotHashMagicPagePane(href), null, href)
  }
})
