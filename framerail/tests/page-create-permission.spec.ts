import {
  expect,
  installNativeEventListenerProbe,
  test,
  waitForNativeEventListener,
  waitForSvelteDelegatedHandler
} from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000005",
  "X-Wikijump-Site-Slug": "scp-wiki"
}
const AUTHENTICATED_HEADERS = {
  ...SITE_HEADERS,
  cookie: "wikijump_token=fixture-session-token"
}
const FIXTURE_URL = `http://127.0.0.1:${process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747"}`

const CREATE_DENIED_MESSAGE =
  "Sorry, you can not create a new page in this category. Only members of this site, site administrators and perhaps selected moderators are allowed to do it."

const DENIED_SLUG = "create-permission-denied-probe"

const waitForHydration = async (page: import("./hermetic-playwright").Page) => {
  await page.waitForFunction(() => {
    const element = document.querySelector<HTMLAnchorElement>("#create-it-now-link a")
    if (!element) return false
    return Object.getOwnPropertySymbols(element).some((symbol) => {
      if (symbol.description !== "events") return false
      const handlers = (element as unknown as Record<symbol, { click?: unknown }>)[symbol]
      return typeof handlers?.click === "function"
    })
  })
}

const pageCreateWritesFor = async (
  request: import("./hermetic-playwright").APIRequestContext,
  slug: string
) => {
  const writes = await request
    .get(`${FIXTURE_URL}/last-page-write-requests`)
    .then((response) => response.json())
  return (writes.pageCreate as { params: { slug?: string } }[]).filter(
    (entry) => entry.params.slug === slug
  )
}

test("anonymous Create page on a missing page shows the denial without the editor", async ({
  page,
  request
}) => {
  await request.get(`${FIXTURE_URL}/last-page-write-requests`)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const missingResponse = await page.goto(`/${DENIED_SLUG}`)
  expect(missingResponse?.status()).toBe(404)
  await expect(page.locator("#create-it-now-link")).toHaveText("Create page")

  await waitForSvelteDelegatedHandler(page, "#create-it-now-link a")
  await page.locator("#create-it-now-link a").click()

  await expect(page.getByText(CREATE_DENIED_MESSAGE)).toBeVisible()
  await expect(page).toHaveURL(new RegExp(`/${DENIED_SLUG}$`, "u"))
  await expect(page.locator("textarea.editor-wikitext")).toHaveCount(0)
  await expect(page.locator("input[name='title']")).toHaveCount(0)
  await expect(page.locator(".page-create-header")).toHaveCount(0)
  expect(await pageCreateWritesFor(request, DENIED_SLUG)).toHaveLength(0)
})

test("anonymous direct /edit/true on a missing page renders no editor", async ({
  page,
  request
}) => {
  await request.get(`${FIXTURE_URL}/last-page-write-requests`)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto(`/${DENIED_SLUG}/edit/true`)
  expect(response?.status()).toBe(404)

  await expect(page.getByText(CREATE_DENIED_MESSAGE)).toBeVisible()
  await expect(page.locator("textarea.editor-wikitext")).toHaveCount(0)
  await expect(page.locator("input[name='title']")).toHaveCount(0)
  await expect(page.locator(".page-create-header")).toHaveCount(0)
  await expect(page.locator("#create-it-now-link")).toHaveCount(1)
  expect(await pageCreateWritesFor(request, DENIED_SLUG)).toHaveLength(0)
})

test("hydrated Create link loads the editor after client navigation", async ({
  page
}) => {
  const slug = "create-permission-hydrated-probe"
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto(`/${slug}`)
  expect(response?.status()).toBe(404)
  await expect(page.locator("#create-it-now-link")).toHaveText("Create page")

  await waitForHydration(page)
  await page.locator("#create-it-now-link a").click()

  await expect(page).toHaveURL(new RegExp(`/${slug}/edit/true$`, "u"))
  await expect(page.locator(".wikitext-editor .cm-content")).toBeVisible()
  await expect(page.getByText("Loading editor…")).toHaveCount(0)
})

