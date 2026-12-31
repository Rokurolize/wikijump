import manifestJson from "./fixtures/wikidot-well-formed/manifest.json" with { type: "json" }
import {
  extractWellFormedCaseMap,
  type WellFormedManifest
} from "./fixtures/wikidot-well-formed/normalize.ts"
import { EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH } from "../src/lib/wikidot/wikidot-iframe-autoresize.ts"
import { expect, test, type Page, type Route } from "./hermetic-playwright"

const WIKIDOT_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

const WIKIJUMP_HEADERS = {
  "X-Wikijump-Site-Id": "6000006",
  "X-Wikijump-Site-Slug": "www"
}

const SVG_FIXTURE =
  '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40"><rect width="60" height="40" fill="#224466"/></svg>'

const cases = extractWellFormedCaseMap(manifestJson as WellFormedManifest)

function fixtureHtml(id: string): string {
  const entry = cases.get(id)
  if (!entry) throw new Error(`Missing well-formed fixture case: ${id}`)
  return entry.reference_html
}

async function waitForPageReady(page: Page, path: string, readySelector?: string) {
  await page.setExtraHTTPHeaders(WIKIDOT_HEADERS)
  await page.goto(path, { waitUntil: "load" })
  await page.waitForLoadState("networkidle")
  if (readySelector) {
    await expect(page.locator(readySelector)).toHaveCount(0)
  }
}

async function installGalleryImageFixtures(page: Page) {
  await page.route("**/*gallery-*.webp", async (route: Route) => {
    await route.fulfill({ status: 200, contentType: "image/svg+xml", body: SVG_FIXTURE })
  })
  await page.route("**/wf-*.webp", async (route: Route) => {
    await route.fulfill({ status: 200, contentType: "image/svg+xml", body: SVG_FIXTURE })
  })
}

async function expectCentered(page: Page, selector: string) {
  await expect
    .poll(() =>
      page.locator(selector).evaluate((element) => {
        const rect = element.getBoundingClientRect()
        return Math.abs(rect.top + rect.height / 2 - window.innerHeight / 2)
      })
    )
    .toBeLessThan(20)
}

test("collapsible-nested-independent keeps outer, inner, and sibling state isolated", async ({
  page
}) => {
  await waitForPageReady(page, "/wikidot-collapsible")
  const html = fixtureHtml("collapsible-nested-independent")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = markup
  }, html)

  const outer = page.locator("#wf-outer-collapsible")
  const outerFolded = outer.locator(":scope > .collapsible-block-folded")
  const outerUnfolded = outer.locator(":scope > .collapsible-block-unfolded")
  const inner = page.locator("#wf-inner-collapsible")
  const innerFolded = inner.locator(":scope > .collapsible-block-folded")
  const innerUnfolded = inner.locator(":scope > .collapsible-block-unfolded")
  const sibling = page.locator("#wf-sibling-collapsible")
  const siblingUnfolded = sibling.locator(":scope > .collapsible-block-unfolded")

  await expect(outerFolded).toBeVisible()
  await expect(outerUnfolded).toBeHidden()
  await expect(siblingUnfolded).toBeHidden()

  await outerFolded.locator("a.collapsible-block-link").click()
  await expect(outerUnfolded).toBeVisible()
  await expect(innerFolded).toBeVisible()
  await expect(innerUnfolded).toBeHidden()
  await expect(siblingUnfolded).toBeHidden()

  await innerFolded.locator("a.collapsible-block-link").click()
  await expect(outerUnfolded).toBeVisible()
  await expect(innerUnfolded).toBeVisible()
  await expect(siblingUnfolded).toBeHidden()

  await innerUnfolded
    .locator(":scope > .collapsible-block-unfolded-link > a.collapsible-block-link")
    .click()
  await expect(innerFolded).toBeVisible()
  await expect(innerUnfolded).toBeHidden()
  await expect(outerUnfolded).toBeVisible()

  await outerUnfolded
    .locator(":scope > .collapsible-block-unfolded-link > a.collapsible-block-link")
    .click()
  await expect(outerFolded).toBeVisible()
  await expect(outerUnfolded).toBeHidden()
  await expect(siblingUnfolded).toBeHidden()

  await outerFolded.locator("a.collapsible-block-link").click()
  await expect(outerUnfolded).toBeVisible()
  await expect(innerFolded).toBeVisible()
  await expect(innerUnfolded).toBeHidden()
})

