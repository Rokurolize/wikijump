import type { BrowserContext } from "@playwright/test"

import {
  expect,
  installNativeEventListenerProbe,
  test,
  waitForNativeEventListener
} from "./hermetic-playwright"
import type { Page } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000006",
  "X-Wikijump-Site-Slug": "www"
}

const INLINE_SOURCE = String.raw`\frac{1}{2}`
const BLOCK_SOURCE = String.raw`\begin{aligned}
a &= b \\
c &= d
\end{aligned}`
const SECOND_BLOCK_SOURCE = "x^2 + y^2"

async function openMathPage(context: BrowserContext, page: Page) {
  await installNativeEventListenerProbe(page)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/wikijump-math-copy")
  await expect(page.locator(".wj-math-block")).toHaveCount(2)
  await waitForNativeEventListener(page, null, "copy")
  await context.grantPermissions(["clipboard-read", "clipboard-write"], {
    origin: new URL(page.url()).origin
  })
}

async function selectContents(page: Page, selector: string, index = 0): Promise<string> {
  return page.evaluate(
    ({ selector, index }) => {
      const element = document.querySelectorAll(selector)[index]
      if (!element) throw new Error(`missing fixture element: ${selector}[${index}]`)
      const range = document.createRange()
      range.selectNodeContents(element)
      const selection = window.getSelection()
      if (!selection) throw new Error("selection unavailable")
      selection.removeAllRanges()
      selection.addRange(range)
      return selection.toString()
    },
    { selector, index }
  )
}

async function copySelection(page: Page): Promise<string> {
  await page.keyboard.press("Control+C")
  return page.evaluate(() => navigator.clipboard.readText())
}

test("copying a whole math block writes its exact LaTeX source", async ({
  context,
  page
}) => {
  await openMathPage(context, page)

  await selectContents(page, ".wj-math-inline")
  expect(await copySelection(page)).toBe(INLINE_SOURCE)

  const blockText = await selectContents(page, ".wj-math-block")
  expect(blockText).not.toBe(BLOCK_SOURCE)
  expect(await copySelection(page)).toBe(BLOCK_SOURCE)

  await selectContents(page, ".wj-math-block", 1)
  expect(await copySelection(page)).toBe(SECOND_BLOCK_SOURCE)
})

test("copying prose outside math keeps the native selection text", async ({
  context,
  page
}) => {
  await openMathPage(context, page)

  const prose = page.locator("p", { hasText: "Between blocks." })
  await prose.evaluate((element) => {
    const range = document.createRange()
    range.selectNodeContents(element)
    const selection = window.getSelection()
    selection?.removeAllRanges()
    selection?.addRange(range)
  })

  expect(await copySelection(page)).toBe("Between blocks.")
})

test("copying a selection spanning math and prose keeps the native behavior", async ({
  context,
  page
}) => {
  await openMathPage(context, page)

  await page.evaluate(() => {
    const paragraph = document.querySelector("p")
    const math = paragraph?.querySelector(".wj-math-inline math")
    if (!paragraph || !math) throw new Error("missing inline math")
    const leading = paragraph.firstChild
    if (!leading) throw new Error("missing leading prose")
    const range = document.createRange()
    range.setStart(leading, 0)
    range.setEnd(math, 0)
    const selection = window.getSelection()
    if (!selection) throw new Error("selection unavailable")
    selection.removeAllRanges()
    selection.addRange(range)
  })

  const intoMath = await copySelection(page)
  expect(intoMath).toContain("Prose before")
  expect(intoMath).not.toBe(INLINE_SOURCE)

  await page.evaluate(() => {
    const paragraph = document.querySelector("p")
    const math = paragraph?.querySelector(".wj-math-inline math")
    const trailing = paragraph?.lastChild
    if (!paragraph || !math || !trailing) throw new Error("missing inline math")
    const range = document.createRange()
    range.setStart(math, 0)
    range.setEnd(trailing, trailing.textContent?.length ?? 0)
    const selection = window.getSelection()
    if (!selection) throw new Error("selection unavailable")
    selection.removeAllRanges()
    selection.addRange(range)
  })

  const outOfMath = await copySelection(page)
  expect(outOfMath).toContain("prose after")
  expect(outOfMath).not.toBe(INLINE_SOURCE)
})

test("copying a selection across two math blocks does not pick either source", async ({
  context,
  page
}) => {
  await openMathPage(context, page)

  await page.evaluate(() => {
    const blocks = document.querySelectorAll(".wj-math-block")
    const first = blocks[0]?.querySelector("wj-math-ml")
    const second = blocks[1]?.querySelector("wj-math-ml")
    if (!first || !second) throw new Error("missing math blocks")
    const range = document.createRange()
    range.setStartBefore(first)
    range.setEndAfter(second)
    const selection = window.getSelection()
    if (!selection) throw new Error("selection unavailable")
    selection.removeAllRanges()
    selection.addRange(range)
  })

  const clipboard = await copySelection(page)
  expect(clipboard).toContain("Between blocks.")
  expect(clipboard).not.toBe(BLOCK_SOURCE)
  expect(clipboard).not.toBe(SECOND_BLOCK_SOURCE)
})

test("dynamic article math is covered by the installed copy handler", async ({
  context,
  page
}) => {
  await openMathPage(context, page)

  const dynamicSource = String.raw`\int_0^1 x\,dx`
  await page.evaluate((source) => {
    const block = document.createElement("div")
    block.className = "wj-math wj-math-block"
    block.id = "dynamic-math-block"
    block.innerHTML = `<code class="wj-math-source wj-hidden" aria-hidden="true"></code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mi>x</mi></math></wj-math-ml>`
    block.querySelector(".wj-math-source")?.append(source)
    document.body.append(block)
  }, dynamicSource)

  await selectContents(page, "#dynamic-math-block")
  expect(await copySelection(page)).toBe(dynamicSource)
})
