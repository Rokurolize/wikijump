import type { SsrModuleExport } from "./test-types.ts"
import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const PROFILE_PATH = "/user:info/profile-action-probe"
const flagAction = '[data-action="flag-user-as-abusive"]'

async function useSession(page: SsrModuleExport, token: string) {
  await page
    .context()
    .addCookies([{ name: "wikijump_token", value: token, url: `${APP_URL}/` }])
  await page.setExtraHTTPHeaders(SITE_HEADERS)
}

test("a profile abuse flag toggles through the Wikidot AJAX dialog and enters the reviewer queue", async ({
  page,
  request
}) => {
  await request.post(`${FIXTURE_URL}/reset-reports`)
  await useSession(page, "fixture-authenticated-session-token")
  await page.goto(`${APP_URL}${PROFILE_PATH}`)

  await waitForSvelteDelegatedHandler(page, flagAction)
  await page.locator(flagAction).click()
  const dialog = page.locator("#owindow-1")
  await expect(dialog).toBeVisible()
  await expect(dialog.locator(".title.modal-header")).toHaveText("Flag user")
  await expect(dialog).toContainText("Is Profile Action Probe an abusive user?")
  await expect(dialog).toContainText("No user will be automatically blocked")
  await expect(dialog).toContainText("Click below to toggle the flag.")
  await expect(dialog.locator("#flag-user-options-flag")).toBeVisible()
  await expect(dialog.locator("#flag-user-options-unflag")).toBeHidden()
  await dialog.locator('a:has-text("Close this window")').click()
  await expect(dialog).toHaveCount(0)

  await page.locator(flagAction).click()
  await page.locator("#owindow-1 a.flag-user-abusive").click()
  await expect(page.locator("#flag-user-options-flag")).toBeHidden()
  await expect(page.locator("#flag-user-options-unflag")).toBeVisible()

  await expect
    .poll(async () => {
      const response = await request.get(`${FIXTURE_URL}/report-items`)
      const items = await response.json()
      return items.some(
        (item: SsrModuleExport) =>
          item.status === "open" &&
          item.object_type === "user" &&
          item.object_id === "987658" &&
          item.reporter_user_id === 6000008 &&
          item.report_reason === "abusive"
      )
    })
    .toBe(true)

  await useSession(page, "fixture-authenticated-session-token")
  await page.goto(`${APP_URL}${PROFILE_PATH}`)
  await waitForSvelteDelegatedHandler(page, flagAction)
  await page.locator(flagAction).click()
  await expect(page.locator("#flag-user-options-flag")).toBeHidden()
  await expect(page.locator("#flag-user-options-unflag")).toBeVisible()
  await page.locator("#owindow-1 a.unflag-user-ok").click()
  await expect(page.locator("#flag-user-options-flag")).toBeVisible()
  await expect(page.locator("#flag-user-options-unflag")).toBeHidden()

  await expect
    .poll(async () => {
      const response = await request.get(`${FIXTURE_URL}/report-items`)
      const items = await response.json()
      return items.some(
        (item: SsrModuleExport) =>
          item.status === "resolved" &&
          item.object_type === "user" &&
          item.object_id === "987658" &&
          item.reporter_user_id === 6000008 &&
          item.resolution_outcome === "reporter_retracted"
      )
    })
    .toBe(true)

  await request.post(`${FIXTURE_URL}/reset-reports`)
})