test("collapsible-bulk-and-accordion scopes bulk controls and toggles accordion keyboard state", async ({
  page
}) => {
  await waitForPageReady(page, "/wikidot-collapsible")
  const html = fixtureHtml("collapsible-bulk-and-accordion")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = markup
    const siblingPost = document.createElement("div")
    siblingPost.className = "forum-post-body"
    siblingPost.innerHTML =
      '<div id="wf-external-forum-collapsible" class="collapsible-block"><div class="collapsible-block-folded"><a class="collapsible-block-link" href="javascript:;">+ External</a></div><div class="collapsible-block-unfolded" style="display:none"><div class="collapsible-block-content"><p>External post</p></div></div></div>'
    content.parentElement?.append(siblingPost)
  }, html)

  const bulkAUnfolded = page.locator("#wf-bulk-a > .collapsible-block-unfolded")
  const bulkDetails = page.locator("#wf-bulk-details")
  const externalUnfolded = page.locator(
    "#wf-external-forum-collapsible > .collapsible-block-unfolded"
  )
  const expandButton = page.locator('button[data-wj-collapse-action="expand"]')
  const collapseButton = page.locator('button[data-wj-collapse-action="collapse"]')
  const toggleButton = page.locator('button[data-wj-collapse-action="toggle"]')

  await expandButton.click()
  await expect(bulkAUnfolded).toBeVisible()
  await expect(bulkDetails).toHaveAttribute("open", "")
  await expect(externalUnfolded).toBeHidden()

  await collapseButton.click()
  await expect(bulkAUnfolded).toBeHidden()
  await expect(bulkDetails).not.toHaveAttribute("open", "")
  await expect(externalUnfolded).toBeHidden()

  await expect(toggleButton).toHaveText("Show all")
  await toggleButton.click()
  await expect(bulkAUnfolded).toBeVisible()
  await expect(bulkDetails).toHaveAttribute("open", "")
  await expect(toggleButton).toHaveText("Hide all")
  await toggleButton.click()
  await expect(bulkAUnfolded).toBeHidden()
  await expect(toggleButton).toHaveText("Show all")

  const accordionToggle = page.locator("#wf-accordion-toggle")
  const accordionPanel = page.locator("#wf-accordion-panel")
  await expect(accordionToggle).toHaveAttribute("aria-expanded", "false")
  await expect(accordionPanel).not.toHaveClass(/\bin\b/u)

  await accordionToggle.click()
  await expect(accordionToggle).toHaveAttribute("aria-expanded", "true")
  await expect(accordionPanel).toHaveClass(/\bin\b/u)

  await accordionToggle.focus()
  await accordionToggle.press("Enter")
  await expect(accordionToggle).toHaveAttribute("aria-expanded", "false")
  await expect(accordionPanel).not.toHaveClass(/\bin\b/u)

  await accordionToggle.press("Space")
  await expect(accordionToggle).toHaveAttribute("aria-expanded", "true")
  await expect(accordionPanel).toHaveClass(/\bin\b/u)
})

