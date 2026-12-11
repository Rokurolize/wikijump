import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let createRawSnippet: SsrModuleExport
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request

before(async () => {
  vite = await createTestViteServer()
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ createRawSnippet } = await vite.ssrLoadModule("svelte"))
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
})

after(async () => {
  if (client && originalClientRequest) {
    client.request = originalClientRequest
  }
  if (vite) await vite.close()
})

test("#3338 role permissions helpers select only active permissions and group by resource", async () => {
  const {
    initialSelectedRolePermissions,
    groupRolePermissions,
    resolveParentRoleName,
    formatPermissionCategory
  } = await vite.ssrLoadModule("/src/lib/admin/role-permissions.ts")

  const activePerm = { resource_type: "page", resource_category: null, action: "view" }
  const addableInactivePerm = {
    resource_type: "page",
    resource_category: "_default",
    action: "delete"
  }
  const forumPerm = { resource_type: "forum", resource_category: null, action: "post" }

  const selected = initialSelectedRolePermissions([
    [
      { permission: activePerm, active: true, addable: false, removable: true },
      { permission: addableInactivePerm, active: false, addable: true, removable: false },
      { permission: forumPerm, active: true, addable: false, removable: false }
    ]
  ])

  assert.deepEqual(selected, [[activePerm, forumPerm]])

  const groups = groupRolePermissions([
    { permission: activePerm, active: true, addable: false, removable: true },
    { permission: addableInactivePerm, active: false, addable: true, removable: false },
    { permission: forumPerm, active: true, addable: false, removable: false }
  ])
  assert.deepEqual(
    groups.map((group: SsrModuleExport) => [
      group.resourceType,
      group.activeCount,
      group.entries.length
    ]),
    [
      ["forum", 1, 1],
      ["page", 1, 2]
    ]
  )

  assert.equal(
    resolveParentRoleName({ parent_role_id: 2 }, [
      { role_id: 2, name: "Member" },
      { role_id: 5, name: "Moderator" }
    ]),
    "Member"
  )
  assert.equal(resolveParentRoleName({ parent_role_id: null }, []), null)
  assert.equal(formatPermissionCategory(null), "*")
  assert.equal(formatPermissionCategory("_default"), "_default")
})

test("#3318 member management helpers filter by role and summarize counts", async () => {
  const { filterMembersByRole, summarizeMemberRoles } = await vite.ssrLoadModule(
    "/src/lib/admin/member-management.ts"
  )

  const members = [
    {
      user_id: 1,
      user_name: "Alice",
      user_slug: "alice",
      joined_at: "2026-01-01T00:00:00Z",
      accepted: { cause: "created_site" },
      roles: [{ role_id: 10, name: "Admin", expires_at: null }]
    },
    {
      user_id: 2,
      user_name: "Bob",
      user_slug: "bob",
      joined_at: "2026-01-02T00:00:00Z",
      accepted: { cause: "self_joined" },
      roles: []
    }
  ]
  const roles = [
    { role_id: 10, name: "Admin" },
    { role_id: 11, name: "Moderator" }
  ]

  assert.equal(filterMembersByRole(members, "all").length, 2)
  assert.deepEqual(
    filterMembersByRole(members, "10").map((m: SsrModuleExport) => m.user_id),
    [1]
  )
  assert.deepEqual(
    filterMembersByRole(members, "unassigned").map((m: SsrModuleExport) => m.user_id),
    [2]
  )

  const summary = summarizeMemberRoles(members, roles)
  assert.deepEqual(summary, {
    roleCounts: [
      { roleId: 10, name: "Admin", count: 1 },
      { roleId: 11, name: "Moderator", count: 0 }
    ],
    unassignedCount: 1
  })
})

