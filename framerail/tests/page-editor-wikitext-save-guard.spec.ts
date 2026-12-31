import { expect, test } from "./hermetic-playwright"

test.setTimeout(90_000)

const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`

const editorHeaders = () => ({
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki",
  cookie: "wikijump_token=fixture-session-token",
  origin: `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
})

test.beforeEach(async ({ request }) => {
  await request.post(`${FIXTURE_URL}/clear-page-edit-locks`)
  await request.post(`${FIXTURE_URL}/clear-page-drafts`)
  await request.post(`${FIXTURE_URL}/reset-fixture-page?slug=editor-save-ordinary-probe`)
})

test("structural wikitext diagnostics update as syntax is repaired", async ({ page }) => {
  await page.setExtraHTTPHeaders(editorHeaders())
  await page.goto("/editor-save-ordinary-probe/edit")
  const editor = page.locator(".wikitext-editor .cm-content")
  await expect(editor).toBeVisible({ timeout: 10_000 })
  await editor.click()
  await page.keyboard.press("Control+A")
  await page.keyboard.type("[[div]]unclosed")
  await expect(page.locator(".cm-lintRange-error")).toBeVisible()
  await expect(page.locator(".cm-lint-marker-error").first()).toBeVisible()

  await page.keyboard.type("\n[[/div]]")
  await expect(page.locator(".cm-lintRange-error")).toHaveCount(0)
  await expect(page.locator(".cm-lint-marker-error")).toHaveCount(0)
})

test("wikitext syntax warning blocks a page save and offers a one-shot override", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(editorHeaders())
  await page.goto("/editor-save-ordinary-probe/edit")
  const editor = page.locator(".wikitext-editor .cm-content")
  await expect(editor).toBeVisible({ timeout: 10_000 })
  await editor.click()
  await page.keyboard.press("Control+A")
  await page.keyboard.type("[[div]]unclosed")
  await expect(page.locator(".cm-lintRange-error")).toBeVisible()
  await expect(page.locator(".cm-lint-marker-error").first()).toBeVisible()
  await page
    .locator("#editor")
    .locator("button[type='submit'], input[type='submit']")
    .click()
  await expect(page.getByRole("dialog")).toBeVisible()
  await expect(page.getByRole("dialog")).toContainText("Jump to issue")
  await page.getByRole("button", { name: /Save anyway/ }).click()
  await expect(page).toHaveURL(/\/editor-save-ordinary-probe$/u)
})
