import { expect, test } from "./hermetic-playwright"

const origin = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`

test("one history step restores both compare panes and the offset", async ({ page }) => {
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000005",
    "X-Wikijump-Site-Slug": "scp-wiki"
  })
  await page.route("**/paired-page**", (route) =>
    route.fulfill({
      contentType: "text/html",
      body: new URL(route.request().url()).pathname
    })
  )
  await page.goto(
    `${origin}/translate/compare?source_slug=paired-page&target_slug=paired-page`
  )
  const panes = ["Original page", "Translated page"].map((title) =>
    page.frameLocator(`iframe[title="${title}"]`).locator("body")
  )
  async function check(offset: string) {
    await expect(page.getByLabel("Offset number")).toHaveValue(offset)
    for (const pane of panes) {
      await expect(pane).toHaveText(
        offset ? `/paired-page/offset/${offset}` : "/paired-page"
      )
    }
  }
  await check("")
  await expect(async () => {
    await page.getByRole("button", { name: "1", exact: true }).click()
    await expect(page.getByLabel("Offset number")).toHaveValue("1", { timeout: 500 })
  }).toPass({ timeout: 5000 })
  await check("1")
  await page.getByRole("button", { name: "Back", exact: true }).click()
  await check("")
  await page.getByRole("button", { name: "Forward", exact: true }).click()
  await check("1")
})
