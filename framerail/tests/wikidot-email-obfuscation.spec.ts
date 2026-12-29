import { expect, test } from "./hermetic-playwright"
import type { Page } from "@playwright/test"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

async function waitForShellDecoder(page: Page) {
  await expect(async () => {
    await page.locator("#skrollr-body").evaluate((shell) => {
      const probe = document.createElement("span")
      probe.className = "wiki-email"
      probe.dataset.testid = "decoder-probe"
      probe.textContent = "gro.elpmaxe|eborp#gro.elpmaxe|eborp"
      shell.querySelector('[data-testid="decoder-probe"]')?.remove()
      shell.append(probe)
    })
    await expect(page.getByTestId("decoder-probe").locator("a")).toHaveCount(1, {
      timeout: 500
    })
  }).toPass()
  await page.getByTestId("decoder-probe").evaluate((probe) => probe.remove())
}

test("the Wikidot shell restores hidden Wikidot email spans in the article DOM", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/wikidot-tabview", { waitUntil: "load" })

  await waitForShellDecoder(page)

  await page.locator("#page-content").evaluate((content) => {
    for (const [index, encoded] of [
      "vog.isfn|ofni#vog.isfn|ofni",
      "moc.elpmaxe|troppus#em liame"
    ].entries()) {
      const span = document.createElement("span")
      span.className = "wiki-email"
      span.dataset.testid = `email-${index}`
      span.textContent = encoded
      content.append(span)
    }

    const apostrophe = document.createElement("span")
    apostrophe.className = "wiki-email"
    apostrophe.dataset.testid = "email-apostrophe"
    apostrophe.innerHTML = "moc.elpmaxe|arah&#39;o#moc.elpmaxe|arah&#39;o"
    content.append(apostrophe, document.createTextNode("."))

    const malformed = document.createElement("span")
    malformed.className = "wiki-email"
    malformed.dataset.testid = "email-malformed"
    malformed.textContent = "not-an-encoded-address"
    content.append(malformed)
  })

  const plainEmail = page.locator('#page-content [data-testid="email-0"]')
  const labeledEmail = page.locator('#page-content [data-testid="email-1"]')
  const malformedEmail = page.locator('#page-content [data-testid="email-malformed"]')
  const apostropheEmail = page.locator('#page-content [data-testid="email-apostrophe"]')
  await expect(plainEmail).toBeVisible()
  await expect(plainEmail.getByRole("link")).toHaveAttribute(
    "href",
    "mailto:info@nfsi.gov"
  )
  await expect(plainEmail).toHaveText("info@nfsi.gov")
  await expect(labeledEmail.getByRole("link")).toHaveAttribute(
    "href",
    "mailto:support@example.com"
  )
  await expect(labeledEmail).toHaveText("email me")
  await expect(apostropheEmail).toBeVisible()
  await expect(apostropheEmail.getByRole("link")).toHaveAttribute(
    "href",
    "mailto:o'hara@example.com"
  )
  await expect(apostropheEmail).toHaveText("o'hara@example.com")
  await expect(page.locator("#page-content")).toContainText("o'hara@example.com.")
  await expect(malformedEmail).toBeHidden()
  await expect(malformedEmail.locator("a")).toHaveCount(0)
})

test("the Wikidot shell restores email spans in the side bar and top bar", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/wikidot-tabview", { waitUntil: "load" })

  await waitForShellDecoder(page)

  for (const selector of ["#side-bar", "#top-bar"]) {
    await page.locator(selector).evaluate((container) => {
      const span = document.createElement("span")
      span.className = "wiki-email"
      span.textContent = "gro.elpmaxe|redaer#gro.elpmaxe|redaer"
      container.append(span)
    })
    const email = page.locator(`${selector} .wiki-email`)
    await expect(email).toHaveCSS("visibility", "visible")
    await expect(email.locator("a")).toHaveAttribute("href", "mailto:reader@example.org")
    await expect(email).toHaveText("reader@example.org")
  }
})

test("a site _404 template shows its email address", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/site-404-template-probe", { waitUntil: "load" })

  const email = page.locator("#page-content .wiki-email")
  await expect(email).toBeVisible()
  await expect(email.getByRole("link", { name: "reader@example.org" })).toHaveAttribute(
    "href",
    "mailto:reader@example.org"
  )
})
