import assert from "node:assert/strict"
import { describe, it } from "node:test"

import { buildPublicPreloadData } from "../src/lib/server/load/preload-data.ts"
import {
  computeBlockIndent,
  computeEnterContinuation,
  sheafFormattingKeymap
} from "../src/lib/editor/sheaf/formatting-assistance.ts"

const response = (overrides: Record<string, unknown> = {}) => ({
  site: {
    site_id: 1,
    slug: "example",
    name: "Example",
    tagline: "Tagline",
    description: "Description",
    locale: "en",
    default_page: "start",
    top_bar_page: "nav:top",
    side_bar_page: "nav:side",
    layout: "wikidot",
    license: "cc-by-sa-3.0",
    favicon_source: null,
    ios_icon_source: null,
    windows_tile_source: null,
    page_tags_help_copy: "Tags",
    from_wikidot: true,
    settings_revision: 7,
    welcome_page: "welcome",
    google_analytics_enabled: true,
    google_analytics_profile: "UA-1",
    show_top_toolbar: true,
    show_bottom_toolbar: true,
    promote_on_other_sites: false,
    forum_max_nest_level: 4,
    allow_ad_hoc_tags: true,
    private_field: "omit"
  },
  site_settings: {
    google_analytics: { enabled: true, profile: "UA-1" },
    toolbars: { top: true, bottom: true, promote: true },
    access_policy: "open",
    ban_search_enabled: true,
    forum_enabled: true,
    mailto_enabled: false,
    forum_signatures_enabled: true,
    block_cross_site_includes: false,
    membership: {
      application_enabled: true,
      password_enabled: false,
      password_configured: true,
      private_member_field: "omit"
    },
    private_setting: "omit"
  },
  promoted_sites: [
    { slug: "other", name: "Other", description: "Other site", private_field: "omit" },
    null,
    "not-a-site"
  ],
  site_file_domain: "files.example",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  license_kind: "standard" as const,
  license_html: "<p>license</p>",
  ...overrides
})

