import { expect, test } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`

test("thread posts show, fold, expose options, and page in place without inline handlers", async ({
  context,
  page,
  request
}) => {
  const pageErrors: string[] = []
  page.on("pageerror", (error) => pageErrors.push(String(error)))
  await page.setExtraHTTPHeaders(SITE_HEADERS)

  const response = await page.goto("/forum/t-17768232/national-fog-safety-initiative")
  expect(response?.status()).toBe(200)

  const posts = page.locator("#thread-container-posts")
  await expect(posts).toBeVisible()
  await expect(page.locator("#post-7000001 > .long")).toBeVisible()
  await expect(page.locator("#fpc-7000001 #post-7000002")).toBeVisible()

  await page.locator("#post-7000001 > .long .head .options a").click()
  await expect(page.locator("#post-7000001")).toHaveClass(/\bfolded\b/u)
  await expect(page.locator("#post-7000001 > .long")).toBeHidden()
  await expect(page.locator("#post-7000001 > .short")).toBeVisible()
  await expect(page.locator("#post-7000002")).not.toHaveClass(/\bfolded\b/u)
  await page.locator("#post-7000001 > .short a.options").click()
  await expect(page.locator("#post-7000001")).not.toHaveClass(/\bfolded\b/u)

  await page.getByRole("link", { name: "Fold All", exact: true }).click()
  await expect(page.locator("div.post.folded")).toHaveCount(2)
  await page.getByRole("link", { name: "Unfold All", exact: true }).click()
  await expect(page.locator("div.post.folded")).toHaveCount(0)

  const toggle = page.locator("#thread-toggle-options")
  await toggle.click()
  await expect(page.locator("#thread-options-2")).toBeVisible()
  await expect(toggle).toHaveText("- Less Options")
  await toggle.click()
  await expect(page.locator("#thread-options-2")).toBeHidden()
  await expect(toggle).toHaveText("+ More Options")

  await page.locator("#post-7000002 > .long > .options a").click()
  const options = page.locator("#post-options-7000002")
  await expect(options).toBeVisible()
  const permalink = options.getByRole("link", { name: "Permanent Link", exact: true })
  await expect(permalink).toHaveAttribute(
    "onclick",
    "WIKIDOT.modules.ForumViewThreadModule.listeners.showPermalink(event,'7000002')"
  )
  await expect(permalink).toHaveAttribute(
    "href",
    "/forum/t-17768232/national-fog-safety-initiative#post-7000002"
  )

  const threadUrl = page.url()
  await context.grantPermissions(["clipboard-read", "clipboard-write"], {
    origin: new URL(threadUrl).origin
  })
  await permalink.click()
  await expect(page.locator("#toasts .toast-message")).toHaveText(
    "Copied post link to clipboard."
  )
  expect(page.url()).toBe(threadUrl)
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    `${new URL(threadUrl).origin}/forum/t-17768232/national-fog-safety-initiative#post-7000002`
  )
  await expect(permalink).toHaveAttribute(
    "href",
    "/forum/t-17768232/national-fog-safety-initiative#post-7000002"
  )

  await posts
    .locator(".pager")
    .first()
    .getByRole("link", { name: "2", exact: true })
    .click()
  await expect(posts.locator(".pager-no").first()).toHaveText("page 2 of 2")
  await expect(page.locator("#post-7000011")).toBeVisible()
  await expect(page.locator("#post-7000001")).toHaveCount(0)
  await expect(page).toHaveURL(/\/forum\/t-17768232\/national-fog-safety-initiative$/u)

  const forumRequests = await request
    .get(`${FIXTURE_URL}/last-forum-module-requests`)
    .then((fixtureResponse) => fixtureResponse.json())
  expect(
    forumRequests.some(
      ({
        params
      }: {
        params: { module_name: string; parameters: Record<string, string> }
      }) =>
        params.module_name === "forum/ForumViewThreadPostsModule" &&
        params.parameters.t === "17768232" &&
        params.parameters.pageNo === "2"
    )
  ).toBe(true)
  expect(pageErrors).toEqual([])
})

test("thread permalinks fall back when the clipboard API is unavailable", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto("/forum/t-17768232/national-fog-safety-initiative")
  expect(response?.status()).toBe(200)

  await page.locator("#post-7000001 > .long > .options a").click()
  const options = page.locator("#post-options-7000001")
  await expect(options).toBeVisible()

  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: undefined
    })
  })

  const threadUrl = page.url()
  await options.getByRole("link", { name: "Permanent Link", exact: true }).click()

  const fallback = options.locator("input.wj-forum-permalink-copy")
  await expect(fallback).toBeVisible()
  await expect(fallback).toHaveValue(
    `${new URL(threadUrl).origin}/forum/t-17768232/national-fog-safety-initiative#post-7000001`
  )
  await expect(fallback).toBeFocused()
  expect(page.url()).toBe(threadUrl)
})

