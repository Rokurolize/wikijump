import type { SsrModuleExport } from "./test-types.ts"
import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const SESSION_TOKEN = "fixture-authenticated-session-token"
const ALIAS_SLUG = "PAGE-WORKFLOW-PROBE"
const CANONICAL_SLUG = "page-workflow-probe"

const addSessionCookie = async (page: SsrModuleExport) => {
  await page
    .context()
    .addCookies([{ name: "wikijump_token", value: SESSION_TOKEN, url: APP_URL }])
}

const saveSettings = async (page: SsrModuleExport) => {
  const saveResponse = page.waitForResponse(
    (response: SsrModuleExport) =>
      new URL(response.url()).pathname === "/-/settings" &&
      response.request().method() === "POST"
  )
  await page.locator(".user-settings-actions .button-save").click()
  await saveResponse
}

const openSettings = async (page: SsrModuleExport) => {
  await page.goto("/-/settings")
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
}

test.afterEach(async ({ request }) => {
  await request.post(`${FIXTURE_URL}/reset-authenticated-profile`)
})

test("noredirect preference toggles, survives reload, and changes the following page view", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await addSessionCookie(page)

  await openSettings(page)
  await expect(page.locator("#user-no-redirect")).not.toBeChecked()

  await page.goto(`/${ALIAS_SLUG}`)
  await expect(page).toHaveURL(`${APP_URL}/${CANONICAL_SLUG}`)

  await openSettings(page)
  await page.locator("#user-no-redirect").check()
  await saveSettings(page)
  await page.reload()
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-no-redirect")).toBeChecked()

  await page.goto(`/${ALIAS_SLUG}`)
  await expect(page).toHaveURL(`${APP_URL}/${ALIAS_SLUG}`)

  await page.goto(`/${ALIAS_SLUG}/noredirect/false`)
  await expect(page).toHaveURL(new RegExp(`/${CANONICAL_SLUG}/noredirect/false$`, "u"))

  await openSettings(page)
  await page.locator("#user-no-redirect").uncheck()
  await saveSettings(page)
  await page.reload()
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-no-redirect")).not.toBeChecked()

  await page.goto(`/${ALIAS_SLUG}`)
  await expect(page).toHaveURL(`${APP_URL}/${CANONICAL_SLUG}`)

  await page.goto(`/${ALIAS_SLUG}/noredirect/true`)
  await expect(page).toHaveURL(`${APP_URL}/${ALIAS_SLUG}/noredirect/true`)
})