test("anonymous direct /edit on a missing page renders no editor", async ({
  page,
  request
}) => {
  await request.get(`${FIXTURE_URL}/last-page-write-requests`)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto(`/${DENIED_SLUG}/edit`)
  expect(response?.status()).toBe(404)

  await expect(page.getByText(CREATE_DENIED_MESSAGE)).toBeVisible()
  await expect(page.locator("textarea.editor-wikitext")).toHaveCount(0)
  await expect(page.locator("input[name='title']")).toHaveCount(0)
  expect(await pageCreateWritesFor(request, DENIED_SLUG)).toHaveLength(0)
})

test("anonymous forged create POST on a missing page writes nothing", async ({
  page,
  request
}) => {
  await request.get(`${FIXTURE_URL}/last-page-write-requests`)
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.request.post(`/${DENIED_SLUG}/edit/true?/edit`, {
    headers: SITE_HEADERS,
    form: {
      siteId: "6000005",
      pageId: "0",
      lastRevisionId: "0",
      title: "Forged",
      altTitle: "",
      wikitext: "forged source",
      tags: "",
      comments: "forged"
    }
  })
  expect(response.ok()).toBe(true)
  expect(await response.text()).not.toContain('"type":"success"')
  expect(await pageCreateWritesFor(request, DENIED_SLUG)).toHaveLength(0)
})

test("authorized direct /edit/true on a missing page opens the editor and creates it", async ({
  page,
  request
}) => {
  const slug = "create-permission-authorized-probe"
  await request.get(`${FIXTURE_URL}/last-page-write-requests`)
  await installNativeEventListenerProbe(page)
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const response = await page.goto(`/${slug}/edit/true`)
  expect(response?.status()).toBe(404)

  await expect(page.locator(".wikitext-editor .cm-content")).toBeVisible()
  await expect(page.locator("textarea[name='wikitext']")).toBeHidden()
  await waitForNativeEventListener(page, "#editor", "submit")
  await expect(page.getByText(CREATE_DENIED_MESSAGE)).toHaveCount(0)

  await page.locator("input[name='title']").fill("Authorized create probe")
  await page.locator(".wikitext-editor .cm-content").click()
  await page.keyboard.type("Authorized body")
  await page.getByRole("button", { name: "save", exact: true }).click()

  await expect.poll(async () => (await pageCreateWritesFor(request, slug)).length).toBe(1)
})

test("authorized new-page editor pre-fills the title derived from the slug", async ({
  page,
  request
}) => {
  // Regression for wikijump#3757: the derived-title pre-fill was only wired
  // into EditorPane.svelte, but a missing page's "Create page" flow renders
  // WikiPageError.svelte, whose input[name=title] binds to $editForm.title and
  // was left empty. Exercise the real create flow (link -> missing view ->
  // editor), not just the pure derivation helper.
  // The fixture treats any slug with an `edit` extra as a missing page, so
  // use a dedicated slug via the direct editor route — this renders the
  // WikiPageError.svelte editor surface that the "Create page" link flow also
  // uses. Its name derives to this title via defaultPageTitleFromSlug.
  const slug = "title-prefill-derived-probe"
  await request.get(`${FIXTURE_URL}/last-page-write-requests`)
  await page.setExtraHTTPHeaders(AUTHENTICATED_HEADERS)
  const missing = await page.goto(`/${slug}/edit/true`)
  expect(missing?.status()).toBe(404)

  await expect(page.locator("input[name='title']")).toBeVisible()
  await expect(page.locator("input[name='title']")).toHaveValue(
    "Title Prefill Derived Probe"
  )
})

test("a missing page without a site template shows Wikidot's default state once", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto(`/${DENIED_SLUG}`)
  expect(response?.status()).toBe(404)
  await expect(page.locator("#page-title")).toHaveText("The page does not (yet) exist.")
  await expect(page.locator("#page-content > p[id='404-message']")).toContainText(
    "you want to access does not exist."
  )
  await expect(page.locator("#page-content a")).toHaveCount(1)
  await expect(page.locator("#page-content > :last-child")).toHaveAttribute(
    "id",
    "create-it-now-link"
  )
  await expect(page.locator("#restore-button")).toHaveCount(0)
})

test("a site 404 template replaces the default missing-page state", async ({ page }) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  const response = await page.goto("/site-404-template-probe")
  expect(response?.status()).toBe(404)
  await expect(page.locator("#page-content")).toContainText(
    "Site 404 template for this wiki."
  )
  await expect(page.locator("#create-it-now-link")).toHaveCount(0)
  await expect(page.locator("#page-title")).toHaveCount(0)
})
