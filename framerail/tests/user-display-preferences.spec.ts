import type { SsrModuleExport } from "./test-types.ts"
import { expect, test, waitForSvelteDelegatedHandler } from "./hermetic-playwright"

const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`
const APP_URL = `http://localhost:${process.env.PLAYWRIGHT_APP_PORT ?? "4173"}`
const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

const addSessionCookie = async (page: SsrModuleExport, value: string) => {
  await page.context().addCookies([
    {
      name: "wikijump_token",
      value,
      url: APP_URL
    }
  ])
}

const saveDisplaySettings = async (page: SsrModuleExport) => {
  const saveResponse = page.waitForResponse(
    (response: SsrModuleExport) =>
      new URL(response.url()).pathname === "/-/settings" &&
      response.request().method() === "POST"
  )
  await page.locator(".user-settings-actions .button-save").click()
  await saveResponse
}

const bodyColors = async (page: SsrModuleExport) =>
  page.locator("body").evaluate((body: HTMLElement) => {
    const style = getComputedStyle(body)
    return { backgroundColor: style.backgroundColor, color: style.color }
  })

const surfaceColors = async (page: SsrModuleExport) =>
  page
    .locator(".sigma-esque-container, #container-wrap")
    .first()
    .evaluate((element: HTMLElement) => {
      const style = getComputedStyle(element)
      return { backgroundColor: style.backgroundColor, color: style.color }
    })

test.afterEach(async ({ request }) => {
  await request.post(`${FIXTURE_URL}/reset-authenticated-profile`)
})

test("saved color and font preferences override system colors only for their account", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.emulateMedia({ colorScheme: "light" })
  await addSessionCookie(page, "fixture-authenticated-session-token")

  await page.goto("/-/settings")
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-color-scheme")).toHaveValue("system")
  await expect(page.locator("#user-font-preference")).toHaveValue("default")

  const invalidStatus = await page.evaluate(async () => {
    const body = new FormData()
    body.set("expectedUserRevision", "2")
    body.append("locales", "en")
    body.set("signature", "")
    body.set("colorScheme", "blue")
    body.set("fontPreference", "default")
    const response = await fetch("/-/settings?/display", { method: "POST", body })
    return response.status
  })
  expect(invalidStatus).toBe(400)

  await page.locator("#user-color-scheme").selectOption("dark")
  await page.locator("#user-font-preference").selectOption("open-dyslexic")
  await saveDisplaySettings(page)
  await page.reload()
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-color-scheme")).toHaveValue("dark")
  await expect(page.locator("#user-font-preference")).toHaveValue("open-dyslexic")

  await page.context().clearCookies()
  await page.goto("/-/login")
  await page.locator("#login-name-or-email").fill("fixture-member")
  await page.locator("#login-password").fill("fixture-member-password")
  await page.locator("#login button[type='submit']").click()
  await expect
    .poll(async () =>
      (await page.context().cookies()).some((cookie) => cookie.name === "wikijump_token")
    )
    .toBe(true)
  await page.goto("/-/settings")
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-color-scheme")).toHaveValue("dark")
  await expect(page.locator("#user-font-preference")).toHaveValue("open-dyslexic")

  await expect
    .poll(() => bodyColors(page))
    .toEqual({
      backgroundColor: "rgb(34, 34, 34)",
      color: "rgb(182, 194, 207)"
    })
  const fontFamily = await page
    .locator("#main-content, .page-content-container")
    .first()
    .evaluate((element: HTMLElement) => getComputedStyle(element).fontFamily)
  expect(fontFamily).toContain("OpenDyslexic")

  await page.emulateMedia({ colorScheme: "dark" })
  await page.locator("#user-color-scheme").selectOption("light")
  await saveDisplaySettings(page)
  await page.reload()
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect
    .poll(() => bodyColors(page))
    .toEqual({
      backgroundColor: "rgb(255, 255, 255)",
      color: "rgb(17, 17, 17)"
    })

  await page.locator("#user-color-scheme").selectOption("system")
  await saveDisplaySettings(page)
  await page.reload()
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect
    .poll(() => surfaceColors(page))
    .toEqual({
      backgroundColor: "rgb(34, 34, 34)",
      color: "rgb(182, 194, 207)"
    })

  await page.locator("#user-color-scheme").selectOption("dark")
  await saveDisplaySettings(page)
  await page.goto("/wikidot-tabview")
  await expect
    .poll(() => bodyColors(page))
    .toEqual({
      backgroundColor: "rgb(34, 34, 34)",
      color: "rgb(182, 194, 207)"
    })
  const articleFontFamily = await page
    .locator("#main-content")
    .evaluate((element: HTMLElement) => getComputedStyle(element).fontFamily)
  expect(articleFontFamily).toContain("OpenDyslexic")

  await page.emulateMedia({ colorScheme: "light" })
  await page.context().clearCookies()
  await page.goto("/wikidot-tabview")
  await expect
    .poll(() => bodyColors(page))
    .toEqual({
      backgroundColor: "rgb(255, 255, 255)",
      color: "rgb(51, 51, 51)"
    })

  await addSessionCookie(page, "fixture-other-session-token")
  await page.goto("/-/settings")
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-color-scheme")).toHaveValue("system")
  await expect(page.locator("#user-font-preference")).toHaveValue("default")
})

test("the chrome language widget moves the selected UI locale first", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await addSessionCookie(page, "fixture-authenticated-session-token")
  await page.goto("/wikidot-tabview")

  const localeSelect = page.locator("#chrome-locale-switcher-select")
  await expect(localeSelect).toHaveValue("en")
  const switchResponse = page.waitForResponse(
    (response: SsrModuleExport) =>
      new URL(response.url()).pathname === "/-/settings" &&
      response.request().method() === "POST"
  )
  await localeSelect.selectOption("ja")
  await page.locator(".chrome-locale-switcher button").click()
  await switchResponse
  await page.waitForLoadState("domcontentloaded")

  await expect(page).toHaveURL(/\/wikidot-tabview$/)
  await expect(localeSelect).toHaveValue("ja")
  await expect(page.locator(".chrome-locale-switcher button")).toHaveText(
    "言語を切り替える"
  )

  await page.goto("/-/settings")
  await waitForSvelteDelegatedHandler(page, "#user-display-locales button")
  await expect(page.locator("#user-display-locales li span").first()).toContainText(
    "日本語"
  )
})
