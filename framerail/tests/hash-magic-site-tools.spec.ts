import { expect, test } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}

const SITE_TOOLS_SHELL = `
<div class="site-tools-box" id="site-tools-box">
  <div class="page-options-bottom">
    <ul class="nav nav-pills">
      <li><a id="st-wanted-pages-button" href="javascript:;">wanted pages</a></li>
      <li><a id="st-orphaned-pages-button" href="javascript:;">orphaned pages</a></li>
      <li><a id="st-draft-pages-button" href="javascript:;">draft pages</a></li>
    </ul>
  </div>
</div>`

const REPORT_BODY_BY_MODULE: Record<string, string> = {
  "sitetools/WantedPagesModule": '<div class="wanted-pages-module">wanted pages</div>',
  "sitetools/OrphanedPagesModule":
    '<div class="orphaned-pages-module"><h1>List of orphaned pages</h1></div>',
  "list/ListDraftsModule": '<div class="list-drafts-box">draft pages</div>'
}

const reportSelectorByModule: Record<string, string> = {
  "sitetools/WantedPagesModule": ".wanted-pages-module",
  "sitetools/OrphanedPagesModule": ".orphaned-pages-module",
  "list/ListDraftsModule": ".list-drafts-box"
}

type AmcRequest = {
  moduleName?: string
  callbackIndex?: string
  location?: string
}

const cases = [
  {
    hash: "#_sitetools",
    reportModule: null,
    callbackIndex: null
  },
  {
    hash: "#_wantedpages",
    reportModule: "sitetools/WantedPagesModule",
    callbackIndex: "2"
  },
  {
    hash: "#_orphanedpages",
    reportModule: "sitetools/OrphanedPagesModule",
    callbackIndex: "3"
  },
  {
    hash: "#_draftpages",
    reportModule: "list/ListDraftsModule",
    callbackIndex: "4"
  }
] as const

const installSiteToolsRoute = async (
  page: import("@playwright/test").Page,
  { denyShell = false } = {}
) => {
  const received: AmcRequest[] = []

  await page.route("**/ajax-module-connector.php", async (route) => {
    const body = Object.fromEntries(
      new URLSearchParams(route.request().postData() ?? "")
    ) as AmcRequest
    received.push(body)
    const moduleName = body.moduleName ?? ""
    const denied = denyShell && moduleName === "sitetools/SiteToolsModule"
    const bodyHtml = denied
      ? ""
      : moduleName === "sitetools/SiteToolsModule"
        ? SITE_TOOLS_SHELL
        : (REPORT_BODY_BY_MODULE[moduleName] ?? "")
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        status: denied ? "not_ok" : "ok",
        callbackIndex: body.callbackIndex,
        cssInclude: [],
        jsInclude: [],
        body: bodyHtml
      })
    })
  })

  return received
}

for (const { hash, reportModule, callbackIndex } of cases) {
  test(`${hash} opens Site Tools and its observed report request`, async ({ page }) => {
    await page.setExtraHTTPHeaders(SITE_HEADERS)
    const received = await installSiteToolsRoute(page)

    await page.goto(`/scp-173${hash}`)
    await expect(page.locator("#action-area .site-tools-box")).toBeVisible()
    await expect(page).toHaveURL(new RegExp(`${hash}$`, "u"))

    const expected: AmcRequest[] = [
      {
        moduleName: "sitetools/SiteToolsModule",
        callbackIndex: "1"
      }
    ]
    if (reportModule) {
      const reportSelector = reportSelectorByModule[reportModule]
      await expect(page.locator(`#action-area ${reportSelector}`)).toBeVisible()
      expected.push(
        reportModule === "list/ListDraftsModule"
          ? {
              moduleName: reportModule,
              callbackIndex: callbackIndex ?? "",
              location: "sitetools"
            }
          : {
              moduleName: reportModule,
              callbackIndex: callbackIndex ?? ""
            }
      )
    } else {
      await expect(
        page.locator(
          "#action-area .wanted-pages-module, #action-area .orphaned-pages-module, #action-area .list-drafts-box"
        )
      ).toHaveCount(0)
    }

    expect(received).toEqual(expected)
  })
}

test("the page Site Tools action re-applies the hash-selected report", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const received = await installSiteToolsRoute(page)

  await page.goto("/wikidot-login-probe#_wantedpages")
  await expect(page.locator("#action-area .wanted-pages-module")).toBeVisible()

  await page.locator("#st-orphaned-pages-button").click()
  await expect(page.locator("#action-area .orphaned-pages-module")).toBeVisible()
  await expect(page.locator("#action-area .wanted-pages-module")).toHaveCount(0)

  await page.locator("#site-tools-button").click()
  await expect(page.locator("#action-area .wanted-pages-module")).toBeVisible()
  await expect(page.locator("#action-area .orphaned-pages-module")).toHaveCount(0)

  expect(received).toEqual([
    { moduleName: "sitetools/SiteToolsModule", callbackIndex: "1" },
    { moduleName: "sitetools/WantedPagesModule", callbackIndex: "2" },
    { moduleName: "sitetools/OrphanedPagesModule", callbackIndex: "3" },
    { moduleName: "sitetools/SiteToolsModule", callbackIndex: "1" },
    { moduleName: "sitetools/WantedPagesModule", callbackIndex: "2" }
  ])
})

test("a denied Site Tools shell finishes loading", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const received = await installSiteToolsRoute(page, { denyShell: true })

  await page.goto("/scp-173#_sitetools")
  await expect(page.locator("#action-area")).toBeVisible()
  await expect.poll(() => received.length).toBe(1)
  await expect(page.locator("#action-area .site-tools-box")).toHaveCount(0)
  await expect(page.locator("#action-area")).not.toContainText("Loading…")
  expect(received).toEqual([
    { moduleName: "sitetools/SiteToolsModule", callbackIndex: "1" }
  ])
})

test("a denied Site Tools shell does not block the authorized draft report", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const received = await installSiteToolsRoute(page, { denyShell: true })

  await page.goto("/scp-173#_draftpages")
  await expect(page.locator("#action-area .list-drafts-box")).toBeVisible()
  await expect(page.locator("#action-area")).not.toContainText("Loading…")
  expect(received).toEqual([
    { moduleName: "sitetools/SiteToolsModule", callbackIndex: "1" },
    {
      moduleName: "list/ListDraftsModule",
      callbackIndex: "4",
      location: "sitetools"
    }
  ])
})
