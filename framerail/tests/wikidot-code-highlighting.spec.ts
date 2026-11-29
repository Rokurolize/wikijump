import { expect, test } from "./hermetic-playwright"

test("Wikidot code highlighting applies and restores token markup", async ({ page }) => {
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000005",
    "X-Wikijump-Site-Slug": "scp-wiki"
  })
  await page.goto("/wikidot-code-highlighting")

  const legacyBlock = page.locator('.code[data-wj-language="css"]')
  await expect(legacyBlock).toHaveCSS("background-color", "rgb(247, 247, 247)")
  await expect(legacyBlock).toHaveCSS("border-top-style", "dashed")
  await expect(legacyBlock.locator("wj-code-lines")).toHaveCount(0)
  await expect(legacyBlock.locator(".wj-code-link")).toHaveCount(0)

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
    "X-Wikijump-Site-Id": "6000006",
    "X-Wikijump-Site-Slug": "www"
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
  await expect(page.locator("wj-code.wj-language-wikidot .wj-code-link")).toHaveText(
    "/code/3"
  )
  await expect(page.locator("wj-code.wj-language-wikidot wj-code-lines")).toHaveText(
    "1\n2\n3"
  )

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

test("Wikijump code line numbers and snippet links sit in the native panel layout", async ({
  page
}) => {
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000006",
    "X-Wikijump-Site-Slug": "www"
  })
  await page.goto("/wikijump-code-highlighting")

  const first = page.locator("wj-code").first()
  await expect(first.locator("wj-code-lines")).toBeVisible()
  await expect(first.locator("wj-code-lines")).toHaveText("1\n2\n3")
  await expect(first.locator(".wj-code-link")).toBeVisible()
  await expect(first.locator(".wj-code-link")).toHaveText("/code/1")
  await expect(first.locator(".wj-code-link")).toHaveAttribute("href", "/code/1")

  const metrics = await first.evaluate((block) => {
    const panel = block.querySelector<HTMLElement>(".wj-code-panel")
    const pre = block.querySelector<HTMLElement>("pre")
    const lines = block.querySelector<HTMLElement>("wj-code-lines")
    const code = block.querySelector<HTMLElement>("pre > code")
    const link = block.querySelector<HTMLElement>(".wj-code-link")
    if (!panel || !pre || !lines || !code || !link) {
      throw new Error("Native code-block elements are unavailable")
    }
    const linesRect = lines.getBoundingClientRect()
    const codeRect = code.getBoundingClientRect()
    const linkRect = link.getBoundingClientRect()
    return {
      panelDisplay: getComputedStyle(panel).display,
      preDisplay: getComputedStyle(pre).display,
      linesDisplay: getComputedStyle(lines).display,
      linesTextAlign: getComputedStyle(lines).textAlign,
      linesUserSelect: getComputedStyle(lines).userSelect,
      linesBorderRightWidth: getComputedStyle(lines).borderRightWidth,
      linesLineHeight: getComputedStyle(lines).lineHeight,
      codeLineHeight: getComputedStyle(code).lineHeight,
      codeOverflowX: getComputedStyle(code).overflowX,
      linkColor: getComputedStyle(link).color,
      linkWidth: linkRect.width,
      lineTopDelta: Math.abs(linesRect.top - codeRect.top),
      linesBeforeCode: linesRect.right <= codeRect.left,
      linesWidth: linesRect.width
    }
  })

  expect(metrics.panelDisplay).toBe("flex")
  expect(metrics.preDisplay).toBe("flex")
  expect(metrics.linesDisplay).toBe("block")
  expect(metrics.linesTextAlign).toBe("right")
  expect(metrics.linesUserSelect).toBe("none")
  expect(Number.parseFloat(metrics.linesBorderRightWidth)).toBeGreaterThan(0)
  expect(metrics.linesLineHeight).toBe(metrics.codeLineHeight)
  expect(metrics.codeOverflowX).toBe("auto")
  expect(metrics.linkColor).toBe("rgb(0, 102, 204)")
  expect(metrics.linkWidth).toBeGreaterThan(0)
  expect(metrics.lineTopDelta).toBeLessThan(1)
  expect(metrics.linesBeforeCode).toBe(true)
  expect(metrics.linesWidth).toBeGreaterThan(0)

  const flagsOff = page.locator("wj-code.wj-language-rust")
  await expect(flagsOff).toHaveCount(1)
  await expect(flagsOff.locator("wj-code-lines")).toHaveCount(0)
  await expect(flagsOff.locator(".wj-code-link")).toHaveCount(0)
  await expect(flagsOff.locator("pre > code")).toHaveText("fn main() {}")

  const flagsOffMetrics = await flagsOff.evaluate((block) => {
    const pre = block.querySelector<HTMLElement>("pre")
    const code = block.querySelector<HTMLElement>("pre > code")
    if (!pre || !code) throw new Error("Flags-off code block is unavailable")
    const preRect = pre.getBoundingClientRect()
    const codeRect = code.getBoundingClientRect()
    return {
      prePaddingLeft: Number.parseFloat(getComputedStyle(pre).paddingLeft),
      codeInset: codeRect.left - preRect.left
    }
  })
  expect(
    Math.abs(flagsOffMetrics.codeInset - flagsOffMetrics.prePaddingLeft)
  ).toBeLessThan(1)
})
