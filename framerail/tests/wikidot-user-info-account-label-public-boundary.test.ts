import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

import {
  loadWikidotUserInfo,
  type UserInfoFound
} from "../src/lib/server/wikidot-user-info.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let userInfoPage: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ default: userInfoPage } = await vite.ssrLoadModule(
    "/src/routes/(app)/user[x+3a]info/[target]/+page.svelte"
  ))
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const foundTargets = [
  {
    user_id: 169306,
    user_type: "regular",
    created_at: "2008-07-19T21:26:10Z",
    name: "The Administrator",
    slug: "the-administrator",
    avatar_s3_hash: null
  },
  {
    user_id: 1698600,
    user_type: "regular",
    created_at: "2013-08-16T13:07:00Z",
    name: "Dr Clef",
    slug: "dr-clef",
    avatar_s3_hash: null
  }
]

const importedTargets = [
  {
    user_id: 1698600,
    user_type: "wikidot",
    created_at: "2013-08-16T13:07:00Z",
    fetched_at: "2026-08-13T00:00:00Z",
    is_deleted: false,
    name: "Dr Clef",
    slug: "dr-clef",
    avatar_s3_hash: null,
    real_name: null,
    gender: null,
    birthday: null,
    location: null,
    biography: null,
    website: null,
    karma: 0,
    is_pro: false
  },
  {
    user_id: 169306,
    user_type: "wikidot",
    created_at: "2008-07-19T21:26:10Z",
    fetched_at: "2026-08-13T00:00:00Z",
    is_deleted: false,
    name: "The Administrator",
    slug: "the-administrator",
    avatar_s3_hash: null,
    real_name: null,
    gender: null,
    birthday: null,
    location: null,
    biography: null,
    website: null,
    karma: 3,
    is_pro: false
  }
]

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/gu, "\\$&")

const karmaLevelNumber: Record<string, number> = {
  none: 0,
  low: 1,
  medium: 2,
  high: 3,
  "very high": 4,
  guru: 5
}

const karmaLine = (_userId: number, label: string) => {
  const level = karmaLevelNumber[label]
  return new RegExp(
    `<dt>Karma level:</dt>\\s*<dd>\\s*${escapeRegExp(label)}\\s*<img src="/wikijump/badges/karma-${level}\\.svg" alt="karma level"[^>]*>\\s*\\(<a href="https://www\\.wikidot\\.com/doc:karma" target="_blank">what is this\\?</a>\\)\\s*</dd>`,
    "u"
  )
}

const seekGullImportedTarget = {
  user_id: 9762095,
  user_type: "wikidot",
  created_at: "2025-07-07T18:13:00Z",
  fetched_at: "2026-10-07T00:00:00Z",
  is_deleted: false,
  name: "SeekGull",
  slug: "seekgull",
  avatar_s3_hash: null,
  real_name: "Martin",
  gender: "male",
  birthday: null,
  location: null,
  biography: null,
  website: "scp-wiki.wikidot.com/seekgull",
  karma: 4,
  is_pro: false
}

test("UserInfo SSR presents evidenced regular accounts as Wikidot free accounts and omits the field for missing targets", async () => {
  for (const user of foundTargets) {
    const data = await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: user.slug,
      userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
    })
    const body = render(userInfoPage, { props: { data } }).body

    assert.match(
      body,
      /<dt>Account type:<\/dt>\s*<dd>(?:<!--[^>]*-->)*free(?:<!--[^>]*-->)*<\/dd>/u
    )
    assert.doesNotMatch(body, /<dd>regular<\/dd>/u)
  }

  for (const target of ["0", "-1"]) {
    const data = await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target,
      userView: async () => ({ type: "user_missing", data: undefined })
    })
    const body = render(userInfoPage, { props: { data } }).body

    assert.doesNotMatch(body, /Account type:/u)
  }
})

