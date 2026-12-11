import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const siteHeaders = {
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "test"
}

const PROFILE_USER = {
  user_id: 41,
  user_type: "regular",
  created_at: "2026-08-10T00:00:00Z",
  updated_at: null,
  revision: 4,
  deleted_at: null,
  name: "Account Fixture",
  slug: "account-fixture",
  avatar_s3_hash: null,
  website: null,
  user_page: null
}

const VOTES = [
  {
    page_vote_id: 7,
    page_id: 501,
    page_slug: "scp-9506",
    page_title: "SCP-9506",
    rating_system: "points",
    value: 1,
    created_at: "2026-10-10T00:00:00Z"
  },
  {
    page_vote_id: 9,
    page_id: 502,
    page_slug: "tale:fixture",
    page_title: "Fixture Tale",
    rating_system: "stars",
    value: 4,
    created_at: "2026-10-11T00:00:00Z"
  }
]

const parentData = (viewerId: number | null) => ({
  locales: ["en"],
  site: { slug: "test", name: "Profile Fixture Site", locale: "en" },
  site_file_domain: "files.wikijump.test",
  license_name: "CC BY-SA 4.0",
  license_url: "https://creativecommons.org/licenses/by-sa/4.0/",
  license_kind: "standard",
  license_html: null,
  user_session:
    viewerId === null
      ? null
      : {
          user: {
            user_id: viewerId,
            name: "Viewer",
            slug: `viewer-${viewerId}`
          }
        }
})

let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let loadUser: SsrModuleExport
let parseUserVoteHistoryPage: SsrModuleExport
let userProfilePage: SsrModuleExport
let render: typeof import("svelte/server").render

before(async () => {
  process.chdir(root)
  vite = await createTestViteServer()
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  ;({ loadUser } = await vite.ssrLoadModule("/src/lib/server/load/user.ts"))
  ;({ parseUserVoteHistoryPage } = await vite.ssrLoadModule(
    "/src/lib/server/load/user-votes.ts"
  ))
  ;({ default: userProfilePage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/user/[slug]/PageView.svelte"
  ))
  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  originalClientRequest = client.request.bind(client)
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
})

const sessionCookie = (token?: string) => ({
  get: (name: string) => (name === "wikijump_token" ? token : undefined)
})

const loadFixture = (path: string, viewerId: number | null, token: string | undefined) =>
  loadUser(
    new Request(`https://wikijump.test${path}`, { headers: siteHeaders }),
    sessionCookie(token),
    async () => parentData(viewerId),
    "account-fixture"
  )

test("a self profile loads the current wiki's votes with page identity and timestamps", async () => {
  const voteCalls: SsrModuleExport[] = []
  const translateCalls: JSONRPCParams[] = []
  client.request = async (method, params, context) => {
    if (method === "user_view") {
      return { type: "user_found", data: { user: PROFILE_USER } }
    }
    if (method === "translate") {
      translateCalls.push(params)
      return Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))
    }
    if (method === "vote_list_user") {
      voteCalls.push({ params, context })
      return { votes: VOTES, total: 120 }
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await loadFixture("/-/user/account-fixture?votesPage=2", 41, "session-41")

  assert.equal(data.view, "user_found")
  assert.equal(data.voteHistory.page, 2)
  assert.equal(data.voteHistory.total, 120)
  assert.equal(data.voteHistory.perPage, 50)
  assert.equal(data.voteHistory.pageCount, 3)
  assert.equal(data.voteHistory.path, "/-/user/account-fixture")
  assert.equal(data.voteHistory.hasPrevious, true)
  assert.equal(data.voteHistory.hasNext, true)
  assert.deepEqual(data.voteHistory.entries, VOTES)
  assert.deepEqual(voteCalls, [
    {
      params: { site_id: 17, user_id: 41, offset: 50, limit: 50 },
      context: { siteId: 17, sessionToken: "session-41" }
    }
  ])
  const countKey = translateCalls
    .map((call) => call.messages["user-profile-votes-count"])
    .find((value) => value !== undefined)
  assert.deepEqual(countKey, { count: 120 })
})

