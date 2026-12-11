import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import { expect, test } from "./hermetic-playwright"

const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

async function useSession(page: SsrModuleExport, token: string) {
  await page.context().addCookies([
    {
      name: "wikijump_token",
      value: token,
      url: `${APP_URL}/`
    }
  ])
  await page.setExtraHTTPHeaders(SITE_HEADERS)
}

test("unauthorized members do not receive the filter-management surface", async ({
  page
}) => {
  await useSession(page, "fixture-authenticated-session-token")
  const response = await page.goto(`${APP_URL}/-/admin`)
  expect(response?.status()).toBe(401)
  await expect(page.locator("#filter-management")).toHaveCount(0)
  expect(await page.content()).not.toContain("fixture-blocked-title")
})

test("site admin lists creates edits deletes and restores site filters", async ({
  page
}) => {
  await useSession(page, "fixture-session-token")
  const response = await page.goto(`${APP_URL}/-/admin`)
  expect(response?.status()).toBe(200)

  const panel = page.locator("#filter-management")
  await expect(panel).toBeVisible()
  await expect(panel.getByText("Platform rules")).toHaveCount(0)
  await expect(panel.locator("#filter-scope-create option[value=site]")).toHaveCount(1)
  await expect(panel.locator("#filter-scope-create option[value=platform]")).toHaveCount(
    0
  )
  await expect(panel.locator('[data-filter-id="9101"]')).toBeVisible()
  await expect(panel).toContainText("fixture-blocked-title")

  await panel.locator("#filter-regex-create").fill("browser-created-filter")
  await panel.locator("#filter-description-create").fill("Browser created filter")
  await panel
    .locator('form[action="?/filterCreate"] input[name="filterTypes"][value="Page"]')
    .check()
  await panel.locator('form[action="?/filterCreate"] button[type="submit"]').click()
  await expect(panel).toContainText("browser-created-filter")

  const createdRow = panel.locator("tr", { hasText: "browser-created-filter" })
  await createdRow.locator("summary").click()
  await createdRow.locator('input[name="regex"]').fill("browser-updated-filter")
  await createdRow.locator('input[name="description"]').fill("Browser updated filter")
  await createdRow.locator('button:has-text("Update")').click()
  await expect(panel).toContainText("browser-updated-filter")
  await expect(panel).toContainText("Browser updated filter")

  const updatedRow = panel.locator("tr", { hasText: "browser-updated-filter" })
  await updatedRow.locator('button:has-text("Delete")').click()
  await expect(updatedRow).toContainText("Deleted")
  await updatedRow.locator('button:has-text("Restore")').click()
  await expect(updatedRow).toContainText("Active")
})

test("platform filters are visible only to platform staff", async ({ page }) => {
  await useSession(page, "fixture-platform-session-token")
  const response = await page.goto(`${APP_URL}/-/admin`)
  expect(response?.status()).toBe(200)

  const panel = page.locator("#filter-management")
  await expect(panel).toBeVisible()
  await expect(panel.getByRole("heading", { name: "Platform rules" })).toBeVisible()
  await expect(panel).toContainText("platform-only-filter")
  await expect(panel.locator("#filter-scope-create option[value=platform]")).toHaveCount(
    1
  )
})

test("a normal user receives a generic 5100 filter error without pattern leakage", async ({
  page
}) => {
  await useSession(page, "fixture-authenticated-session-token")
  await page.goto(`${APP_URL}/filter-blocked-creation/edit/true`)

  await page.locator(".wikitext-editor .cm-content").click()
  await page.keyboard.type("fixture-blocked-title")
  await page
    .locator("#editor")
    .locator("button[type='submit'], input[type='submit']")
    .click()

  const dialog = page.locator("#odialog-container .owindow.error")
  await expect(dialog).toBeVisible({ timeout: 15000 })
  await expect(dialog).toContainText("The request violates a configured content filter")
  const dialogText = await dialog.innerText()
  expect(dialogText).not.toContain("Fixture site filter")
  expect(dialogText).not.toContain("9101")
})

test("an authorized override saves the page and produces audit evidence", async ({
  page,
  request
}) => {
  const fixtureUrl = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
  await request.get(`${fixtureUrl}/filter-audit-events`)
  await useSession(page, "fixture-session-token")
  const slug = `filter-override-${Date.now()}`
  await page.goto(`${APP_URL}/${slug}/edit/true`)

  await page.locator(".wikitext-editor .cm-content").click()
  await page.keyboard.type("fixture-blocked-title")
  await page
    .locator("#editor")
    .locator("button[type='submit'], input[type='submit']")
    .click()

  const dialog = page.locator("#odialog-container .owindow.error")
  await expect(dialog).toBeVisible({ timeout: 15000 })
  await expect(dialog).toContainText("The request violates a configured content filter")
  await page.locator(".button-close-message").click()
  const overrideCheckbox = page.locator(".filter-override input[type=checkbox]")
  await expect(overrideCheckbox).toBeVisible({ timeout: 15000 })
  await overrideCheckbox.check()
  await page
    .locator("#editor")
    .locator("button[type='submit'], input[type='submit']")
    .click()

  await page.waitForURL((url) => url.pathname === `/${slug}`, { timeout: 15000 })

  const auditEvents: Record<string, JSONRPCParams>[] = await request
    .get(`${fixtureUrl}/filter-audit-events`)
    .then((response) => response.json())
  expect(
    auditEvents.some(
      (event: Record<string, JSONRPCParams>) =>
        event.event_type === "filter.violation" && event.filter_ids.includes(9101)
    )
  ).toBe(true)
  expect(
    auditEvents.some(
      (event: Record<string, JSONRPCParams>) =>
        event.event_type === "filter.override" &&
        event.filter_ids.includes(9101) &&
        event.scopes.includes("site")
    )
  ).toBe(true)
})

test("flag-tier content posts with a warning and a reviewer resolves the review item", async ({
  page
}) => {
  const slug = `filter-flagged-${Date.now()}`
  await useSession(page, "fixture-authenticated-session-token")
  await page.goto(`${APP_URL}/${slug}/edit/true`)

  await page.locator(".wikitext-editor .cm-content").click()
  await page.keyboard.type("flagged browser evidence fixture-flagged-term")
  await page
    .locator("#editor")
    .locator("button[type='submit'], input[type='submit']")
    .click()

  await page.waitForURL((url) => url.pathname === `/${slug}`, { timeout: 15000 })
  await expect(page.locator("body")).toContainText("fixture-flagged-term")

  await useSession(page, "fixture-session-token")
  const response = await page.goto(`${APP_URL}/-/admin`)
  expect(response?.status()).toBe(200)
  const reviewPanel = page.locator("#moderation-review")
  await expect(reviewPanel).toBeVisible()
  await expect(reviewPanel).toContainText("page:")
  await expect(reviewPanel).toContainText("Fixture public flag reason")
  await expect(reviewPanel).toContainText("fixture-flagged-term")

  await reviewPanel.locator('select[name="outcome"]').selectOption("no_action")
  await reviewPanel
    .locator('input[name="resolutionNote"]')
    .fill("Reviewed in browser evidence")
  await reviewPanel.locator('button:has-text("Resolve")').click()
  await expect(reviewPanel).toContainText("No open review items.", { timeout: 15000 })
})
