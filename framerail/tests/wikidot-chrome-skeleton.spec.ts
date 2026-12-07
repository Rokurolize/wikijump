import { expect, test } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

// Mirrors the standing-browser page_chrome_skeleton contract: each link must
// exist exactly once with the child as a direct child of its parent.
const PAGE_CHROME_SKELETON_CHAIN =
  "body > #skrollr-body > #container-wrap-wrap > #container-wrap > #container > #header > #top-bar"

test("the Wikidot chrome mounts directly under the document body", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/wikidot-tabview")

  const skrollrBody = page.locator("#skrollr-body")
  await expect(skrollrBody).toHaveCount(1)
  await expect(page.locator("body > #skrollr-body")).toHaveCount(1)
  expect(
    await skrollrBody.evaluate((element) => element.parentElement === document.body)
  ).toBe(true)
  await expect(page.locator(PAGE_CHROME_SKELETON_CHAIN)).toHaveCount(1)
})
