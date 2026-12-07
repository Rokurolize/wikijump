import type { Page } from "@playwright/test"

import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const AUTHENTICATED_HEADERS = {
  ...SITE_HEADERS,
  cookie: "wikijump_token=fixture-session-token",
  origin: `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
}

const openVotePane = async (page: Page, slug: string, openSelector: string) => {
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto(`/${slug}`)
  expect(response?.status()).toBe(200)
  await waitForSvelteDelegatedHandler(page, openSelector)
  await page.locator(openSelector).click()
}

test("native vote pane marks the session user's stored vote on a real button", async ({
  page
}) => {
  await openVotePane(page, "vote-pane-wikijump-probe", ".button-vote")
  await expect(page.locator(".vote-panel")).toBeVisible()

  const pressed = page.locator(".vote-subbutton[aria-pressed='true']")
  await expect(pressed).toHaveCount(1)
  await expect(pressed).toHaveText("+1")
  await expect(page.locator(".vote-subbutton").first()).toHaveJSProperty(
    "tagName",
    "BUTTON"
  )
  await expect(page.locator(".vote-subbutton[aria-pressed='false']")).toHaveCount(1)
})

test("star vote pane keeps the cast vote when a stale current-vote read resolves", async ({
  page
}) => {
  let releaseStaleRead!: () => void
  const staleReadGate = new Promise<void>((resolve) => {
    releaseStaleRead = resolve
  })
  let markReadCaptured!: () => void
  const readCaptured = new Promise<void>((resolve) => {
    markReadCaptured = resolve
  })
  let markStaleReadDelivered!: () => void
  const staleReadDelivered = new Promise<void>((resolve) => {
    markStaleReadDelivered = resolve
  })

  await page.route(
    (url) =>
      url.pathname === "/page-workflow-star-probe" && url.search === "?/voteCurrent",
    async (route) => {
      const response = await route.fetch()
      const body = await response.text()
      markReadCaptured()
      await staleReadGate
      await route.fulfill({ body, response })
      markStaleReadDelivered()
    }
  )

  await openVotePane(page, "page-workflow-star-probe", "#pagerate-button")

  const stars = page.locator(".page-rate-widget-start")
  await expect(stars).toBeVisible()
  await expect(stars.locator("button")).toHaveCount(5)
  await expect(stars.locator("button[aria-pressed]")).toHaveCount(5)
  await expect(stars.locator("img[aria-pressed]")).toHaveCount(0)
  await expect(stars.locator("button").nth(2)).toHaveAttribute("title", "Good")
  await expect(stars.locator("button").nth(2)).toHaveAccessibleName("3")

  await readCaptured

  const castResponse = page.waitForResponse((response) =>
    response.url().includes("?/voteCast")
  )
  await stars.locator("button").nth(2).focus()
  await page.keyboard.press("Enter")
  expect((await castResponse).status()).toBe(200)
  await expect(stars.locator("button[title='Good']")).toHaveAttribute(
    "aria-pressed",
    "true"
  )

  releaseStaleRead()
  await staleReadDelivered
  await page.waitForTimeout(200)

  await expect(stars.locator("button[aria-pressed='true']")).toHaveCount(1)
  await expect(stars.locator("button[title='Good']")).toHaveAttribute(
    "aria-pressed",
    "true"
  )
  await expect(stars.locator("button[title='Fair']")).toHaveAttribute(
    "aria-pressed",
    "false"
  )
})
