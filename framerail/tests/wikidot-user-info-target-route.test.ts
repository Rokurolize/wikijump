import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { access, readFile } from "node:fs/promises"
import { test } from "node:test"

import {
  WIKIDOT_USER_INFO_MISSING,
  loadWikidotUserInfo,
  type UserInfoFound,
  type UserView
} from "../src/lib/server/wikidot-user-info.ts"
import { showUserProfileActionAuthenticationGuard } from "../src/lib/user-profile-action-auth-guard.ts"
import {
  assembledPageDocumentTitle,
  userInfoDisplayNameFromPageData
} from "../src/lib/wikidot/assembled-page-document-title.ts"

type UserViewUser = {
  user_id: number
  user_type: "regular" | "system" | "site" | "bot"
  created_at: string
  updated_at: string | null
  deleted_at: string | null
  name: string
  slug: string
  avatar_s3_hash: number[] | null
  email: string
  email_verified_at: string | null
  password: string
  real_name: string | null
  biography: string | null
  locales: string[]
}

type FoundUserView = (
  siteId: number,
  locales: string[],
  sessionToken: undefined,
  target: string
) => Promise<{ type: "user_found"; data: { user: UserViewUser } }>

const routeFiles = [
  "../src/routes/(app)/user[x+3a]info/[target]/+page.server.ts",
  "../src/routes/(app)/user[x+3a]info/[target]/+page.svelte"
]

test("GET /user:info/<target> has an encoded public route", async () => {
  for (const routeFile of routeFiles) {
    await assert.doesNotReject(access(new URL(routeFile, import.meta.url)))
  }
})

const publicUser: UserViewUser = {
  user_id: 169306,
  user_type: "regular",
  created_at: "2008-07-19T21:26:10Z",
  updated_at: "2026-08-10T00:00:00Z",
  deleted_at: null,
  name: `The <Administrator> & "owner" <script>alert(1)</script>`,
  slug: "the-administrator",
  avatar_s3_hash: [1, 2, 3],
  email: "not-public-email-marker",
  email_verified_at: "2026-08-10T00:00:00Z",
  password: "not-public",
  real_name: "Not Public",
  biography: "Not Public",
  locales: ["en"]
}

test("UserInfo calls the typed user view with the route target and no session", async () => {
  const calls: [number, string[], undefined, string][] = []
  const userView: FoundUserView = async (...args) => {
    calls.push(args)
    return { type: "user_found", data: { user: publicUser } }
  }

  await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: userView as unknown as UserView
  })

  assert.deepEqual(calls, [[7, ["en"], undefined, "the-administrator"]])
})

test("UserInfo rejects unsupported user-view response variants", async () => {
  await assert.rejects(
    loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: "the-administrator",
      userView: async () => ({ type: "unexpected", data: undefined }) as SsrModuleExport
    }),
    /Unexpected user view response 'unexpected'/u
  )
})

test("UserInfo projects only evidenced public identity fields", async () => {
  const result = await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: async () =>
      ({ type: "user_found", data: { user: publicUser } }) as SsrModuleExport
  })

  assert.deepEqual(result, {
    status: 200,
    view: "user_found",
    karmaEnabled: true,
    user: {
      userId: 169306,
      name: publicUser.name,
      slug: "the-administrator",
      staffPositions: [],
      accountType: "regular",
      createdAt: "2008-07-19T21:26:10Z",
      since: {
        epochSeconds: 1216502770,
        text: "19 Jul 2008 21:26",
        className:
          "odate time_1216502770 format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29"
      }
    },
    privateMessageControl: {
      label: "Write private message"
    },
    contactControl: { label: "Add to contacts", state: "anonymous" },
    abuseReportControl: { label: "flag user as abusive" }
  })
  assert.equal(JSON.stringify(result).includes("not-public"), false)
})

test("UserInfo exposes an avatar only through the existing trusted file seam", async () => {
  const hashes: number[][] = []
  const loadAvatar = async (hash: number[]) => {
    hashes.push(hash)
    return "data:image/png;base64,public-avatar"
  }
  const result = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: async () =>
      ({ type: "user_found", data: { user: publicUser } }) as SsrModuleExport,
    loadAvatar
  })) as UserInfoFound

  assert.deepEqual(hashes, [[1, 2, 3]])
  assert.equal(result.view, "user_found")
  assert.equal(result.user.avatar, "data:image/png;base64,public-avatar")
  assert.equal(JSON.stringify(result).includes("avatar_s3_hash"), false)
})

test("UserInfo route data is actor invariant", async () => {
  const userView: FoundUserView = async () => ({
    type: "user_found",
    data: { user: publicUser }
  })
  const common = {
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: userView as unknown as UserView
  }

  const anonymousActor = await loadWikidotUserInfo(common)
  const accountAActor = await loadWikidotUserInfo(common)

  assert.deepEqual(anonymousActor, accountAActor)
})