test("UserInfo projects imported free accounts and the observed none/high karma labels", async () => {
  for (const [user, karmaLabel] of importedTargets.map(
    (user: SsrModuleExport, index: SsrModuleExport) => [user, ["none", "high"][index]]
  )) {
    const data = (await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: user.slug,
      userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
    })) as UserInfoFound
    const body = render(userInfoPage, { props: { data } }).body

    assert.equal(data.view, "user_found")
    assert.equal(data.user.accountType, "free")
    assert.equal(data.user.karmaLevel, karmaLabel)
    assert.match(
      body,
      /<dt>Account type:<\/dt>\s*<dd>(?:<!--[^>]*-->)*free(?:<!--[^>]*-->)*<\/dd>/u
    )
    assert.match(body, karmaLine(user.user_id, karmaLabel))
    if (user.user_id === 169306) {
      assert.match(
        body,
        /<span class="odate time_1216502770 format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29">19 Jul 2008 21:26<\/span>/u
      )
    }
  }
})

test("UserInfo presents evidence-backed imported public profile fields and very high karma", async () => {
  const data = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: seekGullImportedTarget.slug,
    userView: async () =>
      ({ type: "user_found", data: { user: seekGullImportedTarget } }) as SsrModuleExport
  })) as UserInfoFound
  const body = render(userInfoPage, { props: { data } }).body

  assert.equal(data.user.realName, "Martin")
  assert.equal(data.user.gender, "male")
  assert.equal(data.user.website, "scp-wiki.wikidot.com/seekgull")
  assert.equal(data.user.websiteHref, "https://scp-wiki.wikidot.com/seekgull")
  assert.equal(data.user.karmaLevel, "very high")
  assert.match(body, /<dt>Real name:<\/dt>\s*<dd>Martin<\/dd>/u)
  assert.match(body, /<dt>Gender:<\/dt>\s*<dd>male<\/dd>/u)
  assert.match(
    body,
    /<dt>Website:<\/dt>\s*<dd><a href="https:\/\/scp-wiki\.wikidot\.com\/seekgull">scp-wiki\.wikidot\.com\/seekgull<\/a><\/dd>/u
  )
  assert.match(body, karmaLine(seekGullImportedTarget.user_id, "very high"))
  assert.match(
    body,
    /<dt>Account type:<\/dt>\s*<dd>(?:<!--[^>]*-->)*free(?:<!--[^>]*-->)*<\/dd>/u
  )

  const labelOrder = [
    "Real name:",
    "Gender:",
    "Website:",
    "Wikidot user since:",
    "Account type:",
    "Karma level:"
  ].map((label) => body.indexOf(label))
  assert.ok(labelOrder.every((index) => index >= 0))
  assert.deepEqual(
    labelOrder,
    [...labelOrder].sort((first, second) => first - second)
  )

  assert.doesNotMatch(body, /Birthday:|From:|Biography:/u)
})

test("UserInfo renders evidenced imported birthday and location with Wikidot display shapes", async () => {
  // Birthday: /home/roku/.local/state/wikijump/muse-bhl/lanes/authors-2081-batch123/captures/profiles/4608911.html
  // SHA-256 89beaa2a9d29171bd63d4327882b6a6adc95520fbf52b05fc391a2fc76ebe200
  // shows <dt>Birthday:</dt> <dd>28 Sep 1239</dd> for sssszsz (user 4608911).
  // Stored-field semantic: lanes/authors-2081-batch123/profiles-parsed.json records birthday "1239-09-28".
  const birthdayUser = {
    ...seekGullImportedTarget,
    user_id: 4608911,
    name: "ssssssz",
    slug: "ssssssz",
    real_name: null,
    gender: "female",
    birthday: "1239-09-28",
    location: null,
    website: "http://sz-wiki.wikidot.com",
    karma: 4
  }
  const birthdayData = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: birthdayUser.slug,
    userView: async () =>
      ({ type: "user_found", data: { user: birthdayUser } }) as SsrModuleExport
  })) as UserInfoFound
  const birthdayBody = render(userInfoPage, { props: { data: birthdayData } }).body

  assert.equal(birthdayData.user.birthday, "28 Sep 1239")
  assert.equal("location" in birthdayData.user, false)
  assert.match(birthdayBody, /<dt>Birthday:<\/dt>\s*<dd>28 Sep 1239<\/dd>/u)
  assert.doesNotMatch(birthdayBody, /<dt>From:<\/dt>/u)
  assert.doesNotMatch(birthdayBody, /1239-09-28/u)

  // Location: /home/roku/.local/state/wikijump/muse-bhl/lanes/authors-2081-batch123/captures/profiles/8429021.html
  // SHA-256 583a310114a779c8ed6c525d7615a671eed9778f93608f063f39f365077e4f0d
  // shows <dt>From:</dt> <dd>Linares, Chile</dd> for Newser (user 8429021).
  // Stored-field semantic: lanes/authors-2081-batch123/profiles-parsed.json records location "Linares, Chile".
  const locationUser = {
    ...seekGullImportedTarget,
    user_id: 8429021,
    name: "Newser",
    slug: "newser",
    real_name: "███████ █████ ████████",
    gender: null,
    birthday: null,
    location: "Linares, Chile",
    website: null,
    karma: 0
  }
  const locationData = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: locationUser.slug,
    userView: async () =>
      ({ type: "user_found", data: { user: locationUser } }) as SsrModuleExport
  })) as UserInfoFound
  const locationBody = render(userInfoPage, { props: { data: locationData } }).body

  assert.equal(locationData.user.location, "Linares, Chile")
  assert.equal("birthday" in locationData.user, false)
  assert.match(locationBody, /<dt>From:<\/dt>\s*<dd>Linares, Chile<\/dd>/u)
  assert.doesNotMatch(locationBody, /<dt>Birthday:<\/dt>/u)

  const labelOrder = [
    "Real name:",
    "From:",
    "Wikidot user since:",
    "Account type:",
    "Karma level:"
  ].map((label) => locationBody.indexOf(label))
  assert.ok(labelOrder.every((index) => index >= 0))
  assert.deepEqual(
    labelOrder,
    [...labelOrder].sort((first, second) => first - second)
  )
})