describe("public preload data projection", () => {
  it("projects public fields and handles missing values and non-records", () => {
    const result = buildPublicPreloadData(
      response({
        site: {
          site_id: 1,
          name: "Example",
          description: undefined,
          private_field: "omit"
        },
        site_settings: {
          google_analytics: { enabled: false, profile: "ignored" },
          toolbars: { top: false, bottom: false, promote: true },
          unknown: "omit"
        },
        promoted_sites: [{ slug: "hidden", name: undefined }],
        license_kind: "copyright"
      }),
      null,
      ["en", "ja"]
    )

    assert.deepEqual(result.site, { site_id: 1, name: "Example" })
    assert.deepEqual(result.site_settings, {
      google_analytics: { enabled: false, profile: null },
      toolbars: { top: false, bottom: false }
    })
    assert.deepEqual(result.promoted_sites, [])
    assert.equal(result.license_html, null)
    assert.deepEqual(result.locales, ["en", "ja"])

    const nonRecords = buildPublicPreloadData(
      response({
        site: [],
        site_settings: null,
        promoted_sites: "not-an-array"
      }),
      { user: "session" },
      []
    )
    assert.deepEqual(nonRecords.site, [])
    assert.equal(nonRecords.site_settings, null)
    assert.deepEqual(nonRecords.promoted_sites, [])
  })

  it("includes admin projections, promoted sites, and custom license HTML", () => {
    const result = buildPublicPreloadData(
      response({ license_kind: "other" }),
      { user: "admin" },
      ["en"],
      { includeAdminFields: true }
    )

    assert.equal(result.site.settings_revision, 7)
    assert.equal(result.site.allow_ad_hoc_tags, true)
    assert.deepEqual(result.site_settings, {
      google_analytics: { enabled: true, profile: "UA-1" },
      toolbars: { top: true, bottom: true, promote: true },
      access_policy: "open",
      ban_search_enabled: true,
      forum_enabled: true,
      mailto_enabled: false,
      forum_signatures_enabled: true,
      block_cross_site_includes: false,
      membership: {
        application_enabled: true,
        password_enabled: false,
        password_configured: true
      }
    })
    assert.deepEqual(result.promoted_sites, [
      { slug: "other", name: "Other", description: "Other site" }
    ])
    assert.equal(result.license_html, "<p>license</p>")
  })

  it("covers enabled analytics defaults and every promoted-site gate", () => {
    const nullProfile = buildPublicPreloadData(
      response({
        site_settings: { google_analytics: { enabled: true, profile: null } },
        promoted_sites: []
      }),
      null,
      ["en"]
    )
    assert.deepEqual(nullProfile.site_settings, {
      google_analytics: { enabled: true, profile: null }
    })

    const noToolbarRecord = buildPublicPreloadData(
      response({ site_settings: {}, promoted_sites: [{ slug: "ignored" }] }),
      null,
      ["en"]
    )
    assert.deepEqual(noToolbarRecord.promoted_sites, [])

    const nonRecordToolbar = buildPublicPreloadData(
      response({ site_settings: { toolbars: "not-a-record" }, promoted_sites: [] }),
      null,
      ["en"]
    )
    assert.deepEqual(nonRecordToolbar.promoted_sites, [])

    const bottomDisabled = buildPublicPreloadData(
      response({
        site_settings: { toolbars: { bottom: false } },
        promoted_sites: [{ slug: "ignored" }]
      }),
      null,
      ["en"]
    )
    assert.deepEqual(bottomDisabled.promoted_sites, [])

    const bottomEnabled = buildPublicPreloadData(
      response({
        site_settings: { toolbars: { bottom: true } },
        promoted_sites: [
          { slug: "one", name: "One", description: "First" },
          { slug: "two", name: "Two", description: "Second" },
          42
        ],
        license_kind: "other",
        license_html: null
      }),
      null,
      ["en"]
    )
    assert.deepEqual(bottomEnabled.promoted_sites, [
      { slug: "one", name: "One", description: "First" },
      { slug: "two", name: "Two", description: "Second" }
    ])
    assert.equal(bottomEnabled.license_html, null)
  })
})

describe("Sheaf formatting helpers", () => {
  it("continues quotes and lists, exits empty items, and declines plain text", () => {
    assert.deepEqual(computeEnterContinuation("> quote"), {
      clearCurrentLine: false,
      insertPrefix: "> "
    })
    assert.deepEqual(computeEnterContinuation(">quote"), {
      clearCurrentLine: false,
      insertPrefix: "> "
    })
    assert.deepEqual(computeEnterContinuation(">> quote"), {
      clearCurrentLine: false,
      insertPrefix: ">> "
    })
    assert.deepEqual(computeEnterContinuation(">>  quote"), {
      clearCurrentLine: false,
      insertPrefix: ">> "
    })
    assert.deepEqual(computeEnterContinuation(">   "), {
      clearCurrentLine: true,
      insertPrefix: ""
    })
    assert.deepEqual(computeEnterContinuation("** item"), {
      clearCurrentLine: false,
      insertPrefix: "** "
    })
    assert.deepEqual(computeEnterContinuation("# heading"), {
      clearCurrentLine: false,
      insertPrefix: "# "
    })
    assert.deepEqual(computeEnterContinuation("*  "), {
      clearCurrentLine: true,
      insertPrefix: ""
    })
    assert.equal(computeEnterContinuation("plain text"), null)
  })

  it("indents and outdents list markers and ordinary blocks", () => {
    assert.equal(computeBlockIndent("  * item", "indent"), "  ** item")
    assert.equal(computeBlockIndent("  ** item", "outdent"), "  * item")
    assert.equal(computeBlockIndent("* item", "outdent"), "item")
    assert.equal(computeBlockIndent("[[div]]", "indent"), "  [[div]]")
    assert.equal(computeBlockIndent("  [[div]]", "outdent"), "[[div]]")
    assert.equal(computeBlockIndent("\t[[div]]", "outdent"), "[[div]]")
    assert.equal(computeBlockIndent(" [[div]]", "outdent"), "[[div]]")
    assert.equal(computeBlockIndent("plain", "outdent"), "plain")
    assert.equal(computeBlockIndent("## item", "indent"), "### item")
  })
})

