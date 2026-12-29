import { expect, test } from "./hermetic-playwright"
import type { Page } from "@playwright/test"

const headers = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

const printerFriendlyPath = "/printer--friendly//scp-173"

async function expectVisible(page: Page, selector: string, visible: boolean) {
  await expect
    .poll(() =>
      page.locator(selector).evaluate((element) => {
        const style = getComputedStyle(element)
        const rect = element.getBoundingClientRect()
        return style.display !== "none" && rect.height > 0
      })
    )
    .toBe(visible)
}

test("printer-friendly controls stay on screen and leave print output", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(headers)
  await page.goto(printerFriendlyPath, { waitUntil: "domcontentloaded" })
  await expect(page.locator("#print-options")).toBeAttached()

  const childKeys = (selector: string) =>
    page
      .locator(selector)
      .evaluate((element) =>
        [...element.children].map((child) => child.id || child.tagName.toLowerCase())
      )
  expect(await childKeys("#container")).toEqual([
    "print-options",
    "print-head",
    "content-wrap",
    "hr",
    "license-area"
  ])
  expect(await childKeys("#content-wrap")).toEqual(["main-content"])
  expect(await childKeys("#main-content")).toEqual([
    "action-area-top",
    "page-title",
    "page-content",
    "page-info",
    "action-area"
  ])
  await expect(page.locator("#action-area")).toHaveCSS("display", "none")
  await expect(page.locator("#license-area")).toHaveClass(/license-area/)
  await expect(page.locator("#side-bar")).toHaveCount(0)
  await expect(page.locator("#print-content")).toHaveCount(0)
  await expect(page.locator("#print-source-info")).toHaveCount(0)
  await expect(page.locator("#print-head")).toContainText(new URL(page.url()).origin)

  await page.emulateMedia({ media: "screen" })
  await expectVisible(page, "#print-options", true)
  await expect(page.getByRole("link", { name: "PRINT THE PAGE" })).toBeVisible()

  await page.emulateMedia({ media: "print" })
  await expectVisible(page, "#print-options", false)
  await expectVisible(page, "#container > hr", false)
  await expect(page.getByRole("link", { name: "PRINT THE PAGE" })).toBeHidden()
  await expect(page.getByRole("link", { name: "Close this window" })).toBeHidden()
  await expectVisible(page, "#print-head", true)
  await expect(page.locator("#page-title")).toBeVisible()
  await expectVisible(page, "#page-content", true)

  await page.emulateMedia({ media: "screen" })
  await expectVisible(page, "#print-options", true)
  await expect(page.getByRole("link", { name: "PRINT THE PAGE" })).toBeVisible()
})

test("font size chosen before printing keeps article formatting without controls", async ({
  page,
  browserName
}) => {
  // WebKit upgrades this http://localhost page's subresources to https
  // (Kit CSP upgrade-insecure-requests, no TLS in the dev server), so the
  // font-size handler is never attached there. Skip rather than set the
  // handler's style directly, which would pass without exercising it.
  test.skip(
    browserName === "webkit",
    "WebKit local http hydration does not attach the font-size handler; run on an https candidate"
  )
  await page.setExtraHTTPHeaders(headers)
  await page.goto(printerFriendlyPath, { waitUntil: "domcontentloaded" })
  const twelvePoint = page.getByRole("link", { name: "12pt", exact: true })
  await expect(async () => {
    await twelvePoint.click()
    await expect(page.locator("#page-content")).toHaveAttribute(
      "style",
      /font-size: 12pt/u
    )
  }).toPass()

  await page.emulateMedia({ media: "print" })
  await expectVisible(page, "#print-options", false)
  await expect(page.locator("#page-content")).toHaveAttribute("style", /font-size: 12pt/)
  await expect(page.locator("#page-title")).toBeVisible()
})

test("printer-friendly content decodes emails and converts dates", async ({
  page,
  browserName
}) => {
  test.skip(
    browserName === "webkit",
    "WebKit local http hydration does not attach the page handlers; run on an https candidate"
  )
  await page.setExtraHTTPHeaders(headers)
  await page.goto(printerFriendlyPath, { waitUntil: "load" })
  await expect(async () => {
    await page.locator("#page-content").evaluate((content) => {
      const email = document.createElement("span")
      email.className = "wiki-email"
      email.textContent = "gro.elpmaxe|redaer#gro.elpmaxe|redaer"
      const date = document.createElement("span")
      date.className = "odate time_1455223901 format_%25Y"
      date.textContent = "server"
      content.replaceChildren(email, date)
    })
    await expect(page.locator("#page-content .wiki-email a")).toHaveAttribute(
      "href",
      "mailto:reader@example.org",
      { timeout: 500 }
    )
    await expect(page.locator("#page-content .odate")).toHaveText("2016", {
      timeout: 500
    })
  }).toPass()
})
