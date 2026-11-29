import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const PROFILE_PATH = "/user:info/profile-action-probe"
const flagAction = '[data-action="flag-user-as-abusive"]'

async function useSession(page: any, token: string) {
  await page
    .context()
    .addCookies([{ name: "wikijump_token", value: token, url: `${APP_URL}/` }])
  await page.setExtraHTTPHeaders(SITE_HEADERS)
}

test("a profile report submits in a browser and is visible and resolvable in the reviewer queue", async ({
  page,
  request
}) => {
  await request.post(`${FIXTURE_URL}/reset-reports`)
  await useSession(page, "fixture-authenticated-session-token")
  await page.goto(`${APP_URL}${PROFILE_PATH}`)

  await waitForSvelteDelegatedHandler(page, flagAction)
  await page.locator(flagAction).click()
  const dialog = page.locator(".report-dialog")
  await expect(dialog).toBeVisible()
  await expect(dialog.locator(".title.modal-header")).toHaveText("Flag user")
  await expect(dialog).toContainText("Is Profile Action Probe an abusive user?")
  await expect(dialog).toContainText("No user will be automatically blocked")
  await expect(dialog.locator("input, textarea, select")).toHaveCount(1)
  await dialog.locator('button:has-text("Close this window")').click()
  await expect(dialog).toHaveCount(0)

  await page.locator(flagAction).click()
  await dialog.locator('button:has-text("This user is abusive")').click()
  await expect(page.locator(".report-success")).toContainText("Report submitted", {
    timeout: 15000
  })

  await useSession(page, "fixture-platform-session-token")
  const response = await page.goto(`${APP_URL}/-/admin`)
  expect(response?.status()).toBe(200)
  const reviewPanel = page.locator("#moderation-review")
  await expect(reviewPanel).toBeVisible()
  await expect(reviewPanel).toContainText("report")
  await expect(reviewPanel).toContainText("user:987658")
  await expect(reviewPanel).toContainText("6000008")
  await expect(reviewPanel).toContainText("abusive")

  await reviewPanel.locator('select[name="outcome"]').selectOption("action_taken")
  await reviewPanel
    .locator('input[name="resolutionNote"]')
    .fill("Browser evidence resolution")
  await reviewPanel.locator('button:has-text("Resolve")').click()
  await expect(reviewPanel).toContainText("No open review items.", { timeout: 15000 })
  await request.post(`${FIXTURE_URL}/reset-reports`)
})
