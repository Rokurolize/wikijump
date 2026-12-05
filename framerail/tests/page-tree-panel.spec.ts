import { expect, test } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const APP_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`

test.describe("assembled page chrome", () => {
  test.beforeEach(async ({ page }) => {
    await page.setExtraHTTPHeaders(SITE_HEADERS)
  })

  test("the site root and /main share the default page document title", async ({
    page
  }) => {
    const root = await page.goto(`${APP_URL}/`, { waitUntil: "domcontentloaded" })
    expect(root?.status()).toBe(200)
    expect(await root?.text()).toContain("<title>Main | SCP Foundation</title>")
    await expect(page).toHaveTitle("Main | SCP Foundation")
    await expect(page.locator("#page-title")).toHaveText("Main")

    const slug = await page.goto(`${APP_URL}/main`, { waitUntil: "domcontentloaded" })
    expect(slug?.status()).toBe(200)
    expect(await slug?.text()).toContain("<title>Main | SCP Foundation</title>")
    await expect(page).toHaveTitle("Main | SCP Foundation")

    await page.goto(`${APP_URL}/scp-173`, { waitUntil: "domcontentloaded" })
    await expect(page).toHaveTitle("SCP-173 | SCP Foundation")
    await page.evaluate(() => {
      const link = document.createElement("a")
      link.id = "root-title-navigation-probe"
      link.href = "/"
      link.textContent = "Home"
      document.body.appendChild(link)
    })
    await page.locator("#root-title-navigation-probe").click()
    await expect(page).toHaveURL(`${APP_URL}/`)
    await expect(page).toHaveTitle("Main | SCP Foundation")
  })

  test("a Wikidot page with children does not render a page-children block", async ({
    page
  }) => {
    await page.goto(`${APP_URL}/scp-173-parent`, { waitUntil: "networkidle" })
    await expect(page.locator("#page-content")).toContainText("Parent")
    await expect(page.locator("#page-tree-panel")).toHaveCount(0)
    await expect(page.getByRole("heading", { name: "Page children" })).toHaveCount(0)
    await expect(page.locator("#children-page-button")).toHaveCount(0)
    await expect(page.locator("#parent-page-button")).toHaveCount(1)

    const requests = (await (
      await page.request.get(`${FIXTURE_URL}/last-page-read-requests`)
    ).json()) as { childGetAll: unknown[] }
    expect(requests.childGetAll).toHaveLength(0)
  })

  test("the default page does not render a page-children block at the site root", async ({
    page
  }) => {
    await page.goto(`${APP_URL}/`, { waitUntil: "networkidle" })
    await expect(page.locator("#page-title")).toHaveText("Main")
    await expect(page.locator("#page-tree-panel")).toHaveCount(0)
    await expect(page.getByRole("heading", { name: "Page children" })).toHaveCount(0)
    await expect(page.locator("#children-page-button")).toHaveCount(0)
    await expect(page.locator("#parent-page-button")).toHaveCount(1)

    const requests = (await (
      await page.request.get(`${FIXTURE_URL}/last-page-read-requests`)
    ).json()) as { childGetAll: unknown[] }
    expect(requests.childGetAll).toHaveLength(0)
  })
})
