import { readFileSync } from "node:fs"

import { expect, test, type Page, type Route } from "./hermetic-playwright"

const WIKIDOT_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

const wwsSource = (file: string) =>
  readFileSync(new URL(`../../wws/src/handler/${file}`, import.meta.url), "utf8")

function rustString(source: string, name: string) {
  const value = new RegExp(
    `const ${name}: &(?:\\[u8\\]|str) =\\s*b?r(#+)"([\\s\\S]*?)"\\1;`,
    "u"
  ).exec(source)?.[2]
  if (value === undefined) throw new Error(`wws constant ${name} is not extractable`)
  return value
}

const textBlockSource = wwsSource("text_block.rs")
const miscSource = wwsSource("misc.rs")
const DOCUMENT_PREFIX = rustString(textBlockSource, "HTML_BLOCK_DOCUMENT_PREFIX")
const DOCUMENT_SUFFIX = rustString(textBlockSource, "HTML_BLOCK_DOCUMENT_SUFFIX")
const IFRAME_SCRIPT = rustString(miscSource, "HTML_BLOCK_IFRAME_JS")
const BLOCK_CSS = rustString(miscSource, "HTML_BLOCK_CSS")
const EMBEDDING_HEADERS = Object.fromEntries(
  [
    ...wwsSource("mod.rs").matchAll(
      /HeaderName::from_static\("(cross-origin-[a-z-]+)"\),\s*"([a-z-]+)"/gu
    )
  ].map(([, name, value]) => [name, value])
)

const PROBE_SCRIPT = `<script>
  const blocked = (read) => {
    try { return read() } catch (error) { return error.name }
  }
  parent.postMessage({ type: "wj-iframe-resize", id: "wj-html-iframe-1-deadbeef", height: 777 }, "*")
  parent.postMessage({
    type: "wf-files-origin-probe",
    origin: location.origin,
    parentDocument: blocked(() => parent.document.title),
    parentCookie: blocked(() => parent.document.cookie),
    cookie: document.cookie
  }, "*")
</script>`

const BLOCKS: Record<string, string> = {
  probe: `<div style="height: 312px">Probe</div>${PROBE_SCRIPT}`,
  sized: '<div style="height: 145px">Sized</div>',
  viewport:
    '<div style="height: 100vh">Viewport</div><p style="margin: 0; height: 20px">Footer</p>',
  fill: "<style>html, body { height: 100% !important; }</style><p>Fills its frame</p>"
}

function filesOrigin(policy: string | undefined) {
  const frameSources =
    policy
      ?.split(";")
      .map((part) => part.trim().split(/\s+/u))
      .find(([name]) => name === "frame-src")
      ?.slice(1) ?? []
  const origin = frameSources.find((source) =>
    /^https:\/\/scp-wiki\.[^ ]*files/u.test(source)
  )
  if (!origin) throw new Error(`no files origin in frame-src: ${frameSources.join(" ")}`)
  return origin
}

async function serveFilesOrigin(page: Page, origin: string) {
  await page.route(`${origin}/**`, async (route: Route) => {
    const { pathname } = new URL(route.request().url())
    const embedding = pathname.startsWith("/-/bare/") ? {} : EMBEDDING_HEADERS
    const block = /^\/-\/(?:html|bare)\/[^/]+\/([a-z]+)$/u.exec(pathname)?.[1]
    if (block && block in BLOCKS) {
      await route.fulfill({
        status: 200,
        headers: {
          ...embedding,
          "content-type": "text/html",
          "x-content-type-options": "nosniff"
        },
        body: `${DOCUMENT_PREFIX}${BLOCKS[block]}\n${DOCUMENT_SUFFIX}`
      })
      return
    }
    const asset = {
      "/common--javascript/html-block-iframe.js": [
        IFRAME_SCRIPT,
        "application/x-javascript"
      ],
      "/common--theme/base/css/html-block.css": [BLOCK_CSS, "text/css"]
    }[pathname]
    if (asset) {
      await route.fulfill({
        status: 200,
        headers: { ...EMBEDDING_HEADERS, "content-type": asset[1] },
        body: asset[0]
      })
      return
    }
    await route.fulfill({ status: 404, body: "" })
  })
}

async function gotoWikidotLayout(page: Page) {
  await page.setExtraHTTPHeaders(WIKIDOT_HEADERS)
  const response = await page.goto("/wikidot-collapsible", { waitUntil: "load" })
  if (!response) throw new Error("missing page response")
  await page.waitForLoadState("networkidle")
  await expect(page.locator("#skrollr-body")).toHaveCount(1)
  return response
}

