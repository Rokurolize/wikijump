import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { describe, mock, test } from "node:test"

import {
  handlePageDraftEvents,
  handlePageEditOpenModule,
  handlePageEditSaveAction
} from "../src/lib/server/ajax-module-connector-edit-lease.ts"
import {
  handleNewPageHelperRequest,
  resolveCanCreateNewPage,
  toWikidotUnixName
} from "../src/lib/server/ajax-module-connector/new-page.ts"
import { WikidotEditLeaseSession } from "../src/lib/wikidot/wikidot-edit-lease.ts"

const root = new URL("../", import.meta.url)
const hooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$app/forms") {
      return {
        url: `data:text/javascript,${encodeURIComponent("export const deserialize = JSON.parse")}`,
        shortCircuit: true
      }
    }
    if (specifier.startsWith("$lib/")) {
      const path = specifier.replace("$lib/", "src/lib/").replace(/\.js$/, ".ts")
      return nextResolve(new URL(path, root).href, context)
    }
    if (/^\.\/[\w-]+$/.test(specifier) && context.parentURL?.includes("/src/")) {
      return nextResolve(`${specifier}.ts`, context)
    }
    return nextResolve(specifier, context)
  }
})
const editLeaseClient =
  await import("../src/routes/(app)/[slug]/[...extra]/edit-lease-client.ts")
hooks.deregister()

const {
  createPageDraftEditLeaseSession,
  createPageEditLeaseSession,
  discardPageDraft,
  getPageDraft,
  postPageEditorAction,
  startEditLeaseTimers,
  synchronizePageDraft
} = editLeaseClient

const SITE_ID = 6000006

const toFields = (record: Record<string, string>) => new Map(Object.entries(record))

const without = (record: Record<string, string>, ...keys: string[]) => {
  const copy = { ...record }
  for (const key of keys) delete copy[key]
  return copy
}

const asJson = async (response: Response) =>
  (await response.json()) as Record<string, unknown>

const jsonOf = async (response: Response | null) => {
  if (response === null) assert.fail("expected an AJAX response")
  return await asJson(response)
}

const captureConsoleError = async <T>(fn: () => Promise<T>) => {
  const original = console.error
  const calls: unknown[][] = []
  console.error = (...args: unknown[]) => {
    calls.push(args)
  }
  try {
    return { value: await fn(), calls }
  } finally {
    console.error = original
  }
}

const deferred = <T>() => {
  let resolve!: (value: T) => void
  let reject!: (error: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

const flushMicrotasks = () => new Promise<void>((resolve) => setTimeout(resolve, 0))

type FetchCall = { url: string; init: RequestInit | undefined; body: unknown }

const installFetch = async <T>(
  handler: (url: string, init: RequestInit | undefined) => Promise<Response>,
  fn: () => Promise<T>
) => {
  const original = globalThis.fetch
  const calls: FetchCall[] = []
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const url =
      typeof input === "string" ? input : input instanceof URL ? input.href : input.url
    let body: unknown
    if (typeof init?.body === "string") body = JSON.parse(init.body)
    calls.push({ url, init, body })
    return await handler(url, init)
  }) as typeof fetch
  try {
    return { value: await fn(), calls }
  } finally {
    globalThis.fetch = original
  }
}

type NewPageOptions = Parameters<typeof handleNewPageHelperRequest>[1]

const callNewPage = (
  record: Record<string, string>,
  options: Partial<NewPageOptions> = {}
) => handleNewPageHelperRequest(toFields(record), options as NewPageOptions)

