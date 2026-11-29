import { expect, test } from "./hermetic-playwright"

test("Wikidot code highlighting applies and restores token markup", async ({ page }) => {
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000005",
    "X-Wikijump-Site-Slug": "scp-wiki"
  })
  await page.goto("/wikidot-code-highlighting")

  const code = page.locator('.code[data-wj-language="css"] pre > code')
  await expect(code).toHaveText("#header h2 span { color: red; }")
  await expect(code.locator("span.wj-code-token.wj-code-selector")).toHaveCount(1)
  await expect(code.locator("span.wj-code-token.wj-code-property")).toHaveCount(1)

  await code.evaluate((element) => {
    element.replaceChildren(document.createTextNode(element.textContent ?? ""))
  })

  await expect(code.locator("span.wj-code-token.wj-code-selector")).toHaveCount(1)
  await expect(code.locator("span.wj-code-token.wj-code-property")).toHaveCount(1)
  await expect(code).toHaveText("#header h2 span { color: red; }")
})

test("Wikijump code panels highlight wikitext aliases and copy raw source", async ({
  context,
  page
}) => {
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000005",
    "X-Wikijump-Site-Slug": "scp-wiki"
  })
  await page.goto("/wikijump-code-highlighting")
  await context.grantPermissions(["clipboard-read", "clipboard-write"], {
    origin: new URL(page.url()).origin
  })

  const wikitextCode = page.locator("wj-code.wj-language-wikidot pre > code")
  const expectedSource = '[[div class="panel"]]\n+ Heading **bold**\n[[/div]]'
  for (const language of ["wikitext", "wikijump", "wikidot"]) {
    const aliasedCode = page.locator(`wj-code.wj-language-${language} pre > code`)
    await expect(aliasedCode).toHaveText(expectedSource)
    await expect(
      aliasedCode.locator("span.wj-code-token.wj-code-block-name")
    ).toHaveCount(2)
    await expect(aliasedCode.locator("span.wj-code-token.wj-code-heading")).toHaveCount(1)
    await expect(
      aliasedCode.locator("span.wj-code-token.wj-code-formatting")
    ).toHaveCount(2)
  }

  const copy = page.locator("wj-code.wj-language-wikidot wj-code-copy")
  await expect(copy).toHaveAttribute("role", "button")
  await expect(copy).toHaveAttribute("tabindex", "0")
  await expect(copy.locator("svg.sprite-wj-clipboard")).toHaveCount(1)
  await expect(copy.locator("svg.sprite-wj-clipboard-success")).toHaveCount(1)
  await expect(
    page.locator("wj-code.wj-language-wikidot .wj-code-panel .wj-code-language")
  ).toHaveText("wikidot")

  await copy.click()
  await expect(copy).toHaveAttribute("data-copy-state", "copied")
  await expect(copy.locator(".wj-code-copy-status")).toHaveText("Copied")
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(expectedSource)
  await expect(wikitextCode).toHaveText(expectedSource)
  await expect(wikitextCode.locator("span.wj-code-token.wj-code-block-name")).toHaveCount(
    2
  )

  await copy.focus()
  await page.keyboard.press("Enter")
  await expect(copy).toHaveAttribute("data-copy-state", "copied")
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(expectedSource)

  const cssCode = page.locator("wj-code.wj-language-css pre > code")
  await expect(cssCode.locator("span.wj-code-token.wj-code-selector")).toHaveCount(1)
  await expect(cssCode.locator("span.wj-code-token.wj-code-property")).toHaveCount(1)
})
