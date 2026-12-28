import { expect, test } from "./hermetic-playwright"
import type { Page } from "./hermetic-playwright"

const EQUATION_SOURCE = String.raw`\begin{equation} x^2 + y^2 = z^2 \end{equation}`
const INLINE_SOURCE = String.raw`\alpha + \beta = \frac{1}{2}`
const EQUATION = "#page-content div.math-equation#equation-1"
const INLINE = "#page-content span.math-inline"

const isMathJaxUrl = (url: string) => new URL(url).pathname.includes("/mathjax/")

async function openPage(page: Page, slug: string) {
  await page.addInitScript(() => {
    const violations: string[] = []
    Object.assign(window, { cspViolations: violations })
    document.addEventListener("securitypolicyviolation", (event) =>
      violations.push(`${event.violatedDirective} ${event.blockedURI}`)
    )
  })
  await page.setExtraHTTPHeaders({
    "X-Wikijump-Site-Id": "6000005",
    "X-Wikijump-Site-Slug": "scp-wiki"
  })
  return page.goto(`/${slug}`, { waitUntil: "domcontentloaded" })
}

// MathJax points its `MathJax_Blank` fallback font at `about:blank`, which the
// policy reports as `font-src about`.
const mathJaxViolations = (page: Page) =>
  page.evaluate(() =>
    (window as unknown as { cspViolations: string[] }).cspViolations.filter(
      (violation) =>
        violation !== "font-src about" && /script-src|font-src/u.test(violation)
    )
  )

const selectAndCopy = async (page: Page, selector: string) => {
  await page.evaluate((selector) => {
    const element = document.querySelector(selector)
    if (!element) throw new Error(`missing ${selector}`)
    window.getSelection()?.selectAllChildren(element)
  }, selector)
  await page.keyboard.press("Control+C")
  return page.evaluate(() => navigator.clipboard.readText())
}

test("Wikidot math is typeset by self-hosted MathJax under the site CSP", async ({
  context,
  page
}) => {
  const mathJaxRequests: string[] = []
  const failures: string[] = []
  page.on("response", (response) => {
    if (!isMathJaxUrl(response.url())) return
    mathJaxRequests.push(response.url())
    if (!response.ok()) failures.push(response.url())
  })

  const navigation = await openPage(page, "wikidot-code-math")
  expect(navigation?.headers()["content-security-policy"]).toContain("default-src 'self'")

  const equation = page.locator(EQUATION)
  const inline = page.locator(INLINE)
  // A cold development server compiles the client before the math can load.
  await expect(equation.locator(".MathJax_Display .MathJax .math")).toBeVisible({
    timeout: 20_000
  })
  await expect(inline.locator(".MathJax .math")).toBeVisible()
  await expect(equation).toHaveCSS("display", "block")
  await expect(inline).toHaveCSS("display", "inline")
  await expect(equation.locator(".MathJax_Display")).toHaveCSS("margin-top", /^[1-9]/u)
  await expect(page.locator("#page-content .equation-number")).toHaveText("(1)")
  await expect(page.locator("#page-content .code pre > code")).toHaveText(
    'fn main() { println!("oracle"); }'
  )
  await expect(page.locator("#page-content .MathJax_Error, .merror")).toHaveCount(0)

  // A host with the MathJax fonts installed never requests the served ones.
  const fontStatus = await page.evaluate(async (scriptPath) => {
    const url = new URL("fonts/HTML-CSS/TeX/woff/MathJax_Main-Regular.woff", scriptPath)
    return (await new FontFace("math-probe", `url("${url.href}")`).load()).status
  }, mathJaxRequests[0])
  expect(fontStatus).toBe("loaded")
  const origin = new URL(page.url()).origin
  expect(mathJaxRequests.every((url) => new URL(url).origin === origin)).toBe(true)
  expect(failures).toEqual([])
  expect(await mathJaxViolations(page)).toEqual([])

  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin })
  expect(await selectAndCopy(page, EQUATION)).toBe(EQUATION_SOURCE)
  expect(await selectAndCopy(page, INLINE)).toBe(INLINE_SOURCE)
})

test("Wikidot math shows its source when MathJax cannot load", async ({ page }) => {
  await page.route(
    (url) => isMathJaxUrl(url.href),
    (route) => route.abort()
  )
  const failed = page.waitForEvent("requestfailed", (request) =>
    isMathJaxUrl(request.url())
  )
  await openPage(page, "wikidot-code-math")
  await failed

  await expect(page.locator(EQUATION)).toBeVisible()
  await expect(page.locator(EQUATION)).toHaveText(EQUATION_SOURCE)
  await expect(page.locator(INLINE)).toBeVisible()
  await expect(page.locator(INLINE)).toHaveText(`$${INLINE_SOURCE}$`)
})

test("MathJax loads only once math is inserted", async ({ page }) => {
  const scripts: string[] = []
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.endsWith("/MathJax.js")) {
      scripts.push(request.url())
    }
  })
  await openPage(page, "wikidot-code-highlighting")
  await page.waitForLoadState("networkidle")
  expect(scripts).toEqual([])

  const insert = (id: string) =>
    page.evaluate((id) => {
      const container = document.createElement("div")
      container.innerHTML = `<p><span class="math-inline" id="${id}">$x^2$</span></p>`
      document.querySelector("#page-content")?.append(container)
    }, id)
  await insert("late-math-1")
  await expect(page.locator("#late-math-1 .MathJax .math")).toBeVisible()
  await insert("late-math-2")
  await expect(page.locator("#late-math-2 .MathJax .math")).toBeVisible()
  expect(scripts).toHaveLength(1)
})