test("#3235 sidebar swipe gesture evaluator and SigmaEsque SSR toggle", async () => {
  const { evaluateSidebarSwipe } = await vite.ssrLoadModule("/src/lib/sidebar-gesture.ts")
  const { default: SigmaEsque } = await vite.ssrLoadModule(
    "/src/lib/sigma-esque/sigma-esque.svelte"
  )

  // Swipe right from left edge opens closed sidebar
  assert.equal(evaluateSidebarSwipe({ x: 10, y: 200 }, { x: 100, y: 210 }, false), "open")
  // Mid-screen swipe does not open closed sidebar
  assert.equal(evaluateSidebarSwipe({ x: 120, y: 200 }, { x: 240, y: 205 }, false), null)
  // Mostly vertical scroll does not trigger sidebar
  assert.equal(evaluateSidebarSwipe({ x: 10, y: 100 }, { x: 70, y: 260 }, false), null)
  // Swipe left closes open sidebar
  assert.equal(
    evaluateSidebarSwipe({ x: 200, y: 200 }, { x: 100, y: 210 }, true),
    "close"
  )

  const sideBar = createRawSnippet(() => ({
    render: () => "<nav><a href='/start'>Start</a></nav>"
  }))
  const withSideBar = render(SigmaEsque, { props: { sideBar } })
  assert.match(withSideBar.body, /class="wj-sidebar-toggle clickable\b/u)
  assert.match(withSideBar.body, /id="wj-sidebar"/u)
  assert.match(withSideBar.body, /aria-controls="wj-sidebar"/u)

  const withoutSideBar = render(SigmaEsque, { props: {} })
  assert.doesNotMatch(withoutSideBar.body, /id="wj-sidebar"/u)
  assert.doesNotMatch(withoutSideBar.body, /wj-sidebar-toggle/u)
})

test("#3218 user-info tooltip slug extraction, quick links, and viewport positioning", async () => {
  const { extractUserSlugFromHref, buildUserTooltipLinks, positionFloatingCard } =
    await vite.ssrLoadModule("/src/lib/user-info-tooltip.ts")

  assert.equal(extractUserSlugFromHref("/user:info/jane-doe"), "jane-doe")
  assert.equal(extractUserSlugFromHref("/-/user/jane-doe"), "jane-doe")
  assert.equal(
    extractUserSlugFromHref("https://www.wikidot.com/user:info/dr-bright"),
    "dr-bright"
  )
  assert.equal(extractUserSlugFromHref("/scp-173"), null)

  const links = buildUserTooltipLinks({
    slug: "jane-doe",
    displayName: "Jane Doe",
    profileHref: "/-/user/jane-doe",
    avatarSrc: null
  })
  assert.deepEqual(
    links.map((l: SsrModuleExport) => [l.kind, l.href]),
    [
      ["profile", "/-/user/jane-doe"],
      ["message", "/-/messages/compose?to=jane-doe"],
      ["contacts", "/-/contacts"],
      ["block", "/-/messages#site-blocks"]
    ]
  )

  const flipped = positionFloatingCard(
    { left: 20, top: 700, bottom: 720, width: 80 },
    { width: 240, height: 120 },
    { width: 1024, height: 768, scrollX: 0, scrollY: 100 }
  )
  assert.equal(flipped.left, 12)
  assert.equal(flipped.top, 672)
})

test("#3176 page preview extraction and /-/page-preview server endpoint", async () => {
  const {
    extractPagePreviewSummary,
    normalizePreviewSlugParam,
    extractPreviewSlugFromHref
  } = await vite.ssrLoadModule("/src/lib/page-preview.ts")
  const { GET } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/page-preview/+server.ts"
  )

  const summary = extractPagePreviewSummary({
    slug: "scp-173",
    title: "SCP-173",
    compiledBodyHtml:
      '<style>.hidden{display:none}</style><img src="javascript:alert(1)" alt="bad" /><figure><img src="https://files.example.org/art.png" alt="Sculpture art" /></figure><p>Item #: <strong>SCP-173</strong> &amp; friends.</p>'
  })
  assert.equal(summary.slug, "scp-173")
  assert.equal(summary.title, "SCP-173")
  assert.equal(summary.url, "/scp-173")
  assert.equal(summary.excerpt, "Item #: SCP-173 & friends.")
  assert.deepEqual(summary.thumbnail, {
    src: "https://files.example.org/art.png",
    alt: "Sculpture art"
  })

  assert.equal(normalizePreviewSlugParam("../secret"), null)
  assert.equal(normalizePreviewSlugParam("scp-173"), "scp-173")
  assert.equal(
    extractPreviewSlugFromHref("/scp-173", "https://wiki.example.org"),
    "scp-173"
  )
  assert.equal(extractPreviewSlugFromHref("/-/admin", "https://wiki.example.org"), null)
  assert.equal(
    extractPreviewSlugFromHref(
      "https://other.example.org/scp-173",
      "https://wiki.example.org"
    ),
    null
  )

  const makeEvent = (slugParam: string) => ({
    url: new URL(
      `https://wiki.example.org/-/page-preview?slug=${encodeURIComponent(slugParam)}`
    ),
    request: new Request("https://wiki.example.org/-/page-preview", {
      headers: {
        "x-wikijump-site-id": "7",
        "x-wikijump-site-slug": "test",
        "accept-language": "en-US"
      }
    }),
    cookies: { get: () => undefined }
  })

  const invalidRes = await GET(makeEvent("../bad"))
  assert.equal(invalidRes.status, 400)

  client.request = async () => ({ type: "permissions", data: { banned: false } })
  const forbiddenRes = await GET(makeEvent("restricted-page"))
  assert.equal(forbiddenRes.status, 403)

  client.request = async () => ({
    type: "found",
    data: {
      page: { slug: "art:gallery" },
      page_revision: { title: "Artwork Gallery" },
      compiled_body_html:
        '<p>Original illustrations.</p><img src="/local--files/art:gallery/cover.jpg" alt="Cover" />'
    }
  })
  const foundRes = await GET(makeEvent("art:gallery"))
  assert.equal(foundRes.status, 200)
  assert.equal(foundRes.headers.get("cache-control"), "public, max-age=60")
  const payload = await foundRes.json()
  assert.equal(payload.title, "Artwork Gallery")
  assert.equal(payload.excerpt, "Original illustrations.")
  assert.deepEqual(payload.thumbnail, {
    src: "/local--files/art:gallery/cover.jpg",
    alt: "Cover"
  })
})

