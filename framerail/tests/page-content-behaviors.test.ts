import assert from "node:assert/strict"
import test from "node:test"

import {
  createWikidotPageContentBehaviorInstaller,
  type WikidotPageContentBehaviorParameters
} from "../src/lib/wikidot/page-content-behaviors-installer.ts"
import {
  createDeferredWikidotPageContentBehaviors,
  loadWikidotPageContentBehaviors
} from "../src/lib/wikidot/page-content-behaviors.ts"
import type { installWikidotPageContentBehaviors } from "../src/lib/wikidot/page-content-behaviors-runtime.ts"

const parameters = (marker: number): WikidotPageContentBehaviorParameters => ({
  legacy: { actions: [], rateActions: [], runtime: { error: () => marker } },
  membership: { actions: [], runtime: { error: () => marker } },
  siteChanges: { pageId: marker }
})

test("page content behavior installer preserves action order and forwards updates", () => {
  const calls: string[] = []
  const node = {} as HTMLElement
  const simple = (name: string) =>
    (() => {
      calls.push(`install:${name}`)
      return { destroy: () => calls.push(`destroy:${name}`) }
    }) as (node: HTMLElement) => { destroy: () => void }
  const parameterized = (name: string) =>
    (() => {
      calls.push(`install:${name}`)
      return {
        update: () => calls.push(`update:${name}`),
        destroy: () => calls.push(`destroy:${name}`)
      }
    }) as never

  const installer = createWikidotPageContentBehaviorInstaller({
    gallery: simple("gallery"),
    legacy: parameterized("legacy"),
    membership: parameterized("membership"),
    siteChanges: parameterized("siteChanges"),
    tabviews: simple("tabviews"),
    foldableLists: simple("foldableLists"),
    collapsibles: simple("collapsibles"),
    toc: simple("toc"),
    footnotes: simple("footnotes")
  })

  const handle = installer(node, parameters(1))
  handle.update(parameters(2))
  handle.destroy()

  assert.deepEqual(calls, [
    "install:gallery",
    "install:legacy",
    "install:siteChanges",
    "install:membership",
    "install:tabviews",
    "install:foldableLists",
    "install:collapsibles",
    "install:toc",
    "install:footnotes",
    "update:legacy",
    "update:siteChanges",
    "update:membership",
    "destroy:gallery",
    "destroy:legacy",
    "destroy:siteChanges",
    "destroy:membership",
    "destroy:tabviews",
    "destroy:foldableLists",
    "destroy:collapsibles",
    "destroy:toc",
    "destroy:footnotes"
  ])
})

test("deferred page content behaviors install with the latest parameters and update after load", async () => {
  const calls: string[] = []
  const node = {} as HTMLElement
  const install: typeof installWikidotPageContentBehaviors = (_, params) => {
    calls.push(`install:${params.siteChanges.pageId}`)
    return {
      update: (next) => calls.push(`update:${next.siteChanges.pageId}`),
      destroy: () => calls.push("destroy")
    }
  }
  const deferred = createDeferredWikidotPageContentBehaviors(async () => ({
    installWikidotPageContentBehaviors: install
  }))

  const handle = deferred(node, parameters(1))
  handle.update(parameters(3))
  await Promise.resolve()
  await Promise.resolve()
  handle.update(parameters(4))
  handle.destroy()

  assert.deepEqual(calls, ["install:3", "update:4", "destroy"])
})

test("deferred page content behaviors do not install after destruction", async () => {
  let installs = 0
  const install: typeof installWikidotPageContentBehaviors = () => {
    installs += 1
    return { update: () => {}, destroy: () => {} }
  }
  const deferred = createDeferredWikidotPageContentBehaviors(async () => ({
    installWikidotPageContentBehaviors: install
  }))

  const handle = deferred({} as HTMLElement, parameters(1))
  handle.destroy()
  await Promise.resolve()
  await Promise.resolve()

  assert.equal(installs, 0)
})

test("the production lazy runtime exposes the composed installer", async () => {
  const runtime = await loadWikidotPageContentBehaviors()
  assert.equal(typeof runtime.installWikidotPageContentBehaviors, "function")
})