describe("new-page coverage", () => {
  test("toWikidotUnixName and resolveCanCreateNewPage cover every branch", async () => {
    assert.equal(
      toWikidotUnixName({ pageName: "alpha", categoryName: "_default" }),
      "alpha"
    )
    assert.equal(toWikidotUnixName({ pageName: "alpha", categoryName: "" }), "alpha")
    assert.equal(
      toWikidotUnixName({ pageName: "alpha", categoryName: "scp" }),
      "scp:alpha"
    )
    const truncated = toWikidotUnixName({
      pageName: "x".repeat(80),
      categoryName: "scp"
    })
    assert.equal(truncated.length, 60)
    assert.ok(truncated.startsWith("scp:"))

    assert.equal(await resolveCanCreateNewPage(true), true)
    assert.equal(await resolveCanCreateNewPage(false), false)
    assert.equal(await resolveCanCreateNewPage(undefined), false)
    assert.equal(await resolveCanCreateNewPage(async () => true), true)
    assert.equal(await resolveCanCreateNewPage(async () => false), false)
  })

  test("NewPage helper validates names, escaping, and existing pages", async () => {
    assert.deepEqual(await jsonOf(await callNewPage({})), {
      status: "no_name",
      message: "You should provide a page name"
    })

    const escaped = await callNewPage(
      { pageName: 'a&<b>"c', categoryName: "_default" },
      { pageExists: async (slug) => slug === 'a&<b>"c' }
    )
    assert.deepEqual(await asJson(escaped), {
      status: "page_exists",
      message:
        'The page <em>a&amp;&lt;b&gt;&quot;c</em> already exists. <a href="/a&amp;&lt;b&gt;&quot;c">Jump to it</a> if you wish.'
    })

    const missingExists = await callNewPage({ pageName: "free-page" })
    assert.equal((await asJson(missingExists)).status, "ok")

    const notExisting = await callNewPage(
      { pageName: "free-page" },
      { pageExists: async () => false }
    )
    assert.equal((await asJson(notExisting)).status, "ok")
  })

  test("NewPage helper parses formats, escapes, groups, classes, and flags", async () => {
    const cases: [Record<string, string>, string][] = [
      [{ format: "/^a\\.b$/", pageName: "a.b" }, "ok"],
      [{ format: "/^a\\*b$/", pageName: "a*b" }, "ok"],
      [{ format: "/^(a)\\1$/", pageName: "aa" }, "incorrect_name"],
      [{ format: "/^abc\\/", pageName: "abc" }, "ok"],
      [{ format: "/^(?=a)$/", pageName: "a" }, "incorrect_name"],
      [{ format: "/^(abc)$/", pageName: "abc" }, "ok"],
      [{ format: "/^(abc)+$/", pageName: "abcabc" }, "ok"],
      [{ format: "/^(?:ab)+$/", pageName: "abab" }, "ok"],
      [{ format: "/^(a|b)+$/", pageName: "ab" }, "incorrect_name"],
      [{ format: "/^(a+)+$/", pageName: "aa" }, "incorrect_name"],
      [{ format: "/^a+(bc)+$/", pageName: "abcbc" }, "incorrect_name"],
      [{ format: "/^(abc$/", pageName: "abc" }, "ok"],
      [{ format: "/^(\\1)$/", pageName: "a" }, "incorrect_name"],
      [{ format: "/^[a-z]+$/", pageName: "abc" }, "ok"],
      [{ format: "/^[abc$/", pageName: "a" }, "ok"],
      [{ format: "/*abc$/", pageName: "abc" }, "incorrect_name"],
      [{ format: "/^a+b+$/", pageName: "ab" }, "incorrect_name"],
      [{ format: "/^a)/", pageName: "a" }, "incorrect_name"],
      [{ format: "/", pageName: "anything" }, "ok"],
      [{ format: "abc", pageName: "anything" }, "ok"],
      [{ format: "/^ABC$/i", pageName: "abc" }, "ok"],
      [{ format: "/^ABC$/m", pageName: "ABC" }, "ok"],
      [{ format: "/^ABC$/im", pageName: "abc" }, "ok"],
      [{ format: "/^[a-z]+$/", pageName: "safe-123" }, "incorrect_name"],
      [{ format: "/^(SCP|RP)-[0-9]+$/", pageName: "SCP-173" }, "ok"],
      [{ format: "/^(SCP|RP)-[0-9]+$/", pageName: "XX-173" }, "incorrect_name"],
      [{ format: "/^(a|b)$/", pageName: "a" }, "ok"],
      [{ format: "/^(a|b)c+$/", pageName: "ac" }, "incorrect_name"],
      [{ format: "/^(a|aa)*$/", pageName: "aaaa" }, "incorrect_name"],
      [{ format: "/[z-a]/", pageName: "a" }, "ok"],
      [{ format: `/${"a".repeat(512)}/`, pageName: "a" }, "incorrect_name"],
      [{ format: "/.*/", pageName: "x".repeat(129) }, "incorrect_name"]
    ]
    for (const [record, expected] of cases) {
      const response = await callNewPage(record)
      assert.equal(
        (await asJson(response)).status,
        expected,
        `${JSON.stringify(record.format)} for ${JSON.stringify(record.pageName)}`
      )
    }

    const longNameWithoutFormat = await callNewPage({ pageName: "x".repeat(129) })
    assert.equal((await asJson(longNameWithoutFormat)).status, "ok")
  })

  test("NewPage helper autosaves with permissions, templates, and destinations", async () => {
    const unauthorized = await callNewPage(
      { pageName: "auto", mode: "save-and-go" },
      { canCreateNewPage: async () => false, createNewPage: async () => {} }
    )
    assert.deepEqual(await asJson(unauthorized), {
      status: "no_permission",
      message:
        'Sorry, you can not create a new page in this category. Only members of this site, site administrators and perhaps selected moderators are allowed to do it. <a href="#action:login">Sign in as Wikidot user</a>'
    })

    const unavailable = await callNewPage(
      { pageName: "auto", mode: "save-and-refresh" },
      { canCreateNewPage: true }
    )
    assert.deepEqual(await asJson(unavailable), {
      status: "not_ok",
      message: "NewPage autosave is unavailable"
    })

    const templateWithTags = await callNewPage(
      {
        pageName: "auto",
        mode: "save-and-refresh",
        template: "17",
        tags: "alpha"
      },
      { canCreateNewPage: true, createNewPage: async () => {} }
    )
    assert.deepEqual(await asJson(templateWithTags), {
      status: "not_ok",
      message: "An error occurred while processing the request."
    })

    const created: {
      slug: string
      title: string
      wikitext: string
      tags: string[]
      parentPage: string | null
    }[] = []
    const createNewPage = async (input: {
      slug: string
      title: string
      wikitext: string
      tags: string[]
      parentPage: string | null
    }) => {
      created.push(input)
    }

    const saveAndGo = await callNewPage(
      {
        pageName: "auto-go",
        mode: "save-and-go",
        tags: "  alpha \t beta  ",
        parent: "main",
        goTo: "https://wiki.example.test/go"
      },
      { canCreateNewPage: true, createNewPage }
    )
    assert.deepEqual(await asJson(saveAndGo), {
      status: "ok",
      goToUrl: "https://wiki.example.test/go"
    })
    assert.deepEqual(created[0], {
      slug: "auto-go",
      title: "auto-go",
      wikitext: "",
      tags: ["alpha", "beta"],
      parentPage: "main"
    })

    const saveAndRefresh = await callNewPage(
      {
        pageName: "auto-refresh",
        mode: "save-and-refresh",
        tags: "",
        parent: "",
        goTo: "https://wiki.example.test/ignored"
      },
      { canCreateNewPage: true, createNewPage }
    )
    assert.deepEqual(await asJson(saveAndRefresh), {
      status: "ok",
      goToUrl: "."
    })
    assert.deepEqual(created[1], {
      slug: "auto-refresh",
      title: "auto-refresh",
      wikitext: "",
      tags: [],
      parentPage: ""
    })

    const templateSave = await callNewPage(
      {
        pageName: "auto-template",
        mode: "save-and-go",
        template: "17",
        parent: "main"
      },
      { canCreateNewPage: true, createNewPage }
    )
    assert.deepEqual(await asJson(templateSave), {
      status: "ok",
      goToUrl: "auto-template"
    })
    assert.deepEqual(created[2], {
      slug: "auto-template",
      title: "auto-template",
      wikitext: "",
      tags: [],
      parentPage: ""
    })

    const editRoute = await callNewPage({
      pageName: "edit-template",
      categoryName: "scp",
      mode: "edit",
      template: "42",
      tags: "alpha beta",
      parent: "main"
    })
    assert.deepEqual(await asJson(editRoute), {
      status: "ok",
      unixName: "scp:edit-template",
      pageTitle: "edit-template",
      tags: "alpha beta",
      parentPage: "main",
      templateId: "42"
    })

    const noTemplate = await callNewPage({ pageName: "plain-edit", mode: "view" })
    assert.deepEqual(await asJson(noTemplate), {
      status: "ok",
      unixName: "plain-edit",
      pageTitle: "plain-edit",
      tags: "",
      parentPage: ""
    })
  })
})

