import { expect, test } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const PAGE = "scp-173"
const RENDERED_TEXT = "SCP-173"
const CONTENT_TOKEN = "[[content]]"

async function openPage(page: import("@playwright/test").Page, path: string) {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto(path)
  await expect(page.locator("#page-content")).toBeVisible()
}

async function expectNoRenderContent(page: import("@playwright/test").Page) {
  const content = page.locator("#page-content")
  await expect(content).toHaveText(CONTENT_TOKEN)
  expect(await content.evaluate((node) => node.textContent)).toBe(CONTENT_TOKEN)
  await expect(content.locator("*")).toHaveCount(0)
  await expect(page.locator("#page-title")).toHaveText("SCP-173")
  await expect(page.locator("#page-options-bottom")).toBeVisible()
  await expect(page.locator("#edit-button")).toBeVisible()
}

async function expectRenderedContent(page: import("@playwright/test").Page) {
  const content = page.locator("#page-content")
  await expect(content).toContainText(RENDERED_TEXT)
  await expect(content.locator("textarea.page-source")).toHaveCount(0)
  await expect(content.locator("strong")).toHaveText("Item #:")
}

test("path no-render suffix suppresses the article body", async ({ page }) => {
  await openPage(page, `/${PAGE}/norender/true`)
  await expectNoRenderContent(page)
})

test("query no-render selector matches the path form", async ({ page }) => {
  await openPage(page, `/${PAGE}/norender/true`)
  const pathText = await page.locator("#page-content").innerText()

  await openPage(page, `/${PAGE}?norender=true`)
  await expectNoRenderContent(page)
  await expect(page.locator("#page-content")).toHaveText(pathText)
})

test("query selector accepts the observed activating values", async ({ page }) => {
  for (const value of ["t", "1", "false"]) {
    await openPage(page, `/${PAGE}?norender=${value}`)
    await expectNoRenderContent(page)
  }
})

test("zero, empty, and bare query selectors keep the rendered article", async ({
  page
}) => {
  for (const suffix of ["?norender=0", "?norender=", "?norender", "?norender=yes"]) {
    await openPage(page, `/${PAGE}${suffix}`)
    await expectRenderedContent(page)
  }
})

test("removing the selector restores the rendered article", async ({ page }) => {
  await openPage(page, `/${PAGE}?norender=true`)
  await expectNoRenderContent(page)

  await openPage(page, `/${PAGE}`)
  await expectRenderedContent(page)
})