test("tabview-nested-and-multi preserves nested, peer, and collapsible-wrapped tab state", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(WIKIDOT_HEADERS)
  await page.goto("/wikidot-tabview", { waitUntil: "load" })
  await expect(page.locator("#page-content > .yui-navset")).toHaveClass(/yui-navset-top/)
  const html = fixtureHtml("tabview-nested-and-multi")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = `${markup}<div id="wf-tab-collapsible" class="collapsible-block"><div class="collapsible-block-folded"><a class="collapsible-block-link" href="javascript:;">+ Tab host</a></div><div class="collapsible-block-unfolded" style="display:none"><div class="collapsible-block-content"><div id="wiki-tabview-44444444444444444444444444444444" class="yui-navset"><ul class="yui-nav"><li class="selected"><a href="javascript:;"><em>Hidden 1</em></a></li><li><a href="javascript:;"><em>Hidden 2</em></a></li></ul><div class="yui-content"><div style="display:block"><p>Hidden panel 1</p></div><div style="display:none"><p>Hidden panel 2</p></div></div></div></div></div></div>`
  }, html)

  const outer = page.locator("#wiki-tabview-11111111111111111111111111111111")
  const inner = page.locator("#wiki-tabview-22222222222222222222222222222222")
  const peer = page.locator("#wiki-tabview-33333333333333333333333333333333")
  const hosted = page.locator("#wiki-tabview-44444444444444444444444444444444")

  await expect(outer).toHaveClass(/yui-navset-top/u)
  await expect(inner).toHaveClass(/yui-navset-top/u)
  await expect(peer).toHaveClass(/yui-navset-top/u)

  await inner.locator(":scope > .yui-nav > li").nth(1).locator("a").click()
  await expect(inner.locator("#wf-inner-1")).toBeVisible()
  await expect(inner.locator("#wf-inner-0")).toBeHidden()
  await expect(outer.locator(":scope > .yui-nav > li").nth(0)).toHaveClass(/selected/u)
  await expect(peer.locator(":scope > .yui-nav > li").nth(0)).toHaveClass(/selected/u)

  await outer.locator(":scope > .yui-nav > li").nth(2).locator("a").click()
  await expect(outer.locator("#wf-outer-2")).toBeVisible()
  await expect(outer.locator("#wf-outer-0")).toBeHidden()
  await expect(outer.locator("#wf-outer-1")).toBeHidden()
  await expect(outer.locator(":scope > .yui-nav > li[title='active']")).toHaveCount(1)

  await outer.locator(":scope > .yui-nav > li").nth(0).locator("a").click()
  await expect(outer.locator("#wf-outer-0")).toBeVisible()
  await expect(inner.locator("#wf-inner-1")).toBeVisible()
  await expect(inner.locator("#wf-inner-0")).toBeHidden()

  await peer.locator(":scope > .yui-nav > li").nth(1).locator("a").click()
  await expect(peer.locator("#wf-peer-1")).toBeVisible()
  await expect(outer.locator("#wf-outer-0")).toBeVisible()
  await expect(inner.locator("#wf-inner-1")).toBeVisible()

  await page.locator("#wf-tab-collapsible > .collapsible-block-folded a").click()
  await expect(hosted).toHaveClass(/yui-navset-top/u)
  await hosted.locator(":scope > .yui-nav > li").nth(1).locator("a").click()
  await expect(hosted.locator(":scope > .yui-content > div").nth(1)).toBeVisible()
  await expect(hosted.locator(":scope > .yui-content > div").nth(0)).toBeHidden()
})