type FakeView = {
  state: {
    selection: { main: { empty: boolean; head: number } }
    doc: { lineAt: (position: number) => { from: number; to: number; text: string } }
  }
  dispatch: (spec: unknown) => void
}

const fakeView = (
  line: { from: number; to: number; text: string },
  head: number,
  empty: boolean,
  dispatch: (spec: unknown) => void
): FakeView => ({
  state: {
    selection: { main: { empty, head } },
    doc: { lineAt: () => line }
  },
  dispatch
})

const runBinding = (index: number, view: FakeView) => {
  const run = sheafFormattingKeymap[index].run
  assert.ok(run)
  return run(view as Parameters<typeof run>[0])
}

describe("Sheaf formatting CodeMirror keymap", () => {
  it("handles Enter selection, plain text, empty items, and continuation", () => {
    const dispatched: unknown[] = []
    assert.equal(
      runBinding(
        0,
        fakeView({ from: 3, to: 9, text: "* item" }, 6, false, (spec) =>
          dispatched.push(spec)
        )
      ),
      false
    )
    assert.equal(
      runBinding(
        0,
        fakeView({ from: 0, to: 5, text: "plain" }, 5, true, (spec) =>
          dispatched.push(spec)
        )
      ),
      false
    )
    assert.equal(
      runBinding(
        0,
        fakeView({ from: 2, to: 4, text: "* " }, 4, true, (spec) => dispatched.push(spec))
      ),
      true
    )
    assert.deepEqual(dispatched.pop(), {
      changes: { from: 2, to: 4, insert: "" },
      selection: { anchor: 2 }
    })
    assert.equal(
      runBinding(
        0,
        fakeView({ from: 1, to: 8, text: "> quote" }, 7, true, (spec) =>
          dispatched.push(spec)
        )
      ),
      true
    )
    assert.deepEqual(dispatched.pop(), {
      changes: { from: 7, to: 7, insert: "\n> " },
      selection: { anchor: 10 }
    })
  })

  it("handles Tab and Shift-Tab changed and unchanged lines", () => {
    const dispatched: unknown[] = []
    assert.equal(
      runBinding(
        1,
        fakeView({ from: 4, to: 10, text: "item" }, 6, true, (spec) =>
          dispatched.push(spec)
        )
      ),
      true
    )
    assert.deepEqual(dispatched.pop(), {
      changes: { from: 4, to: 10, insert: "  item" },
      selection: { anchor: 8 }
    })
    assert.equal(
      runBinding(
        1,
        fakeView({ from: 0, to: 6, text: "* item" }, 3, true, (spec) =>
          dispatched.push(spec)
        )
      ),
      true
    )
    assert.deepEqual(dispatched.pop(), {
      changes: { from: 0, to: 6, insert: "** item" },
      selection: { anchor: 4 }
    })
    let lineReads = 0
    const unchangedTabLine = {
      from: 0,
      to: 5,
      get text() {
        lineReads += 1
        return lineReads === 1 ? "plain" : "  plain"
      }
    }
    assert.equal(
      runBinding(
        1,
        fakeView(unchangedTabLine, 2, true, (spec) => dispatched.push(spec))
      ),
      false
    )
    assert.equal(
      runBinding(
        2,
        fakeView({ from: 2, to: 10, text: "** item" }, 6, true, (spec) =>
          dispatched.push(spec)
        )
      ),
      true
    )
    assert.deepEqual(dispatched.pop(), {
      changes: { from: 2, to: 10, insert: "* item" },
      selection: { anchor: 5 }
    })
    assert.equal(
      runBinding(
        2,
        fakeView({ from: 2, to: 7, text: "plain" }, 2, true, (spec) =>
          dispatched.push(spec)
        )
      ),
      false
    )
  })
})
