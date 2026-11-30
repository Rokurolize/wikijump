import { expect, test } from "./hermetic-playwright"

const AUTHENTICATED_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki",
  cookie: "wikijump_token=fixture-session-token"
}

test("non-admin members are denied the panel and management actions", async ({
  page
}) => {
  const nonAdministratorHeaders = {
    ...AUTHENTICATED_HEADERS,
    cookie: "wikijump_token=fixture-authenticated-session-token"
  }
  await page.setExtraHTTPHeaders(nonAdministratorHeaders)
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(401)
  await expect(page.locator("#wikidot-member-management")).toHaveCount(0)

  const actionResponse = await page.request.post("/_admin?/memberRoles", {
    headers: nonAdministratorHeaders,
    form: {
      siteId: "6000005",
      userId: "6000008",
      roleIds: "701"
    }
  })
  expect(actionResponse.status()).toBe(403)

  const removalResponse = await page.request.post("/_admin?/memberRemove", {
    headers: nonAdministratorHeaders,
    form: {
      siteId: "6000005",
      userId: "6000008",
      reason: "Fixture denial"
    }
  })
  expect(removalResponse.status()).toBe(403)
})

test("admin member search finds members by display name substring and slug prefix", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(200)

  const panel = page.locator("#wikidot-member-management")
  await expect(panel).toBeVisible()
  await panel.getByLabel("Search members").fill("earch Targ")
  await panel.getByRole("button", { name: "Search" }).click()
  await page.waitForURL((url) => url.searchParams.get("membersSearch") === "earch Targ")

  const nameMatchRow = panel.locator('[data-member-user-id="6000009"]')
  await expect(nameMatchRow).toBeVisible()
  await expect(nameMatchRow).toContainText("Search Target")
  await expect(nameMatchRow).toContainText("Member")
  await expect(panel.locator('[data-member-user-id="6000008"]')).toHaveCount(0)
  await expect(panel.locator('[data-member-user-id="123"]')).toHaveCount(0)

  await panel.getByLabel("Search members").fill("search-tar")
  await panel.getByRole("button", { name: "Search" }).click()
  await page.waitForURL((url) => url.searchParams.get("membersSearch") === "search-tar")

  const slugMatchRow = panel.locator('[data-member-user-id="6000009"]')
  await expect(slugMatchRow).toBeVisible()
  await expect(slugMatchRow).toContainText("Search Target")
  await expect(slugMatchRow).toContainText("Member")
  await expect(panel.locator('[data-member-user-id="6000008"]')).toHaveCount(0)
})

test("admin member management changes roles and removes members persistently", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto("/_admin")
  expect(response?.status()).toBe(200)

  const panel = page.locator("#wikidot-member-management")
  await expect(panel).toBeVisible()
  const memberRow = panel.locator('[data-member-user-id="6000008"]')
  await expect(memberRow).toBeVisible()
  await expect(memberRow).toContainText("Fixture Member")
  await expect(memberRow).toContainText("Self-joined")
  await expect(memberRow).toContainText("Member")

  const staffCheckbox = memberRow.locator('input[name="roleIds"][value="703"]')
  await expect(staffCheckbox).toBeVisible()
  await expect(memberRow).toContainText("designation only")
  await staffCheckbox.check()
  const staffActionResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/memberRoles") &&
      response.request().method() === "POST"
  )
  await memberRow.getByRole("button", { name: "Save roles" }).click()
  expect((await staffActionResponse).status()).toBe(200)
  await page.goto("/_admin")

  const staffRow = panel.locator('[data-member-user-id="6000008"]')
  await expect(staffRow.locator(".member-current-roles")).toContainText("staff")
  await expect(staffRow.locator(".member-current-roles")).toContainText(
    "designation only"
  )
  await expect(staffRow.locator('input[name="roleIds"][value="703"]')).toBeChecked()
  await staffRow.locator('input[name="roleIds"][value="703"]').uncheck()
  const staffRemovalResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/memberRoles") &&
      response.request().method() === "POST"
  )
  await staffRow.getByRole("button", { name: "Save roles" }).click()
  expect((await staffRemovalResponse).status()).toBe(200)
  await page.goto("/_admin")

  const staffRemovedRow = panel.locator('[data-member-user-id="6000008"]')
  await expect(staffRemovedRow.locator(".member-current-roles")).not.toContainText(
    "staff"
  )
  await expect(
    staffRemovedRow.locator('input[name="roleIds"][value="703"]')
  ).not.toBeChecked()

  await staffRemovedRow.getByLabel("Moderator").check()
  await staffRemovedRow.getByLabel("Member").uncheck()
  const rolesActionResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/memberRoles") &&
      response.request().method() === "POST"
  )
  await memberRow.getByRole("button", { name: "Save roles" }).click()
  expect((await rolesActionResponse).status()).toBe(200)
  await page.waitForLoadState("networkidle")
  await page.goto("/_admin")

  const updatedRow = panel.locator('[data-member-user-id="6000008"]')
  await expect(updatedRow.locator(".member-current-roles")).toContainText("Moderator")
  await expect(updatedRow.locator(".member-current-roles")).not.toContainText("Member")
  await expect(updatedRow.getByLabel("Moderator")).toBeChecked()
  await expect(updatedRow.getByLabel("Member")).not.toBeChecked()

  await updatedRow.getByLabel("Removal reason").fill("Fixture cleanup")
  const removalActionResponse = page.waitForResponse(
    (response) =>
      response.url().includes("/_admin?/memberRemove") &&
      response.request().method() === "POST"
  )
  await updatedRow.getByRole("button", { name: "Remove member" }).click()
  expect((await removalActionResponse).status()).toBe(200)
  await page.waitForLoadState("networkidle")
  await page.goto("/_admin")
  await expect(panel.locator('[data-member-user-id="6000008"]')).toHaveCount(0)
  await expect(panel.locator('[data-member-user-id="123"]')).toBeVisible()
})