test("gallery-multi-caption-isolation verifies captions, alt text, button/key nav, backdrop close, and gallery isolation", async ({
  page
}) => {
  await installGalleryImageFixtures(page)
  await waitForPageReady(page, "/gallery-lightbox")
  const html = fixtureHtml("gallery-multi-caption-isolation")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = markup
  }, html)

  await page.locator("#wf-gal-1").click()
  await expect(page.locator("#lightbox-image")).toBeVisible()
  await expect(page.locator("#lightbox-image")).toHaveAttribute("alt", "Alt one")
  await expect(page.locator("#lightbox-image-details-caption")).toHaveText("Caption One")
  await expect(page.locator("#lightbox-image-details-currentNumber")).toHaveText(
    "image 1 of 3"
  )
  await expect(page.locator("#lightbox-nav-btnPrev")).toBeHidden()
  await expect(page.locator("#lightbox-nav-btnNext")).toBeVisible()

  await page.locator("#lightbox-nav-btnNext").click()
  await expect(page.locator("#lightbox-image")).toHaveAttribute("alt", "Alt two")
  await expect(page.locator("#lightbox-image-details-caption")).toHaveText("Caption Two")
  await expect(page.locator("#lightbox-image-details-currentNumber")).toHaveText(
    "image 2 of 3"
  )
  await expect(page.locator("#lightbox-nav-btnPrev")).toBeVisible()
  await expect(page.locator("#lightbox-nav-btnNext")).toBeVisible()

  await page.keyboard.press("n")
  await expect(page.locator("#lightbox-image")).toHaveAttribute("alt", "Alt three")
  await expect(page.locator("#lightbox-image-details-caption")).toHaveText(
    "Caption Three"
  )
  await expect(page.locator("#lightbox-image-details-currentNumber")).toHaveText(
    "image 3 of 3"
  )
  await expect(page.locator("#lightbox-nav-btnPrev")).toBeVisible()
  await expect(page.locator("#lightbox-nav-btnNext")).toBeHidden()

  await page.locator("#lightbox-nav-btnPrev").click()
  await expect(page.locator("#lightbox-image-details-caption")).toHaveText("Caption Two")

  await page.locator("#lightbox-secNav-btnClose").click()
  await expect(page.locator("#jquery-lightbox")).toHaveCount(0)
  await expect(page.locator("#jquery-overlay")).toHaveCount(0)

  await page.locator("#wf-gal-solo").click()
  await expect(page.locator("#lightbox-image")).toBeVisible()
  await expect(page.locator("#lightbox-image")).toHaveAttribute("alt", "Alt solo")
  await expect(page.locator("#lightbox-image-details-caption")).toHaveText("Solo Caption")
  await expect(page.locator("#lightbox-image-details-currentNumber")).toBeHidden()
  await expect(page.locator("#lightbox-nav-btnPrev")).toBeHidden()
  await expect(page.locator("#lightbox-nav-btnNext")).toBeHidden()

  await page.locator("#jquery-overlay").click({ position: { x: 4, y: 4 } })
  await expect(page.locator("#jquery-lightbox")).toHaveCount(0)
  await expect(page.locator("#jquery-overlay")).toHaveCount(0)
})

test("toc-hierarchy-scroll-targets validates h1-h6 targets, indentation, scrolling, and keyboard jump", async ({
  page
}) => {
  await waitForPageReady(
    page,
    "/wikidot-toc",
    '#page-content [id="toc-action-bar"] a[onclick]'
  )
  const html = fixtureHtml("toc-hierarchy-scroll-targets")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = markup
  }, html)

  const toc = page.locator("#page-content #toc")
  await expect(toc).toHaveClass(/\bfloatright\b/u)
  await expect(toc.locator("#toc-action-bar a[onclick]")).toHaveCount(0)

  const resolution = await page.evaluate(() => {
    const links = Array.from(
      document.querySelectorAll<HTMLAnchorElement>('#page-content #toc-list a[href^="#"]')
    )
    const ids = new Set<string>()
    return links.map((link) => {
      const targetId = link.getAttribute("href")!.slice(1)
      const target = document.getElementById(targetId)
      const duplicate = ids.has(targetId)
      ids.add(targetId)
      return {
        targetId,
        tag: target?.tagName ?? null,
        duplicate,
        marginLeft: parseFloat(
          getComputedStyle(link.parentElement as HTMLElement).marginLeft
        )
      }
    })
  })

  expect(resolution.map((row) => row.targetId)).toEqual([
    "toc0",
    "toc1",
    "toc2",
    "toc3",
    "toc4",
    "toc5"
  ])
  expect(resolution.map((row) => row.tag)).toEqual(["H1", "H2", "H3", "H4", "H5", "H6"])
  expect(resolution.every((row) => !row.duplicate)).toBe(true)
  for (let i = 1; i < resolution.length; i += 1) {
    expect(resolution[i]!.marginLeft).toBeGreaterThan(resolution[i - 1]!.marginLeft)
  }

  await toc.locator('#toc-list a[href="#toc5"]').click()
  await expect(page).toHaveURL(/#toc5$/u)
  await expect(page.locator("#toc5")).toBeInViewport()

  const firstLink = toc.locator('#toc-list a[href="#toc0"]')
  await firstLink.focus()
  await firstLink.press("Enter")
  await expect(page).toHaveURL(/#toc0$/u)
  await expect(page.locator("#toc0")).toBeInViewport()
})

