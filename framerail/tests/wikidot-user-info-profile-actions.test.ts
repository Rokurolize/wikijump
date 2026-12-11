import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

import {
  loadWikidotUserInfo,
  resolveProfileContactState
} from "../src/lib/server/wikidot-user-info.ts"
import { showUserProfileActionAuthenticationGuard } from "../src/lib/user-profile-action-auth-guard.ts"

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

const publicUser: Record<string, unknown> = {
  user_id: 169306,
  user_type: "regular",
  created_at: "2008-07-19T21:26:10Z",
  updated_at: "2026-08-10T00:00:00Z",
  deleted_at: null,
  name: `The <Administrator> & "owner" <script>alert(1)</script>`,
  slug: "the-administrator",
  avatar_s3_hash: null,
  email: "not-public-email-marker",
  email_verified_at: null,
  password: "not-public",
  real_name: "Not Public",
  biography: "Not Public",
  locales: ["en"]
}

const loadFoundProfile = (): Promise<SsrModuleExport> =>
  loadWikidotUserInfo({
    siteId: 7,
    locales: ["en"],
    target: "the-administrator",
    userView: async () =>
      ({ type: "user_found", data: { user: publicUser } }) as SsrModuleExport
  })

test("UserInfo projects the live action row as three evidenced controls", async () => {
  const data = await loadFoundProfile()

  assert.deepEqual(data.privateMessageControl, {
    label: "Write private message"
  })
  assert.deepEqual(data.contactControl, {
    label: "Add to contacts",
    state: "anonymous"
  })
  assert.deepEqual(data.abuseReportControl, { label: "flag user as abusive" })
  assert.equal(data.user.userId, 169306)
})

test("UserInfo keeps the public projection free of private account state", async () => {
  const data = await loadFoundProfile()
  const serialized = JSON.stringify(data)

  for (const marker of [
    "not-public",
    "email",
    "password",
    "session",
    "biography",
    "real_name"
  ]) {
    assert.equal(serialized.includes(marker), false, `${marker} leaked`)
  }
})

test("an anonymous profile renders the actionable action row", async () => {
  const data = await loadFoundProfile()
  const body = render(userInfoPage, { props: { data } }).body

  assert.match(body, /<a[^>]*data-action="write-private-message"[^>]*>/u)
  assert.match(body, /href="\/account\/messages#\/new\/169306"/u)
  assert.doesNotMatch(body, /data-redacted-control/u)
  assert.match(body, /<a[^>]*data-action="flag-user-as-abusive"[^>]*>/u)
  assert.match(body, /data-target-user-id="169306"/u)
  assert.match(body, /data-action="add-to-contacts"/u)
  assert.match(body, />\s*Add to contacts\s*</u)
  assert.doesNotMatch(body, /does not have a local account/u)
  assert.match(
    body,
    /<span class="odate time_1216502770 format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29">19 Jul 2008 21:26<\/span>/u
  )
  assert.doesNotMatch(body, /userkarma\.php/u)
  assert.match(body, /The &lt;Administrator> &amp; "owner"/u)
  assert.doesNotMatch(body, /<script>alert\(1\)/u)
  assert.doesNotMatch(body, /<Administrator>/u)
})

test("an authenticated viewer gets live message contact and report actions", async () => {
  const data = await loadFoundProfile()
  const body = render(userInfoPage, {
    props: {
      data: {
        ...data,
        contactControl: { ...data.contactControl, state: "none" },
        user_session: { user: { user_id: 42 } }
      }
    }
  }).body

  const message = /<a[^>]*data-action="write-private-message"[^>]*>/.exec(body)
  assert.ok(message, "write-private-message rendered")
  assert.match(message[0], /href="\/account\/messages#\/new\/169306"/u)
  assert.match(body, /data-action="add-to-contacts"/u)
  assert.match(body, /data-action="flag-user-as-abusive"/u)
  assert.match(body, /profile-title/u)
  assert.match(body, /The &lt;Administrator> &amp; "owner"/u)
})

test("a missing target renders no action row and no destination", async () => {
  for (const target of ["0", "-1"]) {
    const data = await loadWikidotUserInfo({
      siteId: 7,
      locales: ["en"],
      target,
      userView: async () => ({ type: "user_missing", data: undefined })
    })
    const body = render(userInfoPage, { props: { data } }).body

    assert.match(body, /User does not exist\./u)
    assert.doesNotMatch(body, /data-action=/u)
    assert.doesNotMatch(body, /\/account\/messages/u)
  }
})

test("contact and report controls keep the viewer on the profile", async () => {
  const data = await loadFoundProfile()
  const body = render(userInfoPage, { props: { data } }).body

  for (const action of ["add-to-contacts", "flag-user-as-abusive"]) {
    const anchor = new RegExp(`<a[^>]*data-action="${action}"[^>]*>`, "u").exec(body)
    assert.ok(anchor, `${action} rendered`)
    assert.match(anchor[0], /href="javascript:;"/u, `${action} does not navigate`)
  }

  const message = /<a[^>]*data-action="write-private-message"[^>]*>/.exec(body)
  assert.ok(message, "write-private-message rendered")
  assert.doesNotMatch(message[0], /javascript:/u, "message control is a real navigation")
})

test("only the private-message destination carries the numeric target identity", async () => {
  const data = await loadFoundProfile()
  const body = render(userInfoPage, { props: { data } }).body
  const hrefs = [...body.matchAll(/href="([^"]*)"/gu)].map((match) => match[1])

  assert.equal(hrefs.filter((href) => href.includes("169306")).length, 1, hrefs.join(","))
  assert.ok(hrefs.includes("/account/messages#/new/169306"))
})

test("the same-page contact control and AJAX report activation use the guard", async () => {
  const source = await readFile(
    new URL("../src/routes/(app)/user[x+3a]info/[target]/+page.svelte", import.meta.url),
    "utf8"
  )

  assert.ok(
    source.includes(
      'import { showUserProfileActionAuthenticationGuard } from "$lib/user-profile-action-auth-guard.js"'
    ),
    "guard module imported"
  )
  const activations = source.match(
    /showUserProfileActionAuthenticationGuard\(errorPopupState\)/gu
  )
  assert.ok(
    activations && activations.length >= 1,
    "same-page guard wiring invokes the guard"
  )
  assert.match(source, /activateWikidotFlagUser/u)
})

test("anonymous imported profiles keep Add to contacts and signed-in imported profiles stay unavailable", () => {
  assert.deepEqual(
    resolveProfileContactState("wikidot", undefined, {
      state: "anonymous"
    }),
    { state: "anonymous" }
  )
  assert.deepEqual(
    resolveProfileContactState("wikidot", 42, {
      state: "none",
      relationId: 9
    }),
    { state: "unavailable" }
  )
  assert.deepEqual(
    resolveProfileContactState("regular", 42, {
      state: "existing-contact",
      relationId: 9
    }),
    { state: "existing-contact", relationId: 9 }
  )
})

test("the profile action guard only opens the frozen dialog", () => {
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
  assert.equal(Object.keys(popupState.current).length, 4)
})
