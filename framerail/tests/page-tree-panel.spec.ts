import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const EVIDENCE_DIR = process.env.PAGETREE_EVIDENCE_DIR

const capture = async (page: import("@playwright/test").Page, name: string) => {
  if (EVIDENCE_DIR) {
    await page.screenshot({ path: `${EVIDENCE_DIR}/${name}.png`, fullPage: true })
  }
}

const childSlugs = (page: import("@playwright/test").Page) =>
  page.locator("#page-tree-panel .page-child a")

test.describe("always-visible page tree panel", () => {
  test.beforeEach(async ({ page }) => {
    await page.setExtraHTTPHeaders(SITE_HEADERS)
  })

  test("a page with children lists them in the children surface order", async ({
    page
  }) => {
    await page.goto("/scp-173-parent", { waitUntil: "domcontentloaded" })

    const panel = page.locator("#page-tree-panel")
    await expect(panel).toBeVisible()
    await expect(panel.getByRole("heading", { name: "Page children" })).toBeVisible()
    await expect(childSlugs(page)).toHaveText([
      "SCP-173",
      "Ambiguous Parent Child",
      "Public Tree Child",
      "Fragment Tree Child"
    ])
    await expect(childSlugs(page).nth(0)).toHaveAttribute("href", "/scp-173")
    await expect(childSlugs(page).nth(3)).toHaveAttribute(
      "href",
      "/fragment:page-tree-child"
    )
    await expect(page.locator("body")).not.toContainText("Internal Error")
    await capture(page, "panel-with-children")

    const requests = (await (
      await page.request.get(`${FIXTURE_URL}/last-page-read-requests`)
    ).json()) as { childGetAll: { params: Record<string, unknown> }[] }
    expect(requests.childGetAll).toHaveLength(1)
    expect(requests.childGetAll[0].params).toEqual({
      page: 3000172,
      site_id: 6000005
    })
  })

  test("unviewable children are omitted without a count or placeholder", async ({
    page
  }) => {
    await page.goto("/scp-173-parent", { waitUntil: "domcontentloaded" })
    await expect(childSlugs(page)).toHaveText([
      "SCP-173",
      "Ambiguous Parent Child",
      "Public Tree Child",
      "Fragment Tree Child"
    ])
    await expect(page.locator("#page-tree-panel")).not.toContainText("Private Tree Child")
    await expect(page.locator("#page-tree-panel")).not.toContainText("hidden")
    await capture(page, "panel-permission-filtered")
  })

  test("a page with only unviewable children renders no panel", async ({ page }) => {
    await page.goto("/private-page", { waitUntil: "domcontentloaded" })
    await expect(page.locator("#page-tree-panel")).toHaveCount(0)
    await capture(page, "panel-absent")
  })

  test("a childless page renders no panel or empty-state message", async ({ page }) => {
    await page.goto("/scp-173", { waitUntil: "domcontentloaded" })
    await expect(page.locator("#page-content")).toBeVisible()
    await expect(page.locator("#page-tree-panel")).toHaveCount(0)
    await expect(page.getByText("No children for this page.")).toHaveCount(0)
    await capture(page, "panel-childless")
  })

  test("adding and removing a child updates the panel on the parent page", async ({
    page,
    request
  }) => {
    await page.setExtraHTTPHeaders({
      ...SITE_HEADERS,
      Cookie: "wikijump_token=fixture-session-token"
    })
    await request.post(`${FIXTURE_URL}/reset-fixture-page?slug=page-tree-public-child`)

    const setParent = async (parents: string) => {
      await page.goto("/page-tree-public-child", { waitUntil: "domcontentloaded" })
      await waitForSvelteDelegatedHandler(page, "#more-options-button")
      await page.locator("#more-options-button").click()
      await waitForSvelteDelegatedHandler(page, "#parent-page-button")
      await page.locator("#parent-page-button").click()
      const input = page.locator("#page-parent input[type=text]")
      await expect(input).toBeVisible()
      await expect(page.locator("#page-parent [type=submit]")).toBeEnabled()
      await input.fill(parents)
      await page.locator("#page-parent [type=submit]").click()
      await expect(page.locator("#page-parent")).toHaveCount(0)
    }

    await setParent("scp-173")
    await page.goto("/scp-173", { waitUntil: "domcontentloaded" })
    await expect(childSlugs(page)).toHaveText(["Public Tree Child"])
    await capture(page, "panel-after-add")

    await setParent("")
    await page.goto("/scp-173", { waitUntil: "domcontentloaded" })
    await expect(page.locator("#page-tree-panel")).toHaveCount(0)
    await capture(page, "panel-after-remove")

    await request.post(`${FIXTURE_URL}/reset-fixture-page?slug=page-tree-public-child`)
  })
})