test("footnote-multi-hover-navigation verifies sequential hovertips, centered jumps, and backlinks", async ({
  page
}) => {
  const consoleErrors: string[] = []
  await page.emulateMedia({ reducedMotion: "reduce" })
  page.on("console", (message) => {
    if (message.type() === "error") consoleErrors.push(message.text())
  })
  await waitForPageReady(
    page,
    "/wikidot-footnotes",
    "#page-content a[onclick*='scrollToReference']"
  )
  const html = fixtureHtml("footnote-multi-hover-navigation")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = markup
  }, html)

  await expect(page.locator("#page-content a[onclick*='scrollToReference']")).toHaveCount(
    0
  )
  const cspErrorsBeforeInteraction = consoleErrors.filter(
    (message) =>
      message.includes("Content Security Policy") ||
      message.includes("Running the JavaScript URL")
  ).length

  const visibleTips = page.locator("#odialog-hovertips > .hovertip:visible")
  for (const [index, text] of [
    [1, "First detail."],
    [2, "Second detail."],
    [3, "Third detail."]
  ] as const) {
    await page.locator(`#footnoteref-${index}`).hover()
    await expect(visibleTips).toHaveCount(1)
    await expect(visibleTips.locator(".footnote > .f-heading")).toHaveText(
      `Footnote ${index}.`
    )
    await expect(visibleTips.locator(".footnote > .f-content")).toHaveText(text)
    await expect(page.locator(`#footnote-${index}`)).toHaveText(`${index}. ${text}`)
  }
  await page.mouse.move(0, 0)
  await expect(visibleTips).toHaveCount(0)

  const historyBefore = await page.evaluate(() => ({
    length: history.length,
    url: location.href
  }))
  await page.locator("#footnoteref-3").click()
  await expectCentered(page, "#footnote-3")
  expect(
    await page.evaluate(() => ({ length: history.length, url: location.href }))
  ).toEqual(historyBefore)

  await page.locator("#footnote-3 > a").click()
  await expectCentered(page, "#footnoteref-3")

  expect(
    consoleErrors.filter(
      (message) =>
        message.includes("Content Security Policy") ||
        message.includes("Running the JavaScript URL")
    ).length
  ).toBe(cspErrorsBeforeInteraction)
})

const AUTORESIZE_CASE_ID = "html-srcdoc-sandbox-autoresize"
const AUTORESIZE_FRAME_ID = "wj-html-iframe-1-deadbeef"
const AUTORESIZE_WIDGET = '<div id="widget" style="height: 312px;">Embedded widget</div>'

function escapeSrcdoc(html: string) {
  return html
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
}

function htmlBlockFrame(id: string, rawHtml: string) {
  const reference = fixtureHtml(AUTORESIZE_CASE_ID)
  const widget = escapeSrcdoc(AUTORESIZE_WIDGET)
  expect(reference.split(widget)).toHaveLength(2)
  return reference
    .replace(widget, () => escapeSrcdoc(rawHtml))
    .replaceAll(AUTORESIZE_FRAME_ID, id)
}

function scriptSources(policy: string | undefined) {
  const directive = policy
    ?.split(";")
    .map((part) => part.trim().split(/\s+/u))
    .find(([name]) => name === "script-src")
  if (!directive) throw new Error("page response has no script-src")
  return directive.slice(1)
}