test("UserInfo route does not read cookies or forward a session", async () => {
  const source = await readFile(
    new URL(
      "../src/routes/(app)/user[x+3a]info/[target]/+page.server.ts",
      import.meta.url
    ),
    "utf8"
  )

  assert.doesNotMatch(source, /cookies|sessionToken|wikijump_token/u)
  assert.match(source, /target:\s*params\.target/u)
  assert.match(source, /resolveProfileContactState\(\s*targetUserType,\s*actorUserId,/u)
})

test("UserInfo since odate keeps the live no-JS UTC text for a zero-padded day", async () => {
  const result = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "ruengies-elaj",
    userView: async () =>
      ({
        type: "user_found",
        data: {
          user: {
            ...publicUser,
            user_id: 6193532,
            name: "Ruengies_Elaj",
            slug: "ruengies-elaj",
            created_at: "2020-03-06T02:00:33Z"
          }
        }
      }) as SsrModuleExport
  })) as UserInfoFound

  assert.deepEqual(result.user.since, {
    epochSeconds: 1583460033,
    text: "06 Mar 2020 02:00",
    className:
      "odate time_1583460033 format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29"
  })
})

for (const target of ["0", "-1"]) {
  test(`UserInfo target ${target} stays HTTP 200 with the exact missing body data`, async () => {
    const result = await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target,
      userView: async () => ({ type: "user_missing", data: undefined })
    })

    assert.deepEqual(result, {
      status: 200,
      view: "user_missing",
      error: WIKIDOT_USER_INFO_MISSING
    })
    assert.equal(JSON.stringify(result).includes("privateMessage"), false)
    assert.equal(JSON.stringify(result).includes("abuseReport"), false)
    assert.equal(JSON.stringify(result).includes("contact"), false)
    assert.equal(JSON.stringify(result).includes("avatar"), false)
    assert.equal(JSON.stringify(result).includes("href"), false)
  })
}

test("UserInfo view renders the evidenced action row without a redacted control", async () => {
  const source = await readFile(
    new URL("../src/routes/(app)/user[x+3a]info/[target]/+page.svelte", import.meta.url),
    "utf8"
  )

  assert.doesNotMatch(source, /\{@html\}|innerHTML/u)
  assert.match(source, /if !data\.user_session/u)
  assert.doesNotMatch(source, /page\.data\.user_session/u)
  assert.match(source, /compatibilityPrivateMessageDestination\(data\.user\.userId\)/u)
  assert.match(source, /data-action="write-private-message"/u)
  assert.match(source, /data-action="add-to-contacts"/u)
  assert.match(source, /data-action="flag-user-as-abusive"/u)
  assert.match(source, /data-target-user-id=\{data\.user\.userId\}/u)
  assert.match(source, /showUserProfileActionAuthenticationGuard\(errorPopupState\)/u)
  assert.match(source, /\{data\.user\.name\}/u)
  assert.match(source, /<div class="error-block">\{data\.error\}<\/div>/u)
  assert.doesNotMatch(source, /data-redacted-control/u)
})

const USER_INFO_ROUTE = "/(app)/user[x+3a]info/[target]"

const titleForUserInfoData = (pageData: unknown) =>
  assembledPageDocumentTitle({
    routeId: USER_INFO_ROUTE,
    pageTitle: "Main",
    siteName: "SCP Foundation",
    importedWikidot: true,
    manageSiteTakeover: false,
    userInfoDisplayName: userInfoDisplayNameFromPageData(USER_INFO_ROUTE, pageData)
  })

test("UserInfo route data selects the measured document titles", async () => {
  const found = await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: (async () => ({
      type: "user_found",
      data: { user: { ...publicUser, name: "The Administrator" } }
    })) as unknown as UserView
  })
  assert.equal(titleForUserInfoData(found), "Wikidot.com: The Administrator")
  assert.equal(userInfoDisplayNameFromPageData("/(app)/[slug]/[...extra]", found), null)
  assert.equal(
    userInfoDisplayNameFromPageData("/(native)/[x+2d]/user/[slug]", found),
    null
  )
  assert.equal(
    assembledPageDocumentTitle({
      routeId: "/(app)",
      pageTitle: "Main",
      siteName: "SCP Foundation",
      importedWikidot: true,
      manageSiteTakeover: false,
      userInfoDisplayName: userInfoDisplayNameFromPageData("/(app)", found)
    }),
    "Main - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      routeId: "/(native)/[x+2d]/user/[slug]",
      pageTitle: "The Administrator",
      siteName: "SCP Foundation",
      importedWikidot: true,
      manageSiteTakeover: false,
      userInfoDisplayName: "The Administrator"
    }),
    "SCP Foundation"
  )

  const rawName = await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: (async () => ({
      type: "user_found",
      data: { user: publicUser }
    })) as unknown as UserView
  })
  assert.equal(titleForUserInfoData(rawName), `Wikidot.com: ${publicUser.name}`)

  const missing = await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "this-user-does-not-exist-par-smp",
    userView: (async () => ({
      type: "user_missing",
      data: undefined
    })) as unknown as UserView
  })
  assert.equal(
    titleForUserInfoData(missing),
    "User Information - Wikidot - Free and Pro Wiki Hosting"
  )
})

test("the app layout feeds user info page data into the document title", async () => {
  const source = await readFile(
    new URL("../src/routes/(app)/+layout.svelte", import.meta.url),
    "utf8"
  )

  assert.match(source, /userInfoDisplayNameFromPageData\(page\.route\.id, page\.data\)/u)
  assert.match(source, /<title>\{documentTitle\}<\/title>/u)
})

test("an anonymous profile action opens the observed permission error without a write", () => {
  const popupState = {
    current: { state: false, title: null, message: null, data: null }
  }

  showUserProfileActionAuthenticationGuard(popupState)

  assert.deepEqual(popupState.current, {
    state: true,
    title: "Permission error",
    message: "Please note:",
    data: "Please create a Wikidot account and/or sign in first"
  })
})