test("UserInfo renders the evidenced birthday/location field order", async () => {
  // Order evidence: lanes/anon-remainder-2081/captures/profiles/2148899.html
  // SHA-256 609a2fcf82f7c6a5c5ffff7f00e703ffbb61d2fa343ca34a2d4ed9e6bb105225
  // shows Gender, Birthday, From, Wikidot user since, Account type, Karma level.
  // Stored-field semantic: same capture shape is an imported public profile; birthday/location are stored as date/string.
  const user = {
    ...seekGullImportedTarget,
    user_id: 2148899,
    name: "Elogee FishTruck",
    slug: "elogee-fishtruck",
    real_name: null,
    gender: "male",
    birthday: "1993-10-22",
    location: "San Antonio, Texas",
    website: null,
    karma: 2,
    is_pro: false
  }
  const data = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: user.slug,
    userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
  })) as UserInfoFound
  const body = render(userInfoPage, { props: { data } }).body

  assert.equal(data.user.birthday, "22 Oct 1993")
  assert.equal(data.user.location, "San Antonio, Texas")
  assert.equal(data.user.karmaLevel, "medium")
  const labelOrder = [
    "Gender:",
    "Birthday:",
    "From:",
    "Wikidot user since:",
    "Account type:",
    "Karma level:"
  ].map((label) => body.indexOf(label))
  assert.ok(labelOrder.every((index) => index >= 0))
  assert.deepEqual(
    labelOrder,
    [...labelOrder].sort((first, second) => first - second)
  )
})

test("UserInfo preserves an evidenced explicit-http imported website link", async () => {
  const user = {
    ...seekGullImportedTarget,
    website: "http://sz-wiki.wikidot.com"
  }
  const data = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: user.slug,
    userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
  })) as UserInfoFound
  const body = render(userInfoPage, { props: { data } }).body

  assert.equal(data.user.websiteHref, "http://sz-wiki.wikidot.com")
  assert.match(
    body,
    /<dd><a href="http:\/\/sz-wiki\.wikidot\.com">http:\/\/sz-wiki\.wikidot\.com<\/a><\/dd>/u
  )
})

test("UserInfo omits empty and tombstone imported profile fields", async () => {
  for (const user of [
    {
      ...seekGullImportedTarget,
      real_name: "",
      gender: "  ",
      birthday: "",
      location: "   ",
      biography: "Unrendered biography marker",
      website: ""
    },
    {
      ...seekGullImportedTarget,
      real_name: "Martin",
      gender: "male",
      birthday: "1980-01-02",
      location: "Unrendered location marker",
      biography: "Unrendered biography marker",
      website: "scp-wiki.wikidot.com/seekgull",
      is_deleted: true
    }
  ]) {
    const data = (await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: user.slug,
      userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
    })) as UserInfoFound
    const body = render(userInfoPage, { props: { data } }).body

    assert.equal("realName" in data.user, false)
    assert.equal("gender" in data.user, false)
    assert.equal("birthday" in data.user, false)
    assert.equal("location" in data.user, false)
    assert.equal("website" in data.user, false)
    assert.doesNotMatch(
      body,
      /Real name:|Gender:|Birthday:|From:|Website:|Martin|male|seekgull<\/dd>|1980-01-02|Unrendered/u
    )
  }
})