type SavePageCallback = NonNullable<
  Parameters<typeof handlePageEditSaveAction>[0]["savePage"]
>
type SavePageInput = Parameters<SavePageCallback>[0]
type DraftOptions = Omit<
  Parameters<typeof handlePageDraftEvents>[0],
  "fields" | "moduleName" | "siteId"
>
type SaveDraftCallback = NonNullable<DraftOptions["savePageDraft"]>
type SaveDraftInput = Parameters<SaveDraftCallback>[0]
type RenewCallback = NonNullable<DraftOptions["renewPageEditLock"]>
type RenewInput = Parameters<RenewCallback>[0]
type RemoveDraftCallback = NonNullable<DraftOptions["removePageDraft"]>
type RemoveDraftInput = Parameters<RemoveDraftCallback>[0]
type ReleaseCallback = NonNullable<DraftOptions["releasePageEditLock"]>
type ReleaseInput = Parameters<ReleaseCallback>[0]
type OpenModuleOptions = Parameters<typeof handlePageEditOpenModule>[0]
type OpenPageEditCallback = NonNullable<OpenModuleOptions["openPageEdit"]>
type OpenPageEditInput = Parameters<OpenPageEditCallback>[0]

const runSave = (record: Record<string, string>, savePage?: SavePageCallback) =>
  handlePageEditSaveAction({
    fields: toFields(record),
    moduleName: record.moduleName,
    siteId: SITE_ID,
    savePage
  })

const runDraft = (record: Record<string, string>, options: DraftOptions = {}) =>
  handlePageDraftEvents({
    fields: toFields(record),
    moduleName: record.moduleName,
    siteId: SITE_ID,
    ...options
  })

const runOpen = (
  record: Record<string, string>,
  openPageEdit?: OpenModuleOptions["openPageEdit"]
) =>
  handlePageEditOpenModule({
    fields: toFields(record),
    moduleName: record.moduleName,
    siteId: SITE_ID,
    openPageEdit
  })

const saveBase = {
  action: "WikiPageAction",
  event: "savePage",
  moduleName: "Empty",
  mode: "page",
  wiki_page: "slug",
  page_id: "42",
  revision_id: "",
  source: "source",
  title: "Title",
  comments: ""
}

