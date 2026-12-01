import type { Route } from "@playwright/test"

import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const AUTHENTICATED_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki",
  cookie: "wikijump_token=fixture-session-token",
  origin: `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
}

const devalue = (value: unknown): string => {
  const flat: unknown[] = []
  const add = (item: unknown): number => {
    const index = flat.length
    flat.push(null)
    if (Array.isArray(item)) {
      flat[index] = item.map(add)
    } else if (item !== null && typeof item === "object") {
      const encoded: Record<string, number> = {}
      for (const [key, child] of Object.entries(item)) encoded[key] = add(child)
      flat[index] = encoded
    } else {
      flat[index] = item
    }
    return index
  }
  add(value)
  return JSON.stringify(flat)
}

const successBody = (value: unknown) =>
  JSON.stringify({ type: "success", status: 200, data: devalue(value) })

const openLockPane = async (page: import("@playwright/test").Page) => {
  await page.goto("/wikidot-login-probe", { waitUntil: "domcontentloaded" })
  await waitForSvelteDelegatedHandler(page, "#more-options-button")
  await page.locator("#more-options-button").click()
  await waitForSvelteDelegatedHandler(page, "#page-block-button")
  await page.locator("#page-block-button").click()
  await expect(page.locator("#page-lock")).toBeVisible()
}

test.describe("LockPane whitelist editing", () => {
  test("edits the whitelist and reloads it from the server", async ({ page }) => {
    let whitelist: number[] = []
    const getRequests: Route[] = []
    const setRequests: Route[] = []

    await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
    await page.route(
      (url) => url.search === "?/editPermission",
      async (route) =>
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: successBody({ res: { can_edit: true } })
        })
    )
    await page.route(
      (url) => url.search === "?/lockHistory",
      async (route) =>
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: successBody({ res: [] })
        })
    )
    await page.route(
      (url) => url.search === "?/lockWhitelistGet",
      async (route) => {
        getRequests.push(route)
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: successBody({ res: whitelist })
        })
      }
    )
    await page.route(
      (url) => url.search === "?/lockReleaseGet",
      async (route) =>
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: successBody({ res: [] })
        })
    )
    await page.route(
      (url) => url.search === "?/lockWhitelistSet",
      async (route) => {
        setRequests.push(route)
        const body = JSON.parse(route.request().postData() ?? "{}") as {
          userIds: number[]
        }
        whitelist = [...new Set(body.userIds)].sort((a, b) => a - b)
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: successBody({ res: whitelist })
        })
      }
    )

    await openLockPane(page)
    const pane = page.locator("[data-page-lock-whitelist]")
    await expect(pane).toBeVisible()
    await expect(pane.locator("[data-whitelist-user]")).toHaveCount(0)

    await pane.locator("[data-whitelist-user-input]").fill("4242")
    await waitForSvelteDelegatedHandler(page, "[data-whitelist-add]")
    await pane.locator("[data-whitelist-add]").click()
    await expect(pane.locator("[data-whitelist-user]")).toHaveCount(1)
    await expect(pane.locator("[data-whitelist-user]")).toContainText("4242")
    expect(setRequests).toHaveLength(1)

    await page.reload({ waitUntil: "domcontentloaded" })
    await openLockPane(page)
    await expect(pane.locator("[data-whitelist-user]")).toContainText("4242")
    expect(getRequests.length).toBeGreaterThan(1)

    await waitForSvelteDelegatedHandler(page, "[data-whitelist-remove]")
    await pane.locator("[data-whitelist-remove]").click()
    await expect(pane.locator("[data-whitelist-user]")).toHaveCount(0)
    expect(setRequests).toHaveLength(2)

    await page.reload({ waitUntil: "domcontentloaded" })
    await openLockPane(page)
    await expect(pane.locator("[data-whitelist-user]")).toHaveCount(0)
  })
})
