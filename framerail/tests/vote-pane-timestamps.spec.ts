import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const VOTE_CREATED_AT = "2026-10-10T00:00:00Z"

test("native vote list shows each vote's localized creation time", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto(`${APP_URL}/vote-pane-wikijump-probe`)
  expect(response?.status()).toBe(200)

  await waitForSvelteDelegatedHandler(page, ".button-vote")
  await page.locator(".button-vote").click()
  await expect(page.locator(".vote-panel")).toBeVisible()
  await page.locator(".view-vote-list").click()

  const voteItem = page.locator(".vote-item")
  await expect(voteItem).toHaveCount(1)
  await expect(voteItem).toContainText("456: 1")

  const createdAt = voteItem.locator("time.vote-created-at")
  await expect(createdAt).toBeVisible()
  await expect(createdAt).toHaveAttribute("datetime", VOTE_CREATED_AT)

  const localized = await page.evaluate(
    (timestamp) => new Date(timestamp).toLocaleString(),
    VOTE_CREATED_AT
  )
  await expect(createdAt).toHaveText(localized)
})