test("#3299 DMCA transparency archive helpers and /-/dmca page SSR", async () => {
  const { filterDmcaNotices, resolveDmcaArchiveUrl } = await vite.ssrLoadModule(
    "/src/lib/dmca-notices.ts"
  )
  const { default: DmcaPage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/dmca/+page.svelte"
  )

  assert.equal(
    resolveDmcaArchiveUrl({
      WIKIJUMP_DMCA_ARCHIVE_URL: "https://github.com/wikijump/dmca"
    }),
    "https://github.com/wikijump/dmca"
  )
  assert.equal(
    resolveDmcaArchiveUrl({ WIKIJUMP_DMCA_ARCHIVE_URL: "http://insecure.example/dmca" }),
    null
  )

  const notices = [
    {
      id: "DMCA-2026-001",
      receivedDate: "2026-03-01",
      publishedDate: "2026-03-02",
      noticeType: "takedown" as const,
      status: "processed" as const,
      affectedPaths: ["/example-page"],
      summary: "Removed infringing attachment",
      redactedText: "Sender: [REDACTED]\nTarget: /example-page"
    },
    {
      id: "DMCA-2026-002",
      receivedDate: "2026-05-10",
      publishedDate: "2026-05-11",
      noticeType: "counter-notice" as const,
      status: "reversed" as const,
      affectedPaths: ["/restored-page"],
      summary: "Restored after counter-notice",
      redactedText: "Counter-notice by [REDACTED]"
    }
  ]

  const filtered = filterDmcaNotices(notices, { noticeType: "all", query: "restored" })
  assert.deepEqual(
    filtered.map((n: SsrModuleExport) => n.id),
    ["DMCA-2026-002"]
  )

  const emptyRender = render(DmcaPage, {
    props: {
      data: {
        site: { name: "Test Wiki" },
        notices: [],
        externalArchiveUrl: "https://github.com/wikijump/dmca"
      }
    }
  })
  assert.match(emptyRender.body, /DMCA Transparency Log/u)
  assert.match(emptyRender.body, /No redacted DMCA notices have been published yet\./u)
  assert.match(emptyRender.body, /https:\/\/github\.com\/wikijump\/dmca/u)

  const populatedRender = render(DmcaPage, {
    props: {
      data: {
        site: { name: "Test Wiki" },
        notices,
        externalArchiveUrl: null
      }
    }
  })
  assert.match(populatedRender.body, /DMCA-2026-001/u)
  assert.match(populatedRender.body, /DMCA-2026-002/u)
  assert.match(populatedRender.body, /View redacted notice/u)
})