async function gotoWikijumpLayout(page: Page) {
  await page.setExtraHTTPHeaders(WIKIJUMP_HEADERS)
  const response = await page.goto("/wikijump-math-layout", { waitUntil: "load" })
  if (!response) throw new Error("missing page response")
  await page.waitForLoadState("networkidle")
  return response
}

async function appendFrames(page: Page, frames: string[]) {
  await page.locator(".sigma-esque-container").evaluate((container, markup) => {
    const host = document.createElement("div")
    host.innerHTML = markup
    container.append(host)
  }, frames.join(""))
}

const frameHeight = (page: Page, id: string) =>
  page.locator(`#${id}`).evaluate((frame) => (frame as HTMLIFrameElement).style.height)

test("html-srcdoc-sandbox-autoresize grows server-rendered frames under the page's own CSP", async ({
  page
}) => {
  await page.route("**/wikijump-math-layout", async (route) => {
    const response = await route.fetch()
    const body = await response.text()
    const marker = '<p>Before <span class="wj-math'
    expect(body).toContain(marker)
    await route.fulfill({
      response,
      body: body.replace(marker, () => fixtureHtml(AUTORESIZE_CASE_ID) + marker)
    })
  })

  const response = await gotoWikijumpLayout(page)
  const sources = scriptSources(response.headers()["content-security-policy"])
  expect(sources).toContain(`'${EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH}'`)
  expect(sources).not.toContain("'unsafe-inline'")
  expect(sources).not.toContain("'unsafe-hashes'")
  expect(sources).not.toContain("'unsafe-eval'")

  await expect.poll(() => frameHeight(page, AUTORESIZE_FRAME_ID)).toBe("328px")
})

test("html-srcdoc-sandbox-autoresize admits only the injected script and clamps its reports", async ({
  page
}) => {
  await gotoWikijumpLayout(page)
  await page.evaluate(() => {
    const seen: unknown[] = []
    Object.assign(window, { wfAuthorMessages: seen })
    window.addEventListener("message", (event) => {
      if (event.data?.type === "wf-author-script") seen.push(event.data)
    })
  })
  const cspErrors: string[] = []
  page.on("console", (message) => {
    if (
      message.type() === "error" &&
      message.text().includes("Content Security Policy")
    ) {
      cspErrors.push(message.text())
    }
  })

  const authorScript = "window.parent.postMessage({ type: 'wf-author-script' }, '*')"
  await appendFrames(page, [
    htmlBlockFrame("wj-html-iframe-1-0000aaaa", AUTORESIZE_WIDGET),
    htmlBlockFrame("wj-html-iframe-2-0000bbbb", '<div style="height: 25000px"></div>'),
    htmlBlockFrame(
      "wj-html-iframe-3-0000cccc",
      `<div style="height: 100px"></div><script>${authorScript}</script><img src="data:," onerror="${authorScript}">`
    )
  ])

  await expect.poll(() => frameHeight(page, "wj-html-iframe-1-0000aaaa")).toBe("328px")
  await expect.poll(() => frameHeight(page, "wj-html-iframe-2-0000bbbb")).toBe("20000px")
  await expect
    .poll(async () => parseFloat(await frameHeight(page, "wj-html-iframe-3-0000cccc")))
    .toBeGreaterThan(100)
  await expect.poll(() => cspErrors.length).toBeGreaterThanOrEqual(2)
  expect(
    await page.evaluate(
      () => (window as unknown as { wfAuthorMessages: unknown[] }).wfAuthorMessages
    )
  ).toEqual([])
})

