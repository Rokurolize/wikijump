import { expect, test } from "./hermetic-playwright"

test.setTimeout(90_000)

test("wikitext syntax warning blocks a page save and offers a one-shot override", async ({
  page
}) => {
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000005",
    "X-Wikijump-Site-Slug": "scp-wiki",
    cookie: "wikijump_token=fixture-session-token",
    origin: `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
  })
  await page.goto("/editor-save-ordinary-probe/edit")
  const editor = page.locator(".wikitext-editor .cm-content")
  await expect(editor).toBeVisible()
  await editor.click()
  await page.keyboard.press("Control+A")
  await page.keyboard.type("[[div]]unclosed")
  await expect(page.locator(".cm-diagnostic-error")).toBeVisible()
  await page
    .locator("#editor")
    .locator("button[type='submit'], input[type='submit']")
    .click()
  await expect(page.getByRole("dialog")).toBeVisible()
  await expect(page.getByRole("dialog")).toContainText("Jump to issue")
  await page.getByRole("button", { name: /Save anyway/ }).click()
  await expect(page).toHaveURL(/\/editor-save-ordinary-probe$/u)
})