test("thread permalinks fall back to a selected read-only input when clipboard writes reject", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto("/forum/t-17768232/national-fog-safety-initiative")
  expect(response?.status()).toBe(200)

  await page.locator("#post-7000002 > .long > .options a").click()
  const options = page.locator("#post-options-7000002")
  await expect(options).toBeVisible()

  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        writeText: () => Promise.reject(new Error("clipboard write rejected"))
      }
    })
  })

  const threadUrl = page.url()
  await options.getByRole("link", { name: "Permanent Link", exact: true }).click()

  const fallback = options.locator("input.wj-forum-permalink-copy")
  await expect(fallback).toBeVisible()
  await expect(fallback).toHaveValue(
    `${new URL(threadUrl).origin}/forum/t-17768232/national-fog-safety-initiative#post-7000002`
  )
  await expect(fallback).toBeFocused()
  expect(
    await fallback.evaluate((element) => {
      const input = element as HTMLInputElement
      return input.selectionStart === 0 && input.selectionEnd === input.value.length
    })
  ).toBe(true)
  expect(page.url()).toBe(threadUrl)
})

test("thread post source toggles inline read-only wikitext without edit mode", async ({
  page,
  request
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto("/forum/t-17768232/national-fog-safety-initiative")
  expect(response?.status()).toBe(200)

  await page.locator("#post-7000002 > .long > .options a").click()
  const options = page.locator("#post-options-7000002")
  const viewSource = options.getByRole("link", { name: "View source", exact: true })
  await expect(viewSource).toHaveAttribute(
    "onclick",
    "WIKIDOT.modules.ForumViewThreadModule.listeners.showPostSource(event,'7000002')"
  )

  await viewSource.click()
  const source = options.locator("textarea.wj-forum-post-source")
  await expect(source).toBeVisible()
  await expect(source).toHaveValue("Reply source with </textarea> and & escaping")
  await expect(source).toHaveAttribute("readonly", "")
  await expect(page.locator("#new-post-form")).toHaveCount(0)
  await expect(page.locator("#np-text")).toHaveCount(0)

  await viewSource.click()
  await expect(source).toBeHidden()
  await viewSource.click()
  await expect(source).toBeVisible()

  const readRequests = await request
    .get(`${FIXTURE_URL}/last-page-read-requests`)
    .then((fixtureResponse) => fixtureResponse.json())
  expect(readRequests.forumPostSourceGet).toHaveLength(1)
  expect(readRequests.forumPostSourceGet[0].params).toEqual({
    site_id: 6000005,
    forum_post_id: 7000002
  })
})

test("thread post source reports imported posts without stored wikitext", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto("/forum/t-17768232/national-fog-safety-initiative")
  expect(response?.status()).toBe(200)

  await page
    .locator("#thread-container-posts .pager")
    .first()
    .getByRole("link", { name: "2", exact: true })
    .click()
  await expect(page.locator("#post-7000011")).toBeVisible()
  await page.locator("#post-7000011 > .long > .options a").click()
  const options = page.locator("#post-options-7000011")
  await options.getByRole("link", { name: "View source", exact: true }).click()

  await expect(options.locator(".wj-forum-post-source-unavailable")).toHaveText(
    "Source unavailable for this imported post"
  )
  await expect(options.locator("textarea.wj-forum-post-source")).toHaveCount(0)
})

const threadPath = "/forum/t-17768232/national-fog-safety-initiative"

test("post links open the matching page and follow hash changes in both directions", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const pages: string[] = []
  page.on("request", (request) => {
    const form = new URLSearchParams(request.postData() ?? "")
    if (form.get("moduleName") === "forum/ForumViewThreadPostsModule") {
      pages.push(form.get("pageNo") ?? "")
    }
  })
  await page.goto(`${threadPath}#post-7000011`)
  const posts = page.locator("#thread-container-posts")
  await expect(posts.locator("#post-7000011")).toBeInViewport()
  await expect(posts.locator(".pager-no").first()).toHaveText("page 2 of 2")
  await page.evaluate(() => {
    location.hash = "post-7000002"
  })
  await expect(posts.locator("#post-7000002")).toBeInViewport()
  await page.evaluate(() => {
    location.hash = "post-7000001"
  })
  await expect(posts.locator("#post-7000001")).toBeInViewport()
  expect(pages).toEqual(["2", "1"])
})

test("a missing post leaves the visible page and its fold state intact", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto(`${threadPath}#post-7000002`)
  await expect(page.locator("#post-7000002")).toBeInViewport()
  await page.getByRole("link", { name: "Fold All", exact: true }).click()
  const response = page.waitForResponse("**/ajax-module-connector.php")
  await page.evaluate(() => {
    location.hash = "post-9999999"
  })
  await (await response).finished()
  await expect(page.locator("div.post.folded")).toHaveCount(2)
})