test("html-srcdoc-sandbox-autoresize follows content growth without chasing its own viewport", async ({
  page
}) => {
  await gotoWikijumpLayout(page)
  await page.locator(".sigma-esque-container").evaluate(
    (container, markup) => {
      const host = document.createElement("div")
      host.style.width = "600px"
      host.innerHTML = markup
      container.prepend(host)
    },
    [
      htmlBlockFrame(
        "wj-html-iframe-6-0000ffff",
        "<!doctype html><html><head><style>html,body{height:100%}</style></head><body><p>Fills the frame</p></body></html>"
      ),
      htmlBlockFrame(
        "wj-html-iframe-7-0000abab",
        "<style>body{margin:0}div{height:100px}@media(max-width:400px){div{height:260px}}</style><div></div>"
      )
    ].join("")
  )

  const responsive = page.locator("#wj-html-iframe-7-0000abab")
  await expect.poll(() => frameHeight(page, "wj-html-iframe-7-0000abab")).toBe("100px")
  await page.waitForTimeout(500)
  expect(parseFloat(await frameHeight(page, "wj-html-iframe-6-0000ffff"))).toBeLessThan(
    150
  )
  expect(
    parseFloat(await frameHeight(page, "wj-html-iframe-6-0000ffff"))
  ).toBeGreaterThan(0)

  await responsive.evaluate((frame) => {
    if (frame.parentElement) frame.parentElement.style.width = "300px"
  })
  await expect.poll(() => frameHeight(page, "wj-html-iframe-7-0000abab")).toBe("260px")
})

test("html-srcdoc-sandbox-autoresize keeps the frame's origin opaque and rejects spoofed heights", async ({
  page
}) => {
  const entry = cases.get(AUTORESIZE_CASE_ID)
  if (!entry) throw new Error(`Missing ${AUTORESIZE_CASE_ID} fixture`)
  const sandbox = String(entry.reference_attributes.sandbox)
  expect(sandbox).not.toContain("allow-same-origin")

  const probeId = "wj-html-iframe-4-0000dddd"
  const siblingId = "wj-html-iframe-5-0000eeee"
  // The inherited CSP blocks inline probes, so this one loads from the page's own
  // origin, which `script-src 'self'` admits.
  await page.route("**/wf-sandbox-probe.js", (route) =>
    route.fulfill({
      contentType: "text/javascript",
      body: `
        const blocked = (read) => {
          try { read() } catch (error) { return error.name }
          return "readable"
        }
        const send = (message) => window.parent.postMessage(message, "*")
        send({ type: "wj-iframe-resize", id: ${JSON.stringify(siblingId)}, height: 777 })
        send({ type: "wj-iframe-resize", id: ${JSON.stringify(probeId)}, height: 312.4 })
        send({
          type: "wf-sandbox-probe",
          origin: window.origin,
          parentDocument: blocked(() => window.parent.document),
          cookie: blocked(() => document.cookie),
          localStorage: blocked(() => window.localStorage)
        })
      `
    })
  )
  await gotoWikijumpLayout(page)

  const probe = page.evaluate(
    () =>
      new Promise((resolve) => {
        window.addEventListener("message", (event) => {
          if (event.data?.type === "wf-sandbox-probe") resolve(event.data)
        })
      })
  )
  const frame = (id: string, body: string) =>
    `<iframe id="${id}" class="w-iframe-autoresize" sandbox="${sandbox}" style="width: 100%; height: 0" srcdoc="${escapeSrcdoc(body)}"></iframe>`
  await appendFrames(page, [
    frame(siblingId, "<p>sibling</p>"),
    frame(probeId, '<script src="/wf-sandbox-probe.js"></script>')
  ])

  expect(await probe).toEqual({
    type: "wf-sandbox-probe",
    origin: "null",
    parentDocument: "SecurityError",
    cookie: "SecurityError",
    localStorage: "SecurityError"
  })
  await expect.poll(() => frameHeight(page, probeId)).toBe("313px")

  await page.evaluate(async (id) => {
    for (const message of [
      { type: "wj-iframe-resize", id, height: 999 },
      { type: "wj-iframe-resize", id, height: -5 },
      { type: "wj-iframe-resize", id, height: NaN },
      { type: "wj-iframe-resize", id, height: Infinity },
      { type: "other-message", id, height: 888 }
    ]) {
      window.postMessage(message, "*")
    }
    await new Promise<void>((resolve) => {
      window.addEventListener("message", (event) => {
        if (event.data === "wf-spoofs-delivered") resolve()
      })
      window.postMessage("wf-spoofs-delivered", "*")
    })
  }, probeId)
  expect(await frameHeight(page, probeId)).toBe("313px")
  expect(await frameHeight(page, siblingId)).toBe("0px")
})

