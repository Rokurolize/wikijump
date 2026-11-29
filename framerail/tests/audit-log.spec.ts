import { expect, test } from "./hermetic-playwright"

const AUTHENTICATED_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki",
  cookie: "wikijump_token=fixture-session-token"
}

test("non-admin users cannot read audit data or mutate monitors", async ({ page }) => {
  const nonAdministratorHeaders = {
    ...AUTHENTICATED_HEADERS,
    cookie: "wikijump_token=fixture-authenticated-session-token"
  }
  await page.setExtraHTTPHeaders(nonAdministratorHeaders)
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(401)
  await expect(page.locator("#audit-log-settings")).toHaveCount(0)

  const actionResponse = await page.request.post("/_admin?/auditMonitorCreate", {
    headers: nonAdministratorHeaders,
    form: {
      siteId: "6000005",
      name: "Denied monitor",
      eventType: "page.edit"
    }
  })
  expect(actionResponse.status()).toBe(403)
})

test("site admin audit panel filters events and saves and deletes monitors", async ({
  page
}, testInfo) => {
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(200)

  const panel = page.locator("#audit-log-settings")
  await expect(panel).toBeVisible()
  await expect(panel.locator('[data-audit-event-id="902"]')).toContainText(
    "filter.violation"
  )
  await expect(panel.locator('[data-audit-event-id="902"]')).toContainText("Redacted")
  await expect(panel.getByText("IP address")).toHaveCount(0)
  await expect(panel.locator("tbody tr")).toHaveCount(3)

  await panel.locator("#audit-event-type").fill("page.edit")
  await panel.getByRole("button", { name: "Apply filter" }).click()
  await expect(page).toHaveURL(/auditEventType=page\.edit/)
  await expect(panel.locator("tbody tr")).toHaveCount(2)
  await expect(panel.locator("tbody")).not.toContainText("filter.violation")

  await panel.locator("#audit-monitor-name").fill("Page edit monitor")
  await panel.locator("#audit-monitor-event-type").fill("page.edit")
  const createResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/auditMonitorCreate") &&
      response.request().method() === "POST"
  )
  await panel.getByRole("button", { name: "Save monitor" }).click()
  expect((await createResponse).status()).toBe(200)
  await page.goto("/_admin")

  const monitor = panel.locator('[data-audit-monitor-id="801"]')
  await expect(monitor).toBeVisible()
  await expect(monitor).toContainText("Page edit monitor")
  await page.screenshot({
    path: testInfo.outputPath("audit-panel-monitor.png"),
    fullPage: true
  })

  const deleteResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/auditMonitorDelete") &&
      response.request().method() === "POST"
  )
  await monitor.getByRole("button", { name: "Delete" }).click()
  expect((await deleteResponse).status()).toBe(200)
  await page.goto("/_admin")
  await expect(panel.locator('[data-audit-monitor-id="801"]')).toHaveCount(0)
})

test("platform staff audit projection includes IP addresses", async ({
  page
}, testInfo) => {
  await page.setExtraHTTPHeaders({
    ...AUTHENTICATED_HEADERS,
    cookie: "wikijump_token=fixture-platform-session-token"
  })
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(200)

  const panel = page.locator("#audit-log-settings")
  await expect(panel).toBeVisible()
  await expect(panel.getByText("IP address")).toBeVisible()
  for (const eventId of [900, 901, 902]) {
    await expect(panel.locator(`tr[data-audit-event-id="${eventId}"]`)).toContainText(
      "192.0.2.123"
    )
  }
  await page.screenshot({
    path: testInfo.outputPath("audit-panel-platform.png"),
    fullPage: true
  })
})