describe("ajax-module-connector-edit-lease coverage", () => {
  test("savePage rejects mismatched actions and invalid shapes before saving", async () => {
    const calls: SavePageInput[] = []
    const savePage: SavePageCallback = async (input) => {
      calls.push(input)
      return { outcome: "commit", revisionId: 1, lockRecreated: false }
    }
    assert.equal(
      await handlePageEditSaveAction({
        fields: toFields({ action: "Other", event: "savePage" }),
        moduleName: "Empty",
        siteId: SITE_ID,
        savePage
      }),
      null
    )
    assert.equal(
      await handlePageEditSaveAction({
        fields: toFields({ action: "WikiPageAction", event: "Other" }),
        moduleName: "Empty",
        siteId: SITE_ID,
        savePage
      }),
      null
    )

    const invalid: Record<string, string>[] = [
      { ...saveBase, moduleName: "Other" },
      without(saveBase, "moduleName"),
      without(saveBase, "mode"),
      { ...saveBase, mode: "chapter" },
      { ...saveBase, wiki_page: "" },
      { ...saveBase, wiki_page: "a\0b" },
      { ...saveBase, page_id: "0" },
      { ...saveBase, page_id: "abc" },
      { ...saveBase, mode: "section", section: "01" },
      { ...saveBase, mode: "section" },
      { ...saveBase, section: "1" },
      { ...saveBase, lock_id: "9" },
      { ...saveBase, lock_secret: "secret" },
      { ...saveBase, lock_id: "0", lock_secret: "secret" },
      { ...saveBase, lock_id: "9", lock_secret: "" },
      { ...saveBase, revision_id: "-1" },
      without(saveBase, "source"),
      without(saveBase, "title"),
      without(saveBase, "comments"),
      { ...saveBase, extra: "unsupported" }
    ]
    for (const form of invalid) {
      const response = await runSave(form, savePage)
      assert.deepEqual(await jsonOf(response), { status: "not_ok" }, JSON.stringify(form))
    }

    assert.deepEqual(await jsonOf(await runSave(saveBase)), { status: "not_ok" })
    assert.equal(calls.length, 0)
  })

  test("savePage commits page, section, lock, and non-commit outcomes", async () => {
    const calls: SavePageInput[] = []

    const pageResponse = await runSave(without(saveBase, "page_id"), async (input) => {
      calls.push(input)
      return { outcome: "commit", revisionId: 10, lockRecreated: false }
    })
    assert.deepEqual(await jsonOf(pageResponse), {
      status: "ok",
      timeLeft: 900,
      revisionId: 10
    })
    assert.deepEqual(calls[0], {
      siteId: SITE_ID,
      slug: "slug",
      mode: "page",
      revisionId: "",
      title: "Title",
      wikitext: "source",
      comments: ""
    })
    assert.equal("pageId" in calls[0], false)

    const sectionResponse = await runSave(
      {
        ...saveBase,
        mode: "section",
        section: "0",
        lock_id: "9",
        lock_secret: "secret",
        revision_id: "77"
      },
      async (input) => {
        calls.push(input)
        return { outcome: "commit", revisionId: 11, lockRecreated: true }
      }
    )
    assert.deepEqual(await jsonOf(sectionResponse), {
      status: "ok",
      timeLeft: 900,
      revisionId: 11,
      lockRecreated: true
    })
    assert.deepEqual(calls[1], {
      siteId: SITE_ID,
      pageId: 42,
      slug: "slug",
      mode: "section",
      sectionIndex: 0,
      lockId: 9,
      lockSecret: "secret",
      revisionId: "77",
      title: "Title",
      wikitext: "source",
      comments: ""
    })

    const changed = await runSave(saveBase, async () => ({ outcome: "page_changed" }))
    assert.deepEqual(await jsonOf(changed), {
      status: "ok",
      noLockError: "page_changed",
      nonrecoverable: true
    })

    const otherLocks = await runSave(saveBase, async () => ({ outcome: "other_locks" }))
    assert.deepEqual(await jsonOf(otherLocks), {
      status: "ok",
      noLockError: "other_locks"
    })
  })

  test("savePage maps thrown dependency errors to not_ok", async () => {
    const { value, calls } = await captureConsoleError(() =>
      runSave(saveBase, async () => {
        throw new Error("save failed")
      })
    )
    assert.deepEqual(await jsonOf(value), { status: "not_ok" })
    assert.equal(calls.length, 1)
    assert.equal(calls[0][0], "AJAX savePage action failed")
  })

  test("draft events reject mismatched actions and invalid common shapes", async () => {
    const calls: SaveDraftInput[] = []
    const savePageDraft: SaveDraftCallback = async (input) => {
      calls.push(input)
    }
    assert.equal(
      await handlePageDraftEvents({
        fields: toFields({ action: "Other", event: "synchronize" }),
        moduleName: "Empty",
        siteId: SITE_ID,
        savePageDraft
      }),
      null
    )
    assert.equal(
      await handlePageDraftEvents({
        fields: toFields({ action: "WikiPageAction" }),
        moduleName: "Empty",
        siteId: SITE_ID,
        savePageDraft
      }),
      null
    )
    assert.equal(
      await handlePageDraftEvents({
        fields: toFields({ action: "WikiPageAction", event: "unknown" }),
        moduleName: "Empty",
        siteId: SITE_ID,
        savePageDraft
      }),
      null
    )

    const draftBase = {
      action: "WikiPageAction",
      event: "synchronize",
      moduleName: "Empty",
      mode: "page",
      wiki_page: "draft-page",
      lock_id: "9",
      lock_secret: "secret",
      revision_id: "",
      page_id: "42",
      source: "body",
      title: "Title",
      comments: "comments",
      since_last_input: "0"
    }

    const invalid: Record<string, string>[] = [
      { ...draftBase, moduleName: "Other" },
      { ...draftBase, extra: "unsupported" },
      { ...draftBase, wiki_page: "" },
      { ...draftBase, wiki_page: "a\0b" },
      { ...draftBase, lock_id: "0" },
      without(draftBase, "lock_id"),
      { ...draftBase, page_id: "0" },
      { ...draftBase, page_id: "abc" }
    ]
    for (const form of invalid) {
      const response = await runDraft(form, { savePageDraft })
      assert.deepEqual(await jsonOf(response), { status: "not_ok" }, JSON.stringify(form))
    }
    assert.equal(calls.length, 0)
  })

  test("synchronize saves drafts and maps renewal outcomes", async () => {
    const draftBase = {
      action: "WikiPageAction",
      event: "synchronize",
      moduleName: "Empty",
      mode: "page",
      wiki_page: "draft-page",
      lock_id: "9",
      lock_secret: "secret",
      revision_id: "",
      page_id: "42",
      source: "body",
      title: "Title",
      comments: "comments",
      since_last_input: "0"
    }
    const saves: SaveDraftInput[] = []
    const renewals: RenewInput[] = []

    let response = await runDraft(without(draftBase, "page_id"), {
      savePageDraft: async (input) => {
        saves.push(input)
      }
    })
    assert.deepEqual(await jsonOf(response), { status: "ok", savedDraft: true })
    assert.deepEqual(saves[0], {
      siteId: SITE_ID,
      slug: "draft-page",
      title: "Title",
      wikitext: "body",
      comments: "comments"
    })
    assert.equal("pageId" in saves[0], false)

    saves.length = 0
    response = await runDraft(
      { ...draftBase, revision_id: "55" },
      {
        savePageDraft: async (input) => {
          saves.push(input)
        },
        renewPageEditLock: async (input) => {
          renewals.push(input)
          return { timeLeft: 870, lockRecreated: false }
        }
      }
    )
    assert.deepEqual(await jsonOf(response), {
      status: "ok",
      savedDraft: true,
      timeLeft: 870
    })
    assert.deepEqual(renewals[0], {
      siteId: SITE_ID,
      pageId: 42,
      slug: "draft-page",
      lockId: 9,
      lockSecret: "secret",
      mode: "page"
    })

    renewals.length = 0
    response = await runDraft(without(draftBase, "page_id"), {
      savePageDraft: async () => {},
      renewPageEditLock: async (input) => {
        renewals.push(input)
        return {
          timeLeft: 900,
          lockRecreated: true,
          lockId: 10,
          lockSecret: "new-secret"
        }
      }
    })
    assert.deepEqual(await jsonOf(response), {
      status: "ok",
      lockRecreated: true,
      lockId: 10,
      lockSecret: "new-secret",
      timeLeft: 900
    })
    assert.deepEqual(renewals[0], {
      siteId: SITE_ID,
      slug: "draft-page",
      lockId: 9,
      lockSecret: "secret",
      mode: "page"
    })

    response = await runDraft(draftBase, {
      savePageDraft: async () => {},
      renewPageEditLock: async () => ({ noLockError: "other_locks" })
    })
    assert.deepEqual(await jsonOf(response), { status: "ok", noLockError: "other_locks" })
  })

  test("synchronize fails closed for invalid shapes and missing dependencies", async () => {
    const draftBase = {
      action: "WikiPageAction",
      event: "synchronize",
      moduleName: "Empty",
      mode: "page",
      wiki_page: "draft-page",
      lock_id: "9",
      lock_secret: "secret",
      revision_id: "",
      page_id: "42",
      source: "body",
      title: "Title",
      comments: "comments",
      since_last_input: "0"
    }
    let calls = 0
    const savePageDraft: SaveDraftCallback = async () => {
      calls += 1
    }
    const invalid: Record<string, string>[] = [
      { ...draftBase, mode: "section" },
      without(draftBase, "mode"),
      { ...draftBase, lock_secret: "" },
      without(draftBase, "lock_secret"),
      { ...draftBase, revision_id: "-1" },
      without(draftBase, "source"),
      without(draftBase, "title"),
      without(draftBase, "comments"),
      { ...draftBase, since_last_input: "-1" },
      without(draftBase, "since_last_input")
    ]
    for (const form of invalid) {
      const response = await runDraft(form, { savePageDraft })
      assert.deepEqual(await jsonOf(response), { status: "not_ok" }, JSON.stringify(form))
    }
    assert.deepEqual(await jsonOf(await runDraft(draftBase)), { status: "not_ok" })
    assert.equal(calls, 0)
  })

  test("checkDraftExists passes page ids only when present", async () => {
    const existsBase = {
      action: "WikiPageAction",
      event: "checkDraftExists",
      moduleName: "Empty",
      wiki_page: "draft-page",
      lock_id: "9",
      page_id: "42",
      title: "Title",
      source: "body"
    }
    assert.deepEqual(
      await jsonOf(
        await runDraft(without(existsBase, "title"), {
          pageDraftExists: async () => true
        })
      ),
      { status: "not_ok" }
    )
    assert.deepEqual(
      await jsonOf(
        await runDraft(without(existsBase, "source"), {
          pageDraftExists: async () => true
        })
      ),
      { status: "not_ok" }
    )
    assert.deepEqual(await jsonOf(await runDraft(existsBase)), { status: "not_ok" })

    const inputs: { siteId: number; pageId?: number; slug: string }[] = []
    const withPage = await runDraft(existsBase, {
      pageDraftExists: async (input) => {
        inputs.push(input)
        return true
      }
    })
    assert.deepEqual(await jsonOf(withPage), { status: "ok", draftExists: true })
    assert.deepEqual(inputs[0], { siteId: SITE_ID, pageId: 42, slug: "draft-page" })

    const withoutPage = await runDraft(without(existsBase, "page_id"), {
      pageDraftExists: async (input) => {
        inputs.push(input)
        return false
      }
    })
    assert.deepEqual(await jsonOf(withoutPage), { status: "ok", draftExists: false })
    assert.deepEqual(inputs[1], { siteId: SITE_ID, slug: "draft-page" })
    assert.equal("pageId" in inputs[1], false)
  })

  test("removePageEditLock validates secrets and leave_draft and dispatches releases", async () => {
    const removeBase = {
      action: "WikiPageAction",
      event: "removePageEditLock",
      moduleName: "Empty",
      wiki_page: "draft-page",
      lock_id: "9",
      lock_secret: "secret",
      page_id: "42",
      leave_draft: "true"
    }
    const invalid: Record<string, string>[] = [
      { ...removeBase, lock_secret: "" },
      without(removeBase, "lock_secret"),
      { ...removeBase, leave_draft: "maybe" },
      without(removeBase, "leave_draft"),
      { ...removeBase, leave_draft: "false" },
      { ...removeBase, comments: "unsupported" }
    ]
    for (const form of invalid) {
      assert.deepEqual(await jsonOf(await runDraft(form)), { status: "not_ok" })
    }

    const removals: RemoveDraftInput[] = []
    const releases: ReleaseInput[] = []
    let response = await runDraft(
      { ...without(removeBase, "page_id"), leave_draft: "false" },
      {
        removePageDraft: async (input) => {
          removals.push(input)
        }
      }
    )
    assert.deepEqual(await jsonOf(response), { status: "ok" })
    assert.deepEqual(removals[0], { siteId: SITE_ID, slug: "draft-page" })
    assert.equal("pageId" in removals[0], false)

    removals.length = 0
    releases.length = 0
    response = await runDraft(without(removeBase, "page_id"), {
      removePageDraft: async (input) => {
        removals.push(input)
      },
      releasePageEditLock: async (input) => {
        releases.push(input)
      }
    })
    assert.deepEqual(await jsonOf(response), { status: "ok" })
    assert.equal(removals.length, 0)
    assert.deepEqual(releases[0], {
      siteId: SITE_ID,
      slug: "draft-page",
      lockId: 9,
      lockSecret: "secret"
    })
    assert.equal("pageId" in releases[0], false)

    removals.length = 0
    releases.length = 0
    response = await runDraft(
      { ...removeBase, leave_draft: "false" },
      {
        removePageDraft: async (input) => {
          removals.push(input)
        },
        releasePageEditLock: async (input) => {
          releases.push(input)
        }
      }
    )
    assert.deepEqual(await jsonOf(response), { status: "ok" })
    assert.deepEqual(removals[0], { siteId: SITE_ID, pageId: 42, slug: "draft-page" })
    assert.deepEqual(releases[0], {
      siteId: SITE_ID,
      pageId: 42,
      slug: "draft-page",
      lockId: 9,
      lockSecret: "secret"
    })
  })

  test("draft events map thrown dependency errors to not_ok", async () => {
    const draftBase = {
      action: "WikiPageAction",
      event: "synchronize",
      moduleName: "Empty",
      mode: "page",
      wiki_page: "draft-page",
      lock_id: "9",
      lock_secret: "secret",
      revision_id: "",
      page_id: "42",
      source: "body",
      title: "Title",
      comments: "comments",
      since_last_input: "0"
    }
    const { value, calls } = await captureConsoleError(() =>
      runDraft(draftBase, {
        savePageDraft: async () => {
          throw new Error("draft failed")
        }
      })
    )
    assert.deepEqual(await jsonOf(value), { status: "not_ok" })
    assert.equal(calls.length, 1)
    assert.equal(calls[0][0], "AJAX page draft synchronize failed")
  })

  test("PageEditModule rejects wrong modules, missing dependencies, and invalid shapes", async () => {
    let calls = 0
    const openPageEdit: OpenPageEditCallback = async () => {
      calls += 1
      return { granted: true, timeLeft: 1 }
    }
    assert.equal(
      await handlePageEditOpenModule({
        fields: toFields({ page_id: "42", wiki_page: "page", mode: "page" }),
        moduleName: "other/Module",
        siteId: SITE_ID,
        openPageEdit
      }),
      null
    )
    assert.equal(
      await handlePageEditOpenModule({
        fields: toFields({ page_id: "42", wiki_page: "page", mode: "page" }),
        moduleName: undefined,
        siteId: SITE_ID,
        openPageEdit
      }),
      null
    )

    const openBase = {
      moduleName: "edit/PageEditModule",
      page_id: "42",
      wiki_page: "page",
      mode: "page"
    }
    const missingDependency = await runOpen(openBase)
    assert.deepEqual(await jsonOf(missingDependency), {
      status: "not_ok",
      message: "Unsupported AJAX module: edit/PageEditModule"
    })

    const invalid: Record<string, string>[] = [
      { ...openBase, extra: "unsupported" },
      without(openBase, "page_id"),
      { ...openBase, page_id: "0" },
      { ...openBase, page_id: "01" },
      { ...openBase, page_id: "abc" },
      { ...openBase, wiki_page: "" },
      { ...openBase, wiki_page: "a\0b" },
      without(openBase, "mode"),
      { ...openBase, mode: "chapter" },
      { ...openBase, mode: "section" },
      { ...openBase, section: "1" },
      { ...openBase, mode: "section", section: "01" },
      { ...openBase, force_lock: "please" }
    ]
    for (const form of invalid) {
      const response = await runOpen(form, openPageEdit)
      assert.deepEqual(await jsonOf(response), {
        status: "not_ok",
        message: "Unsupported AJAX module shape: edit/PageEditModule"
      })
    }
    assert.equal(calls, 0)
  })

  test("PageEditModule grants page, section, and append edit forms with metadata", async () => {
    const openBase = {
      moduleName: "edit/PageEditModule",
      page_id: "42",
      wiki_page: "page",
      mode: "page"
    }
    const calls: OpenPageEditInput[] = []
    const pageResponse = await runOpen(
      { ...openBase, callbackIndex: "5" },
      async (input) => {
        calls.push(input)
        return {
          granted: true,
          lockId: 11,
          lockSecret: "secret",
          baseRevisionId: null,
          timeLeft: 900,
          source: '<&>"'
        }
      }
    )
    const pageBody = await jsonOf(pageResponse)
    assert.equal(pageBody.status, "ok")
    assert.equal(pageBody.mode, "page")
    assert.equal(pageBody.lock_id, 11)
    assert.equal(pageBody.lock_secret, "secret")
    assert.equal(pageBody.page_revision_id, null)
    assert.equal(pageBody.timeLeft, 900)
    assert.equal(pageBody.callbackIndex, "5")
    assert.deepEqual(pageBody.cssInclude, [])
    assert.equal((pageBody.jsInclude as string[]).length, 1)
    assert.ok((pageBody.jsInclude as string[])[0].endsWith("edit/PageEditModule.js"))
    assert.ok(String(pageBody.body).includes("&lt;&amp;&gt;&quot;"))
    assert.deepEqual(calls[0], {
      siteId: SITE_ID,
      pageId: 42,
      slug: "page",
      mode: "page",
      force: false
    })

    calls.length = 0
    const sectionResponse = await runOpen(
      { ...openBase, mode: "section", section: "0", force_lock: "yes" },
      async (input) => {
        calls.push(input)
        return {
          granted: true,
          lockId: 12,
          lockSecret: "section-secret",
          baseRevisionId: 7,
          timeLeft: 880,
          rangeStart: 3,
          rangeEnd: 5
        }
      }
    )
    const sectionBody = await jsonOf(sectionResponse)
    assert.equal(sectionBody.mode, "section")
    assert.equal(sectionBody.section, 0)
    assert.equal(sectionBody.rangeStart, 3)
    assert.equal(sectionBody.rangeEnd, 5)
    assert.equal(sectionBody.page_revision_id, 7)
    assert.equal(sectionBody.callbackIndex, null)
    assert.ok(String(sectionBody.body).includes('id="edit-page-textarea"'))
    assert.ok(String(sectionBody.body).includes("></textarea>"))
    assert.deepEqual(calls[0], {
      siteId: SITE_ID,
      pageId: 42,
      slug: "page",
      mode: "section",
      sectionIndex: 0,
      force: true
    })

    const appendResponse = await runOpen({ ...openBase, mode: "append" }, async () => ({
      granted: true,
      lockId: 13,
      lockSecret: "append-secret",
      timeLeft: 860,
      source: "append"
    }))
    const appendBody = await jsonOf(appendResponse)
    assert.equal(appendBody.mode, "append")
    assert.equal(appendBody.page_revision_id, null)
    assert.equal(appendBody.section, undefined)
  })

  test("PageEditModule reports conflicts and empty conflict bodies", async () => {
    const withConflicts = await runOpen(
      {
        moduleName: "edit/PageEditModule",
        page_id: "42",
        wiki_page: "page",
        mode: "section",
        section: "2"
      },
      async () => ({
        granted: false,
        timeLeft: 700,
        rangeStart: 1,
        rangeEnd: 2,
        conflicts: [
          { userId: 55, mode: "page", secondsRemaining: 700 },
          { userId: 66, mode: "section", sectionIndex: 2, secondsRemaining: 500 }
        ]
      })
    )
    const withBody = await jsonOf(withConflicts)
    assert.equal(withBody.status, "ok")
    assert.equal(withBody.mode, "section")
    assert.equal(withBody.section, 2)
    assert.equal(withBody.rangeStart, 1)
    assert.equal(withBody.rangeEnd, 2)
    assert.equal(withBody.locked, true)
    assert.equal(withBody.timeLeft, 700)
    assert.equal(withBody.lock_id, undefined)
    assert.ok(String(withBody.body).includes("Page lock conflict"))
    assert.ok(String(withBody.body).includes("user 55"))
    assert.ok(String(withBody.body).includes("user 66"))

    const empty = await runOpen(
      {
        moduleName: "edit/PageEditModule",
        page_id: "42",
        wiki_page: "page",
        mode: "page"
      },
      async () => ({ granted: false, timeLeft: 300 })
    )
    const emptyBody = await jsonOf(empty)
    assert.equal(emptyBody.locked, true)
    assert.equal(String(emptyBody.body).includes("Locked by"), false)
  })

  test("PageEditModule maps thrown errors to not_ok with metadata", async () => {
    const { value, calls } = await captureConsoleError(() =>
      runOpen(
        {
          moduleName: "edit/PageEditModule",
          page_id: "42",
          wiki_page: "page",
          mode: "page",
          callbackIndex: "8"
        },
        async () => {
          throw new Error("render failed")
        }
      )
    )
    const body = await jsonOf(value)
    assert.equal(body.status, "not_ok")
    assert.equal(body.body, "")
    assert.equal(body.callbackIndex, "8")
    assert.equal(calls.length, 1)
    assert.equal(calls[0][0], "AJAX PageEditModule rendering failed")
  })
})

