import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

import { compile } from "svelte/compiler"

import {
  loadForumCategoryRoute,
  loadForumStartRoute,
  loadForumThreadRoute
} from "../src/lib/server/forum-routes.ts"

const routeEvent = (params: Record<string, string | undefined>) => ({
  params,
  request: new Request("http://scp-wiki.local/forum/start", {
    headers: {
      "x-wikijump-site-id": "6000006",
      "x-wikijump-site-slug": "scp-wiki"
    }
  }),
  cookies: { get: () => undefined }
})

type ForumCall = [
  number,
  string,
  Record<string, string>,
  { siteId: number; sessionToken: string | undefined }
]

const dependencies = (
  calls: ForumCall[],
  response: {
    status: string
    body: string
    js_include?: string[]
    category_title?: string | null
    thread_title?: string | null
  } = {
    status: "ok",
    body: "<div>forum</div>"
  }
) => ({
  loadSiteInfo: () => ({ siteId: 6000006 }),
  wikidotForumModule: async (
    siteId: number,
    moduleName: string,
    parameters: Record<string, string>,
    requestContext: { siteId: number; sessionToken: string | undefined }
  ) => {
    calls.push([siteId, moduleName, parameters, requestContext])
    return response
  }
})

test("forum route loads use the exact sealed read-only module requests", async () => {
  const calls: ForumCall[] = []

  assert.deepEqual(
    await loadForumStartRoute(routeEvent({ extra: undefined }), dependencies(calls)),
    { body: "<div>forum</div>" }
  )
  assert.deepEqual(
    await loadForumStartRoute(routeEvent({ extra: "hidden/show" }), dependencies(calls)),
    { body: "<div>forum</div>" }
  )
  assert.deepEqual(
    await loadForumCategoryRoute(
      routeEvent({ category: "8503559", name: "open-topic" }),
      dependencies(calls)
    ),
    { body: "<div>forum</div>" }
  )

  const jsInclude = ["https://static.example/ForumViewThreadModule.js"]
  const threadBody =
    '<div class="forum-thread-box">complete</div><script type="text/javascript">WIKIDOT.forumThreadId = 18029831;</script>'
  assert.deepEqual(
    await loadForumThreadRoute(
      routeEvent({ thread: "18029831", name: "codex-smoke-thread" }),
      dependencies(calls, {
        status: "ok",
        body: threadBody,
        js_include: jsInclude
      })
    ),
    { body: '<div class="forum-thread-box">complete</div>', forumThreadId: 18029831 }
  )

  assert.deepEqual(
    calls.map(([, moduleName, parameters]) => [moduleName, parameters]),
    [
      ["forum/ForumStartModule", {}],
      ["forum/ForumStartModule", { hidden: "true" }],
      ["forum/ForumViewCategoryModule", { c: "8503559", p: "1" }],
      ["forum/ForumViewThreadModule", { t: "18029831" }]
    ]
  )
})

test("ForumStart suffixes select hidden mode from the first segment only", async () => {
  const calls: ForumCall[] = []
  const deps = dependencies(calls)
  const cases: [string | undefined, Record<string, string>][] = [
    [undefined, {}],
    ["hidden/show", { hidden: "true" }],
    ["hidden/hide", { hidden: "true" }],
    ["hidden/false", { hidden: "true" }],
    ["hidden/show/extra", { hidden: "true" }],
    ["garbage", {}],
    ["garbage/extra", {}]
  ]

  for (const [extra] of cases) {
    assert.deepEqual(await loadForumStartRoute(routeEvent({ extra }), deps), {
      body: "<div>forum</div>"
    })
  }

  assert.deepEqual(
    calls.map(([, moduleName, parameters]) => [moduleName, parameters]),
    cases.map(([, parameters]) => ["forum/ForumStartModule", parameters])
  )
  assert.ok(
    calls.every(
      ([, , parameters]) =>
        JSON.stringify(parameters) === "{}" ||
        JSON.stringify(parameters) === '{"hidden":"true"}'
    )
  )
})

test("forum routes show the disabled state from the module response", async () => {
  const calls: ForumCall[] = []
  const disabled = {
    status: "forum_disabled",
    body: "",
    js_include: []
  }
  const expected = {
    body: '<div class="error-block">Forums are disabled on this site.</div>'
  }
  assert.deepEqual(
    await loadForumStartRoute(
      routeEvent({ extra: undefined }),
      dependencies(calls, disabled)
    ),
    expected
  )
  assert.deepEqual(
    await loadForumCategoryRoute(
      routeEvent({ category: "8503559", name: "open-topic" }),
      dependencies(calls, disabled)
    ),
    expected
  )
  assert.deepEqual(
    await loadForumThreadRoute(
      routeEvent({ thread: "18029831", name: "codex-smoke-thread" }),
      dependencies(calls, disabled)
    ),
    { ...expected, forumThreadId: null }
  )
})

test("forum thread route refuses a mismatched legacy thread-id script", async () => {
  const calls: ForumCall[] = []
  await assert.rejects(
    loadForumThreadRoute(
      routeEvent({ thread: "18029831", name: "codex-smoke-thread" }),
      dependencies(calls, {
        status: "ok",
        body: '<div class="forum-thread-box">complete</div><script type="text/javascript">WIKIDOT.forumThreadId = 18029832;</script>'
      })
    ),
    /exact trusted thread ID script/u
  )
})