test("another user's profile and anonymous visitors never read vote history", async () => {
  const methods: string[] = []
  client.request = async (method, params) => {
    methods.push(method)
    if (method === "user_view") {
      return { type: "user_found", data: { user: PROFILE_USER } }
    }
    if (method === "translate") {
      return Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const otherUser = await loadFixture("/-/user/account-fixture", 99, "session-99")
  assert.equal(otherUser.voteHistory, undefined)

  client.request = async (method, params) => {
    methods.push(method)
    if (method === "user_view") {
      return { type: "user_found", data: { user: PROFILE_USER } }
    }
    if (method === "translate") {
      return Object.fromEntries(Object.keys(params.messages).map((key) => [key, key]))
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const anonymous = await loadFixture("/-/user/account-fixture", null, undefined)
  assert.equal(anonymous.voteHistory, undefined)
  assert.equal(methods.includes("vote_list_user"), false)
})

test("vote history page numbers fall back to the first page", () => {
  const parse = (value: string | null) =>
    parseUserVoteHistoryPage(
      new URLSearchParams(value === null ? "" : `votesPage=${value}`)
    )

  assert.equal(parse(null), 1)
  assert.equal(parse(""), 1)
  assert.equal(parse("0"), 1)
  assert.equal(parse("-3"), 1)
  assert.equal(parse("abc"), 1)
  assert.equal(parse("2.5"), 1)
  assert.equal(parse("3"), 3)
})

test("the profile renders a linked, timestamped vote table and pagination", () => {
  const pageData = {
    site: { name: "Profile Fixture Site" },
    site_file_domain: "files.wikijump.test",
    user: PROFILE_USER,
    internationalization: {
      "user-profile-votes": "Your votes on this wiki",
      "user-profile-votes-count": "120 votes",
      "user-profile-votes-page": "Page",
      "user-profile-votes-value": "Vote",
      "user-profile-votes-date": "Date",
      "user-profile-votes-empty": "No votes yet.",
      "user-profile-votes-previous": "Previous",
      "user-profile-votes-next": "Next"
    },
    voteHistory: {
      entries: VOTES,
      total: 120,
      page: 2,
      perPage: 50,
      pageCount: 3,
      path: "/-/user/account-fixture",
      hasPrevious: true,
      hasNext: true
    }
  }

  const body = render(userProfilePage, {
    props: {
      data: pageData,
      userData: {
        name: "Account Fixture",
        website: null,
        userPage: null,
        locales: ""
      }
    }
  }).body

  assert.match(body, /Your votes on this wiki/u)
  assert.match(body, /120 votes/u)
  assert.match(body, /href="\/scp-9506">SCP-9506<\/a>/u)
  assert.match(body, /href="\/tale:fixture">Fixture Tale<\/a>/u)
  assert.match(body, /<time datetime="2026-10-10T00:00:00Z">/u)
  assert.match(body, /data-rating-system="points"[^>]*>\s*\+1/u)
  assert.match(body, /data-rating-system="stars"[^>]*>\s*4/u)
  assert.match(body, /href="\/-\/user\/account-fixture\?votesPage=1" rel="prev"/u)
  assert.match(body, /href="\/-\/user\/account-fixture\?votesPage=3" rel="next"/u)
})

test("the profile omits the vote section when no history was loaded", () => {
  const body = render(userProfilePage, {
    props: {
      data: {
        site: { name: "Profile Fixture Site" },
        site_file_domain: "files.wikijump.test",
        user: PROFILE_USER,
        internationalization: {}
      },
      userData: {
        name: "Account Fixture",
        website: null,
        userPage: null,
        locales: ""
      }
    }
  }).body

  assert.doesNotMatch(body, /user-votes/u)
})