test("UserInfo omits malformed imported birthday values", async () => {
  for (const birthday of ["Jan 2, 1980", "1980/01/02", "not-a-date", "1980-1-2"]) {
    const user = {
      ...seekGullImportedTarget,
      birthday
    }
    const data = (await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: user.slug,
      userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
    })) as UserInfoFound
    const body = render(userInfoPage, { props: { data } }).body

    assert.equal("birthday" in data.user, false)
    assert.doesNotMatch(body, /Birthday:/u)
  }
})

test("UserInfo keeps an imported Pro profile without inventing an account-type label", async () => {
  const user = { ...importedTargets[1], is_pro: true }
  const data = (await loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: user.slug,
    userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
  })) as UserInfoFound
  const body = render(userInfoPage, { props: { data } }).body

  assert.equal(data.view, "user_found")
  assert.equal("accountType" in data.user, false)
  assert.equal(data.user.karmaLevel, "high")
  assert.match(body, /The Administrator/u)
  assert.match(
    body,
    /<dt>Account type:<\/dt>\s*<dd>(?:<!--[^>]*-->)*Pro\s+<img src="\/wikijump\/badges\/pro\.svg" alt="Pro account"[^>]*>(?:<!--[^>]*-->)*<\/dd>/u
  )
})

test("UserInfo projects the evidenced imported medium karma label", async () => {
  // Karma 2 -> medium evidenced by:
  // - lanes/authors-2081-batch123/captures/profiles/6193532.html (SHA-256 10d321e8263afde5b829ed86387ea342f99846e40e5d71c4fb5228aa88e8bdc5)
  //   shows "medium" for Ruengies_Elaj (user 6193532)
  // - lanes/authors-2081-batch123/captures/profiles/8600417.html (SHA-256 8f34229f60fcbf229ea177feba0a270db87fd8edd219182d54ac18c193e032c4)
  //   shows "medium" for rayris (user 8600417)
  // Stored-field semantic: lanes/authors-2081-batch123/profiles-parsed.json records karma 2 for both users.
  for (const user of [
    {
      ...importedTargets[0],
      user_id: 6193532,
      name: "Ruengies_Elaj",
      slug: "ruengies-elaj",
      karma: 2
    },
    { ...importedTargets[0], user_id: 8600417, name: "rayris", slug: "rayris", karma: 2 }
  ]) {
    const data = (await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: user.slug,
      userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
    })) as UserInfoFound
    const body = render(userInfoPage, { props: { data } }).body

    assert.equal(data.view, "user_found")
    assert.equal(data.user.karmaLevel, "medium")
    assert.match(body, karmaLine(user.user_id, "medium"))
  }
})

test("UserInfo omits unobserved imported karma labels", async () => {
  // Karma 1 ("low") has display-shape evidence in retained captures (e.g.
  // lanes/authors-2081-batch126/captures/profiles/1623386.html SHA-256 22b85bef2e9960830326a51bb47ec5ce8694d0ee47bac013f698b434611e0bd5,
  // lanes/authors-2081-batch126/captures/profiles/2810958.html SHA-256 96562269ccb132920696685446cb28bd1182b4ca4eeddeef2bd89214d99e7467)
  // but no retained local numeric stored-field semantic tying those captures to karma=1.
  // Karma 5 has no retained display/semantic evidence in the scoped captures.
  for (const karma of [1, 5]) {
    const user = { ...importedTargets[0], karma }
    const data = (await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target: user.slug,
      userView: async () => ({ type: "user_found", data: { user } }) as SsrModuleExport
    })) as UserInfoFound
    const body = render(userInfoPage, { props: { data } }).body

    assert.equal(data.view, "user_found")
    assert.equal("karmaLevel" in data.user, false)
    assert.doesNotMatch(body, /Karma level:/u)
  }
})
