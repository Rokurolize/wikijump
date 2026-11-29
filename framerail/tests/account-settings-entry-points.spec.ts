import { expect, test } from "./hermetic-playwright"

const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const DELETE_WARNING =
  "Deleting your account is permanent. Your wikis will stay hosted. We will email a confirmation link to your account address. Follow it, then confirm with your password."

const clickAndWaitForNavigation = async (
  page: import("@playwright/test").Page,
  locator: import("@playwright/test").Locator
) => {
  const navigation = page.waitForNavigation({ waitUntil: "domcontentloaded" })
  await locator.click()
  await navigation
}

const gotoApp = (page: import("@playwright/test").Page, path: string) =>
  page.goto(path, { waitUntil: "domcontentloaded" })

test.afterEach(async ({ request }) => {
  await request.post(`${FIXTURE_URL}/reset-authenticated-profile`)
})

const login = async (page: import("@playwright/test").Page) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await gotoApp(page, "/-/login")
  await page.locator("#login-name-or-email").fill("fixture-member")
  await page.locator("#login-password").fill("fixture-member-password")
  await clickAndWaitForNavigation(page, page.locator("#login button[type='submit']"))
  await expect
    .poll(async () =>
      (await page.context().cookies()).some((cookie) => cookie.name === "wikijump_token")
    )
    .toBe(true)
}

test("settings entry points reach verification, password recovery, and account deletion", async ({
  page,
  request
}) => {
  test.setTimeout(60_000)
  await request.post(`${FIXTURE_URL}/reset-authenticated-profile`)
  await login(page)

  await gotoApp(page, "/-/settings")
  await expect(page.locator("#user-account-security-heading")).toHaveText(
    "Account security"
  )
  await expect(page.locator("#user-email-verification-state")).toHaveText(
    "Your email address is verified."
  )
  await expect(page.locator("#user-delete-account-warning")).toHaveText(DELETE_WARNING)

  await request.post(`${FIXTURE_URL}/set-authenticated-email-verified?verified=0`)
  await page.reload()
  await expect(page.locator("#user-email-verification-state")).toHaveText(
    "Your email address is not verified."
  )
  await request.post(`${FIXTURE_URL}/set-authenticated-email-verified?verified=1`)

  await expect(page.locator("#user-email-verification-link")).toHaveAttribute(
    "href",
    "../-/verify-email"
  )
  await clickAndWaitForNavigation(page, page.locator("#user-email-verification-link"))
  await expect(page).toHaveURL(/\/-\/verify-email$/u)
  await expect(page.locator("article h1")).toHaveText("Verify Email")

  await gotoApp(page, "/-/settings")
  await expect(page.locator("#user-contacts-link")).toHaveAttribute(
    "href",
    "../-/contacts"
  )
  await expect(page.locator("#user-password-reset-link")).toHaveAttribute(
    "href",
    "../-/forgot"
  )
  await clickAndWaitForNavigation(page, page.locator("#user-password-reset-link"))
  await expect(page).toHaveURL(/\/-\/forgot$/u)
  await expect(page.locator("article h1")).toHaveText("Password Recovery")

  await gotoApp(page, "/-/settings")
  await expect(page.locator("#user-delete-account-link")).toHaveAttribute(
    "href",
    "../-/delete-account"
  )
  await clickAndWaitForNavigation(page, page.locator("#user-delete-account-link"))
  await expect(page).toHaveURL(/\/-\/delete-account$/u)
  await expect(page.locator("article h1")).toHaveText("Delete Account")
  await expect(page.locator(".auth-notice")).toHaveText(DELETE_WARNING)
})

test("anonymous settings access still redirects to login", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await gotoApp(page, "/-/settings")
  await expect(page).toHaveURL(/\/-\/login$/u)
  await expect(page.locator("#user-account-security-heading")).toHaveCount(0)
})
