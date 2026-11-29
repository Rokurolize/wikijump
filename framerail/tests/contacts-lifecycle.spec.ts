import { expect, test } from "./hermetic-playwright"

const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const PROFILE_PATH = "/user:info/profile-action-probe"

const clickAndWaitForNavigation = async (
  page: import("@playwright/test").Page,
  locator: import("@playwright/test").Locator
) => {
  const navigation = page.waitForNavigation({ waitUntil: "load" })
  await locator.click()
  await navigation
}

const MEMBER_TOKEN = "fixture-authenticated-session-token"
const TARGET_TOKEN = "fixture-contact-target-session-token"
const PAIR_ALPHA_TOKEN = "fixture-contact-alpha-session-token"
const PAIR_BETA_TOKEN = "fixture-contact-beta-session-token"

const login = async (page: import("@playwright/test").Page) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/-/login")
  await page.locator("#login-name-or-email").fill("fixture-member")
  await page.locator("#login-password").fill("fixture-member-password")
  await clickAndWaitForNavigation(page, page.locator("#login button[type='submit']"))
  await expect
    .poll(async () =>
      (await page.context().cookies()).some((cookie) => cookie.name === "wikijump_token")
    )
    .toBe(true)
}

const replaceSession = async (page: import("@playwright/test").Page, token: string) => {
  const origin = new URL(page.url()).origin
  await page.context().clearCookies()
  await page.context().addCookies([
    {
      name: "wikijump_token",
      value: token,
      url: origin
    }
  ])
}

const sendRequestFromProfile = async (page: import("@playwright/test").Page) => {
  await page.goto(PROFILE_PATH)
  await clickAndWaitForNavigation(page, page.locator('[data-action="add-to-contacts"]'))
  await expect(page.locator('[data-contact-state="outgoing-request"]')).toHaveText(
    /Contact request sent/
  )
}

test.beforeEach(async ({ request }) => {
  await request.post(`${FIXTURE_URL}/reset-contacts`)
})

test("contacts complete request, decline, cancel, accept, list, and removal flows", async ({
  page
}) => {
  await login(page)

  await sendRequestFromProfile(page)
  await page.goto("/-/contacts")
  await expect(page.locator("#outgoing-contact-requests li")).toContainText(
    "Profile Action Probe"
  )

  await replaceSession(page, TARGET_TOKEN)
  await page.goto("/-/contacts")
  await expect(page.locator("#incoming-contact-requests li")).toContainText(
    "Fixture Member"
  )
  await clickAndWaitForNavigation(
    page,
    page
      .locator("#incoming-contact-requests li", { hasText: "Fixture Member" })
      .getByRole("button", { name: "Decline" })
  )
  await expect(page.locator("#incoming-contact-requests")).toHaveCount(0)

  await replaceSession(page, MEMBER_TOKEN)
  await sendRequestFromProfile(page)
  await page.goto("/-/contacts")
  await clickAndWaitForNavigation(
    page,
    page
      .locator("#outgoing-contact-requests li", { hasText: "Profile Action Probe" })
      .getByRole("button", { name: "Cancel request" })
  )
  await expect(page.locator("#outgoing-contact-requests")).toHaveCount(0)

  await sendRequestFromProfile(page)
  await replaceSession(page, TARGET_TOKEN)
  await page.goto("/-/contacts")
  await clickAndWaitForNavigation(
    page,
    page
      .locator("#incoming-contact-requests li", { hasText: "Fixture Member" })
      .getByRole("button", { name: "Accept" })
  )
  await expect(page.locator("#contact-list li")).toContainText("Fixture Member")

  await page.goto("/user:info/fixture-member")
  await expect(page.locator('[data-contact-state="existing-contact"]')).toHaveText(
    /In your contacts/
  )

  await replaceSession(page, MEMBER_TOKEN)
  await page.goto("/-/contacts")
  await expect(page.locator("#contact-list li")).toContainText("Profile Action Probe")

  await replaceSession(page, TARGET_TOKEN)
  await page.goto("/-/contacts")
  await clickAndWaitForNavigation(
    page,
    page
      .locator("#contact-list li", { hasText: "Fixture Member" })
      .getByRole("button", { name: "Remove" })
  )
  await expect(page.locator("#contact-list")).toHaveCount(0)
  await expect(page.locator("#page-content")).toContainText("No contacts yet.")

  await replaceSession(page, MEMBER_TOKEN)
  await page.goto("/-/contacts")
  await expect(page.locator("#contact-list")).toHaveCount(0)
})

test("a second contact pair exercises cancel and decline", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/-/login")
  await replaceSession(page, PAIR_ALPHA_TOKEN)

  await page.goto("/user:info/contact-pair-beta")
  await clickAndWaitForNavigation(page, page.locator('[data-action="add-to-contacts"]'))
  await expect(page.locator('[data-contact-state="outgoing-request"]')).toHaveText(
    /Contact request sent/
  )

  await page.goto("/-/contacts")
  await clickAndWaitForNavigation(
    page,
    page
      .locator("#outgoing-contact-requests li", { hasText: "Contact Pair Beta" })
      .getByRole("button", { name: "Cancel request" })
  )
  await expect(page.locator("#outgoing-contact-requests")).toHaveCount(0)

  await page.goto("/user:info/contact-pair-beta")
  await clickAndWaitForNavigation(page, page.locator('[data-action="add-to-contacts"]'))
  await replaceSession(page, PAIR_BETA_TOKEN)
  await page.goto("/-/contacts")
  await expect(page.locator("#incoming-contact-requests li")).toContainText(
    "Contact Pair Alpha"
  )
  await clickAndWaitForNavigation(
    page,
    page
      .locator("#incoming-contact-requests li", { hasText: "Contact Pair Alpha" })
      .getByRole("button", { name: "Decline" })
  )
  await expect(page.locator("#incoming-contact-requests")).toHaveCount(0)
})

test("an imported identity renders the unavailable contact state", async ({ page }) => {
  await login(page)
  await page.goto("/user:info/imported-profile-probe")

  await expect(page.locator('[data-contact-state="unavailable"]')).toHaveText(
    /Contacts are unavailable because this user does not have a local account/
  )
  await expect(page.locator('button[data-action="add-to-contacts"]')).toHaveCount(0)
})

test("settings links to contacts and anonymous contacts access redirects to login", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/-/contacts")
  await expect(page).toHaveURL(/\/-\/login$/u)

  await login(page)
  await page.goto("/-/settings")
  await expect(page.locator("#user-contacts-link")).toHaveText("Contacts")
  await page.locator("#user-contacts-link").click()
  await expect(page).toHaveURL(/\/-\/contacts$/u)
  await expect(page.locator("#page-content h1").first()).toHaveText("Contacts")
})