describe("edit-lease-client coverage", () => {
  test("postPageEditorAction returns success data, forwards signals, and maps failures", async () => {
    const signal = new AbortController().signal
    const payload = { mode: "page", sectionIndex: null }
    const success = await installFetch(
      async () => Response.json({ type: "success", data: { res: { ok: true } } }),
      () => postPageEditorAction("editLockAcquire", payload, signal)
    )
    assert.deepEqual(success.value, { ok: true })
    assert.equal(success.calls.length, 1)
    assert.equal(success.calls[0].url, "?/editLockAcquire")
    assert.equal(success.calls[0].init?.method, "POST")
    assert.equal(success.calls[0].init?.body, JSON.stringify(payload))
    assert.equal(success.calls[0].init?.signal, signal)

    const failed = await installFetch(
      async () =>
        Response.json({
          type: "failure",
          status: 403,
          data: { message: "Forbidden", code: 4304 }
        }),
      async () => {
        await assert.rejects(
          postPageEditorAction("editLockRenew", { lockId: 1 }),
          (error) => {
            const typed = error as Error & { code?: number; status?: number }
            assert.equal(typed.message, "Forbidden")
            assert.equal(typed.code, 4304)
            assert.equal(typed.status, 403)
            return true
          }
        )
        return "rejected"
      }
    )
    assert.equal(failed.value, "rejected")

    for (const result of [
      { type: "success", data: null },
      { type: "success" },
      { type: "failure", data: null },
      { type: "failure" },
      { type: "redirect", location: "/" },
      { type: "error", error: { message: "boom" } }
    ]) {
      const generic = await installFetch(
        async () => Response.json(result),
        async () => {
          await assert.rejects(postPageEditorAction("editLockRelease", {}), {
            message: "The edit lock request failed."
          })
          return true
        }
      )
      assert.equal(generic.value, true)
    }
  })

  test("createPageEditLeaseSession acquires, renews, and releases through actions", async () => {
    const requests: { url: string; body: Record<string, unknown> }[] = []
    const { value } = await installFetch(
      async (url, init) => {
        const body = JSON.parse(String(init?.body ?? "{}")) as Record<string, unknown>
        requests.push({ url, body })
        if (url === "?/editLockAcquire") {
          return Response.json({
            type: "success",
            data: {
              res: {
                grant: {
                  lock_id: 21,
                  lock_secret: "secret-a",
                  base_revision_id: 5,
                  expires_at: "2030-01-01T00:00:00.000Z"
                },
                conflicts: []
              }
            }
          })
        }
        if (url === "?/editLockRenew") {
          return Response.json({
            type: "success",
            data: {
              res: {
                lock_id: 21,
                lock_secret: "secret-b",
                base_revision_id: 6,
                expires_at: "2030-01-01T00:15:00.000Z"
              }
            }
          })
        }
        if (url === "?/editLockRelease") {
          return Response.json({ type: "success", data: { res: true } })
        }
        throw new Error(`unexpected ${url}`)
      },
      async () => {
        const session = createPageEditLeaseSession()
        assert.ok(session instanceof WikidotEditLeaseSession)
        assert.equal(await session.open("section", 2), "held")
        assert.equal(await session.renew(), true)
        await session.close()
        return true
      }
    )
    assert.equal(value, true)
    assert.deepEqual(requests, [
      { url: "?/editLockAcquire", body: { mode: "section", sectionIndex: 2 } },
      {
        url: "?/editLockRenew",
        body: { lockId: 21, lockSecret: "secret-a", mode: "section", sectionIndex: 2 }
      },
      { url: "?/editLockRelease", body: { lockId: 21, lockSecret: "secret-b" } }
    ])
  })

  test("createPageDraftEditLeaseSession renews with draft payloads and section coordinates", async () => {
    const requests: { url: string; body: Record<string, unknown> }[] = []
    const { value } = await installFetch(
      async (url, init) => {
        const body = JSON.parse(String(init?.body ?? "{}")) as Record<string, unknown>
        requests.push({ url, body })
        if (url === "?/editLockAcquire") {
          return Response.json({
            type: "success",
            data: {
              res: {
                grant: {
                  lock_id: 31,
                  lock_secret: "draft-a",
                  base_revision_id: 4,
                  expires_at: "2030-01-01T00:00:00.000Z"
                },
                conflicts: []
              }
            }
          })
        }
        if (url === "?/editDraftSynchronize") {
          return Response.json({
            type: "success",
            data: {
              res: {
                lock_id: 31,
                lock_secret: "draft-b",
                base_revision_id: 5,
                expires_at: "2030-01-01T00:15:00.000Z"
              }
            }
          })
        }
        if (url === "?/editLockRelease") {
          return Response.json({ type: "success", data: { res: true } })
        }
        throw new Error(`unexpected ${url}`)
      },
      async () => {
        const sectionSession = createPageDraftEditLeaseSession(() => ({
          pageId: 77,
          title: "Title",
          wikitext: "Body",
          comments: "C"
        }))
        assert.equal(await sectionSession.open("section", 4), "held")
        assert.equal(await sectionSession.renew(), true)
        await sectionSession.close()

        const pageSession = createPageDraftEditLeaseSession(() => ({
          title: "Title 2",
          wikitext: "Body 2",
          comments: ""
        }))
        assert.equal(await pageSession.open("page", undefined), "held")
        assert.equal(await pageSession.renew(), true)
        await pageSession.close()
        return true
      }
    )
    assert.equal(value, true)
    assert.equal(requests.length, 6)
    assert.deepEqual(requests[0], {
      url: "?/editLockAcquire",
      body: { mode: "section", sectionIndex: 4 }
    })
    assert.deepEqual(requests[1], {
      url: "?/editDraftSynchronize",
      body: {
        pageId: 77,
        title: "Title",
        wikitext: "Body",
        comments: "C",
        lockId: 31,
        lockSecret: "draft-a",
        mode: "section",
        sectionIndex: 4
      }
    })
    assert.deepEqual(requests[2], {
      url: "?/editLockRelease",
      body: { lockId: 31, lockSecret: "draft-b" }
    })
    assert.deepEqual(requests[3], {
      url: "?/editLockAcquire",
      body: { mode: "page", sectionIndex: null }
    })
    assert.deepEqual(requests[4], {
      url: "?/editDraftSynchronize",
      body: {
        title: "Title 2",
        wikitext: "Body 2",
        comments: "",
        lockId: 31,
        lockSecret: "draft-a",
        mode: "page",
        sectionIndex: null
      }
    })
    assert.deepEqual(requests[5], {
      url: "?/editLockRelease",
      body: { lockId: 31, lockSecret: "draft-b" }
    })
  })

  test("page draft helpers post typed action payloads with optional page ids", async () => {
    const { value } = await installFetch(
      async (url, init) => {
        const body = JSON.parse(String(init?.body ?? "{}")) as Record<string, unknown>
        if (url === "?/editDraftGet" && body.pageId === 9) {
          return Response.json({
            type: "success",
            data: {
              res: { slug: "draft", title: "Title", wikitext: "Body", comments: "" }
            }
          })
        }
        if (url === "?/editDraftGet") {
          return Response.json({ type: "success", data: { res: null } })
        }
        return Response.json({ type: "success", data: { res: true } })
      },
      async () => {
        const synchronized = await synchronizePageDraft({
          pageId: 5,
          title: "Title",
          wikitext: "Body",
          comments: "C"
        })
        const synchronizedWithoutPage = await synchronizePageDraft({
          title: "Title 2",
          wikitext: "Body 2",
          comments: ""
        })
        const draftWithPage = await getPageDraft(9)
        const draftWithoutPage = await getPageDraft(undefined)
        const discardedWithPage = await discardPageDraft(9)
        const discardedWithoutPage = await discardPageDraft(undefined)
        return {
          synchronized,
          synchronizedWithoutPage,
          draftWithPage,
          draftWithoutPage,
          discardedWithPage,
          discardedWithoutPage
        }
      }
    )
    assert.deepEqual(value, {
      synchronized: true,
      synchronizedWithoutPage: true,
      draftWithPage: { slug: "draft", title: "Title", wikitext: "Body", comments: "" },
      draftWithoutPage: null,
      discardedWithPage: true,
      discardedWithoutPage: true
    })
  })

  test("page draft helper request bodies include mode and optional page ids", async () => {
    const requests: { url: string; body: Record<string, unknown> }[] = []
    await installFetch(
      async (url, init) => {
        const body = JSON.parse(String(init?.body ?? "{}")) as Record<string, unknown>
        requests.push({ url, body })
        return Response.json({ type: "success", data: { res: true } })
      },
      async () => {
        await synchronizePageDraft({
          pageId: 5,
          title: "Title",
          wikitext: "Body",
          comments: "C"
        })
        await synchronizePageDraft({ title: "Title 2", wikitext: "Body 2", comments: "" })
        await getPageDraft(9)
        await getPageDraft(undefined)
        await discardPageDraft(9)
        await discardPageDraft(undefined)
      }
    )
    assert.deepEqual(requests, [
      {
        url: "?/editDraftSynchronize",
        body: {
          pageId: 5,
          title: "Title",
          wikitext: "Body",
          comments: "C",
          mode: "page",
          sectionIndex: null
        }
      },
      {
        url: "?/editDraftSynchronize",
        body: {
          title: "Title 2",
          wikitext: "Body 2",
          comments: "",
          mode: "page",
          sectionIndex: null
        }
      },
      { url: "?/editDraftGet", body: { pageId: 9 } },
      { url: "?/editDraftGet", body: {} },
      { url: "?/editDraftDiscard", body: { pageId: 9 } },
      { url: "?/editDraftDiscard", body: {} }
    ])
  })

  test("startEditLeaseTimers syncs ticks and renews only at held minute boundaries", async () => {
    mock.timers.enable({ apis: ["setInterval"] })
    try {
      let syncs = 0
      let renews = 0
      const session = {
        status: "held",
        renew: async () => {
          renews += 1
          return true
        }
      }
      const stop = startEditLeaseTimers(session as never, () => {
        syncs += 1
      })
      mock.timers.tick(1_000)
      assert.equal(syncs, 1)
      assert.equal(renews, 0)
      mock.timers.tick(59_000)
      assert.equal(syncs, 60)
      assert.equal(renews, 1)
      await flushMicrotasks()
      assert.equal(syncs, 61)
      session.status = "conflict"
      mock.timers.tick(60_000)
      assert.equal(renews, 1)
      assert.equal(syncs, 121)
      stop()
      mock.timers.tick(60_000)
      assert.equal(syncs, 121)
    } finally {
      mock.timers.reset()
    }
  })

  test("startEditLeaseTimers suppresses overlapping renewals and settles rejections", async () => {
    mock.timers.enable({ apis: ["setInterval"] })
    const first = deferred<boolean>()
    const second = deferred<boolean>()
    let renewCalls = 0
    let syncs = 0
    try {
      const stop = startEditLeaseTimers(
        { status: "held" } as never,
        () => {
          syncs += 1
        },
        async () => {
          renewCalls += 1
          return renewCalls === 1 ? first.promise : second.promise
        }
      )
      mock.timers.tick(60_000)
      assert.equal(renewCalls, 1)
      assert.equal(syncs, 60)
      mock.timers.tick(60_000)
      assert.equal(renewCalls, 1)
      assert.equal(syncs, 120)
      first.reject(new Error("transient"))
      await flushMicrotasks()
      assert.equal(syncs, 121)
      mock.timers.tick(60_000)
      assert.equal(renewCalls, 2)
      assert.equal(syncs, 181)
      second.resolve(true)
      await flushMicrotasks()
      assert.equal(syncs, 182)
      stop()
      mock.timers.tick(60_000)
      assert.equal(renewCalls, 2)
    } finally {
      mock.timers.reset()
    }
  })
})
