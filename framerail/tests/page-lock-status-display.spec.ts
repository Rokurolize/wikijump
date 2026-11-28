import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const AUTHENTICATED_HEADERS = {
  ...SITE_HEADERS,
  cookie: "wikijump_token=fixture-session-token"
}
const LOCK_REASON = "Fixture moderation hold for display test."
const BYPASS_LOCK_REASON = "Fixture author-edit lock for display test."

test.describe("persistent page lock status display", () => {
  test("a locked page shows its state and reason on the page view", async ({ page }) => {
    await page.setExtraHTTPHeaders(SITE_HEADERS)

    await page.goto("/lock-status-probe", { waitUntil: "domcontentloaded" })
    const viewStatus = page.locator("[data-page-lock-status]")
    await expect(viewStatus).toBeVisible()
    await expect(viewStatus).toContainText("This page is locked.")
    await expect(viewStatus).toContainText(LOCK_REASON)
    await expect(viewStatus).not.toContainText(
      "You have permission to edit this page despite the lock."
    )
  })

  test("a bypassing editor sees the lock state and reason before editing", async ({
    page
  }) => {
    await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)

    await page.goto("/lock-status-bypass-probe", { waitUntil: "domcontentloaded" })
    const viewStatus = page.locator("[data-page-lock-status]")
    await expect(viewStatus).toBeVisible()
    await expect(viewStatus).toContainText("This page is locked.")
    await expect(viewStatus).toContainText(BYPASS_LOCK_REASON)
    await expect(viewStatus).toContainText(
      "You have permission to edit this page despite the lock."
    )

    await page.goto("/lock-status-bypass-probe/edit", { waitUntil: "domcontentloaded" })
    const editorStatus = page.locator("[data-page-lock-status]")
    await expect(editorStatus).toBeVisible()
    await expect(editorStatus).toContainText("This page is locked.")
    await expect(editorStatus).toContainText(BYPASS_LOCK_REASON)
    await expect(editorStatus).toContainText(
      "You have permission to edit this page despite the lock."
    )
    await expect(page.locator(".wikitext-editor .cm-content")).toBeVisible({
      timeout: 30_000
    })
  })

  test("an unlocked page shows no lock state or reason", async ({ page }) => {
    await page.setExtraHTTPHeaders(SITE_HEADERS)

    await page.goto("/main", { waitUntil: "domcontentloaded" })
    await expect(page.locator("[data-page-lock-status]")).toHaveCount(0)

    await page.goto("/main/edit", { waitUntil: "domcontentloaded" })
    await expect(page.locator("[data-page-lock-status]")).toHaveCount(0)
  })

  test("a lock denial is presented differently from a permission denial", async ({
    page
  }) => {
    await page.setExtraHTTPHeaders(SITE_HEADERS)

    await page.goto("/lock-status-probe", { waitUntil: "domcontentloaded" })
    await waitForSvelteDelegatedHandler(page, "#edit-button")
    await page.locator("#edit-button").click()

    await expect(page.locator("#owindow-1 .title")).toHaveText("Page locked")
    await expect(page.locator("#modal-title")).toHaveText("Please note:")
    const lockMessage = page.locator(".modal-message-extra")
    await expect(lockMessage).toContainText(LOCK_REASON)
    await expect(lockMessage).not.toContainText("Sorry, you can not edit this page")
    await expect(page.locator(".modal-action-link")).toHaveCount(0)

    await page.goto("/wikidot-login-probe", { waitUntil: "domcontentloaded" })
    await waitForSvelteDelegatedHandler(page, "#edit-button")
    await page.locator("#edit-button").click()

    await expect(page.locator("#owindow-1 .title")).toHaveText("Permission error")
    await expect(page.locator(".modal-message-extra")).toContainText(
      "Sorry, you can not edit this page"
    )
  })
})