async function appendBlocks(page: Page, sources: Record<string, string>) {
  await page.locator("#page-content").evaluate((content, frames) => {
    for (const [id, src] of Object.entries(frames)) {
      const frame = document.createElement("iframe")
      frame.id = id
      frame.src = src
      frame.className = "html-block-iframe"
      frame.setAttribute("allowtransparency", "true")
      frame.setAttribute("frameborder", "0")
      content.append(frame)
    }
  }, sources)
}

const frameHeight = (page: Page, id: string) =>
  page.locator(`#${id}`).evaluate((frame) => frame.getBoundingClientRect().height)

test("wws [[html]] frames load, stay isolated and size themselves under the page's credentialless COEP", async ({
  page
}) => {
  expect(EMBEDDING_HEADERS).toEqual({
    "cross-origin-resource-policy": "cross-origin",
    "cross-origin-embedder-policy": "credentialless"
  })

  const response = await gotoWikidotLayout(page)
  const headers = response.headers()
  expect(headers["cross-origin-embedder-policy"]).toBe("credentialless")
  const scriptSources =
    headers["content-security-policy"]
      ?.split(";")
      .map((part) => part.trim().split(/\s+/u))
      .find(([name]) => name === "script-src") ?? []
  expect(scriptSources.length).toBeGreaterThan(1)
  expect(scriptSources).not.toContain("'unsafe-inline'")
  const origin = filesOrigin(headers["content-security-policy"])
  expect(new URL(origin).host).not.toBe(new URL(page.url()).host)

  await serveFilesOrigin(page, origin)
  const failures: string[] = []
  page.on("requestfailed", (request) => {
    failures.push(
      `${request.failure()?.errorText ?? ""} ${new URL(request.url()).pathname}`
    )
  })
  await page.evaluate(() => {
    document.cookie = "wf_parent_secret=main-origin; path=/"
  })
  const probe = page.evaluate(
    () =>
      new Promise((resolve) => {
        window.addEventListener("message", (event) => {
          if (event.data?.type === "wf-files-origin-probe") resolve(event.data)
        })
      })
  )

  await appendBlocks(page, {
    "wf-block-probe": `${origin}/-/html/old-page/probe`,
    "wf-block-sized": `${origin}/-/html/old-page/sized`,
    "wf-block-viewport": `${origin}/-/html/old-page/viewport`,
    "wf-block-fill": `${origin}/-/html/old-page/fill`,
    "wf-block-bare": `${origin}/-/bare/old-page/sized`
  })

  expect(await probe).toEqual({
    type: "wf-files-origin-probe",
    origin,
    parentDocument: "SecurityError",
    parentCookie: "SecurityError",
    cookie: ""
  })
  await expect.poll(() => frameHeight(page, "wf-block-probe")).toBe(312)
  await expect.poll(() => frameHeight(page, "wf-block-sized")).toBe(145)

  await expect.poll(() => frameHeight(page, "wf-block-viewport")).toBeGreaterThan(0)
  await expect.poll(() => frameHeight(page, "wf-block-fill")).toBeGreaterThan(0)
  const settled = {
    viewport: await frameHeight(page, "wf-block-viewport"),
    fill: await frameHeight(page, "wf-block-fill")
  }
  await page.waitForTimeout(1500)
  expect(await frameHeight(page, "wf-block-viewport")).toBe(settled.viewport)
  expect(await frameHeight(page, "wf-block-fill")).toBe(settled.fill)
  expect(settled.viewport).toBeLessThan(100)
  expect(settled.fill).toBeLessThan(100)

  await page.evaluate(async () => {
    for (const message of [
      { type: "wj-iframe-resize", height: 999 },
      { type: "wj-iframe-resize", id: "wf-block-sized", height: 999 }
    ]) {
      window.postMessage(message, "*")
    }
    await new Promise<void>((resolve) => {
      window.addEventListener("message", (event) => {
        if (event.data === "wf-spoofs-delivered") resolve()
      })
      window.postMessage("wf-spoofs-delivered", "*")
    })
  })
  expect(await frameHeight(page, "wf-block-sized")).toBe(145)
  expect(await frameHeight(page, "wf-block-probe")).toBe(312)

  await expect
    .poll(() => failures)
    .toContain("net::ERR_BLOCKED_BY_RESPONSE /-/bare/old-page/sized")
  expect(failures).toEqual(["net::ERR_BLOCKED_BY_RESPONSE /-/bare/old-page/sized"])
  expect(await frameHeight(page, "wf-block-bare")).toBe(0)
})
