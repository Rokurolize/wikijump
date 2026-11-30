import { expect, test } from "./hermetic-playwright"

const AUTHENTICATED_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki",
  cookie: "wikijump_token=fixture-session-token"
}

test("site admin pastes batch blocks and sees per-target outcomes", async ({ page }) => {
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(200)

  const batch = page.locator(".batch-blocks")
  await expect(batch).toBeVisible()
  await expect(batch).toContainText("Batch blocks")
  await batch.locator("#batch-user-ids").fill("6000101, 6000102\n6999999\n0")
  await batch.locator("#batch-block-reason").fill("Fixture raid response")
  const actionResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/blockBatch") &&
      response.request().method() === "POST"
  )
  await batch.getByRole("button", { name: "Block users" }).click()
  expect((await actionResponse).status()).toBe(200)

  await expect(page.locator('[data-batch-user-id="6000101"]')).toContainText("Blocked")
  await expect(page.locator('[data-batch-user-id="6000101"]')).toHaveAttribute(
    "data-batch-user-id",
    "6000101"
  )
  await expect(
    page.locator('[data-batch-user-id="6000101"] [data-batch-outcome]')
  ).toHaveAttribute("data-batch-outcome", "banned")
  await expect(page.locator('[data-batch-user-id="6000102"]')).toContainText(
    "Already blocked"
  )
  await expect(
    page.locator('[data-batch-user-id="6000102"] [data-batch-outcome]')
  ).toHaveAttribute("data-batch-outcome", "already_banned")
  await expect(page.locator('[data-batch-user-id="6999999"]')).toContainText(
    "User not found"
  )
  await expect(
    page.locator('[data-batch-user-id="6999999"] [data-batch-outcome]')
  ).toHaveAttribute("data-batch-outcome", "not_found")
  await expect(page.locator('[data-batch-user-id="0"]')).toContainText("Invalid user ID")
  await expect(
    page.locator('[data-batch-user-id="0"] [data-batch-outcome]')
  ).toHaveAttribute("data-batch-outcome", "invalid")
})