test("links-internal-external-anchor-interwiki verifies link targets and compatibility frame headers", async ({
  page
}) => {
  await waitForPageReady(page, "/wikidot-collapsible")
  const html = fixtureHtml("links-internal-external-anchor-interwiki")
  await page.locator("#page-content").evaluate((content, markup) => {
    content.innerHTML = markup
  }, html)

  const internalLink = page.locator("#wf-link-internal")
  await expect(internalLink).toHaveAttribute("href", "/scp-173")
  await expect(internalLink).not.toHaveAttribute("target", "_blank")

  const externalLink = page.locator("#wf-link-external")
  await expect(externalLink).toHaveAttribute("href", "https://example.org/spec")
  await expect(externalLink).toHaveText("External Spec")

  const fragmentLink = page.locator("#wf-link-fragment")
  await expect(fragmentLink).toHaveAttribute("href", "/scp-173#details")

  const anchorLink = page.locator("#wf-link-anchor")
  await anchorLink.click()
  await expect(page).toHaveURL(/#wf-section-beta$/u)
  await expect(page.locator("#wf-section-beta")).toBeInViewport()

  const interwikiResponse = await page.request.get(
    "/-/wikidot-interwiki/interwikiFrame.html?lang=en&community=scp&pagename=scp-173",
    { headers: WIKIDOT_HEADERS }
  )
  expect(interwikiResponse.status()).toBe(200)
  expect(interwikiResponse.headers()["x-frame-options"] ?? null).not.toBe("DENY")
  expect(interwikiResponse.headers()["content-security-policy"] ?? "").toContain(
    "frame-ancestors 'self'"
  )

  const styleResponse = await page.request.get("/-/wikidot-interwiki/styleFrame.html", {
    headers: WIKIDOT_HEADERS
  })
  expect(styleResponse.status()).toBe(200)
  expect(styleResponse.headers()["x-frame-options"] ?? null).not.toBe("DENY")
  const styleCsp = styleResponse.headers()["content-security-policy"] ?? ""
  expect(styleCsp).toContain("frame-ancestors 'self'")
  expect(styleCsp).toMatch(/script-src 'sha256-[^']+'/u)
  expect(styleCsp).not.toMatch(/script-src[^;]*unsafe-inline/u)
})

test("core-module-search-controls renders search:all inputs with mutually exclusive area radios", async ({
  page
}) => {
  const entry = cases.get("core-module-search-controls")
  if (!entry) throw new Error("Missing core-module-search-controls fixture")
  const formId = String(entry.reference_attributes.form_id)
  const inputId = String(entry.reference_attributes.input_id)

  await page.setExtraHTTPHeaders(WIKIDOT_HEADERS)
  await page.goto("/search:all", { waitUntil: "load" })

  const form = page.locator(`#${formId}`)
  await expect(form).toBeVisible()
  const queryInput = page.locator(`#${inputId}`)
  await expect(queryInput).toHaveAttribute("aria-label", "Search all Wikis")
  await queryInput.fill("scp-173")
  await expect(queryInput).toHaveValue("scp-173")

  const radioPf = page.locator("#search-all-pf")
  const radioP = page.locator("#search-all-p")
  const radioF = page.locator("#search-all-f")
  await expect(radioPf).toBeChecked()
  await expect(radioP).not.toBeChecked()
  await expect(radioF).not.toBeChecked()

  await radioP.check()
  await expect(radioP).toBeChecked()
  await expect(radioPf).not.toBeChecked()
  await expect(radioF).not.toBeChecked()

  await radioF.check()
  await expect(radioF).toBeChecked()
  await expect(radioP).not.toBeChecked()
  await expect(radioPf).not.toBeChecked()
})