test("bare and slugged forum routes resolve while invalid suffixes stay 404", async () => {
  const calls: ForumCall[] = []
  const threadBody =
    '<div class="forum-thread-box">complete</div><script type="text/javascript">WIKIDOT.forumThreadId = 17768232;</script>'
  const deps = dependencies(calls, { status: "ok", body: threadBody })

  for (const name of [undefined, "", "national-fog-safety-initiative"]) {
    assert.deepEqual(
      await loadForumThreadRoute(routeEvent({ thread: "17768232", name }), deps),
      { body: '<div class="forum-thread-box">complete</div>', forumThreadId: 17768232 }
    )
  }
  assert.deepEqual(
    await loadForumCategoryRoute(
      routeEvent({ category: "50742", name: undefined }),
      deps
    ),
    { body: threadBody }
  )
  assert.deepEqual(
    await loadForumCategoryRoute(routeEvent({ category: "50742", name: "" }), deps),
    { body: threadBody }
  )
  assert.deepEqual(
    calls.map(([, moduleName, parameters]) => [moduleName, parameters]),
    [
      ["forum/ForumViewThreadModule", { t: "17768232" }],
      ["forum/ForumViewThreadModule", { t: "17768232" }],
      ["forum/ForumViewThreadModule", { t: "17768232" }],
      ["forum/ForumViewCategoryModule", { c: "50742", p: "1" }],
      ["forum/ForumViewCategoryModule", { c: "50742", p: "1" }]
    ]
  )

  calls.length = 0
  for (const run of [
    () =>
      loadForumThreadRoute(routeEvent({ thread: "17768232", name: "bad/extra" }), deps),
    () =>
      loadForumCategoryRoute(
        routeEvent({ category: "8503559", name: "open-topic/sort/start" }),
        deps
      ),
    () => loadForumThreadRoute(routeEvent({ thread: undefined, name: "" }), deps)
  ]) {
    await assert.rejects(
      run,
      (error) =>
        typeof error === "object" &&
        error !== null &&
        Reflect.get(error, "status") === 404
    )
  }
  assert.deepEqual(calls, [])
})

test("unobserved forum suffixes terminate at the public 404 boundary", async () => {
  const calls: ForumCall[] = []
  const deps = dependencies(calls)
  for (const run of [
    () =>
      loadForumCategoryRoute(
        routeEvent({ category: "8503559", name: "open-topic/sort/start" }),
        deps
      ),
    () =>
      loadForumThreadRoute(
        routeEvent({ thread: "18029831", name: "codex-smoke-thread/extra" }),
        deps
      )
  ]) {
    await assert.rejects(
      run,
      (error) =>
        typeof error === "object" &&
        error !== null &&
        Reflect.get(error, "status") === 404
    )
  }
  assert.deepEqual(calls, [])
})

test("the observed category pager suffix reaches the exact AMC page", async () => {
  const calls: ForumCall[] = []
  await loadForumCategoryRoute(
    routeEvent({ category: "1113520", name: "p/12" }),
    dependencies(calls)
  )
  assert.deepEqual(
    calls.map(([, moduleName, parameters]) => [moduleName, parameters]),
    [["forum/ForumViewCategoryModule", { c: "1113520", p: "12" }]]
  )
})

test("forum routes pass stored titles and ignore rendered names", async () => {
  const calls: ForumCall[] = []
  const scraped =
    '<div class="forum-breadcrumbs">Forum &raquo; Site News / per-page-discussions</div>'
  assert.deepEqual(
    await loadForumCategoryRoute(
      routeEvent({ category: "50742", name: "per-page-discussions" }),
      dependencies(calls, {
        status: "ok",
        body: scraped,
        category_title: "Per page & discussions"
      })
    ),
    {
      body: scraped,
      forumCategoryTitle: "Per page & discussions"
    }
  )
  assert.deepEqual(
    await loadForumCategoryRoute(
      routeEvent({ category: "999999999", name: "missing" }),
      dependencies(calls, {
        status: "no_category",
        body: "",
        category_title: "Per page discussions"
      })
    ),
    {
      body: '<div class="error-block">Requested forum category does not exist.</div>'
    }
  )

  const threadBody =
    '<div class="title">national-fog-safety-initiative</div><script type="text/javascript">WIKIDOT.forumThreadId = 17768232;</script>'
  assert.deepEqual(
    await loadForumThreadRoute(
      routeEvent({ thread: "17768232", name: "scp-9506" }),
      dependencies(calls, {
        status: "ok",
        body: threadBody,
        thread_title: "National Fog & Safety"
      })
    ),
    {
      body: '<div class="title">national-fog-safety-initiative</div>',
      forumThreadId: 17768232,
      forumThreadTitle: "National Fog & Safety"
    }
  )
  assert.deepEqual(
    await loadForumThreadRoute(
      routeEvent({ thread: "999999999", name: "missing-thread" }),
      dependencies(calls, {
        status: "no_thread",
        body: '<div class="title">Thread</div><script type="text/javascript">WIKIDOT.forumThreadId = 999999999;</script>',
        thread_title: "National Fog Safety Initiative"
      })
    ),
    {
      body: '<div class="error-block">The thread you\'re trying to show seems to have been deleted</div>',
      forumThreadId: null
    }
  )
})

test("the public forum Svelte body boundary server-compiles", async () => {
  for (const relativePath of [
    "../src/lib/ForumModuleBody.svelte",
    "../src/routes/(app)/forum/start/[...extra]/+page.svelte",
    "../src/routes/(app)/forum/c-[category=id]/[...name]/+page.svelte",
    "../src/routes/(app)/forum/t-[thread=id]/[...name]/+page.svelte"
  ]) {
    const url = new URL(relativePath, import.meta.url)
    const source = await readFile(url, "utf8")
    assert.doesNotThrow(() =>
      compile(source, { filename: url.pathname, generate: "server" })
    )
    assert.doesNotMatch(source, /<script[^>]+src=/u)
  }
})
