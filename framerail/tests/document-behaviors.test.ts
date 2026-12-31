import assert from "node:assert/strict"
import test from "node:test"

import {
  createWikidotDocumentBehaviorInstaller,
  type WikidotDocumentBehaviorParameters
} from "../src/lib/wikidot/document-behaviors-installer.ts"
import {
  createDeferredWikidotDocumentBehaviors,
  loadWikidotDocumentBehaviors
} from "../src/lib/wikidot/document-behaviors.ts"
import type { installWikidotDocumentBehaviors } from "../src/lib/wikidot/document-behaviors-runtime.ts"

const parameters = (importedWikidot: boolean): WikidotDocumentBehaviorParameters => ({
  window: {} as Window & typeof globalThis,
  document: {} as Document,
  importedWikidot,
  notifyError: () => {}
})

test("document behavior installer composes cleanups and forwards the imported layout flag", () => {
  for (const importedWikidot of [true, false]) {
    const calls: string[] = []
    const cleanup = (name: string) => () => calls.push(`cleanup:${name}`)
    const installer = createWikidotDocumentBehaviorInstaller({
      categories: (() => {
        calls.push("install:categories")
        return cleanup("categories")
      }) as never,
      newPageHelper: ((_root: Window, notifyError: (message: string) => void) => {
        notifyError("probe")
        calls.push("install:newPageHelper")
        return cleanup("newPageHelper")
      }) as never,
      hovertips: (() => {
        calls.push("install:hovertips")
        return cleanup("hovertips")
      }) as never,
      odates: (() => {
        calls.push("install:odates")
        return cleanup("odates")
      }) as never,
      timers: (() => {
        calls.push("install:timers")
        return cleanup("timers")
      }) as never,
      mathCopy: (() => {
        calls.push("install:mathCopy")
        return cleanup("mathCopy")
      }) as never
    })

    const destroy = installer(parameters(importedWikidot))
    destroy()

    assert.deepEqual(calls, [
      "install:categories",
      "install:newPageHelper",
      ...(importedWikidot ? ["install:hovertips"] : []),
      "install:odates",
      "install:timers",
      "install:mathCopy",
      "cleanup:categories",
      "cleanup:newPageHelper",
      ...(importedWikidot ? ["cleanup:hovertips"] : []),
      "cleanup:odates",
      "cleanup:timers",
      "cleanup:mathCopy"
    ])
  }
})

test("deferred document behaviors install and clean up after loading", async () => {
  const calls: string[] = []
  const install: typeof installWikidotDocumentBehaviors = () => {
    calls.push("install")
    return () => calls.push("cleanup")
  }
  const deferred = createDeferredWikidotDocumentBehaviors(async () => ({
    installWikidotDocumentBehaviors: install
  }))

  const destroy = deferred(parameters(true))
  await Promise.resolve()
  await Promise.resolve()
  destroy()

  assert.deepEqual(calls, ["install", "cleanup"])
})

test("deferred document behaviors do not install after destruction", async () => {
  let installs = 0
  const install: typeof installWikidotDocumentBehaviors = () => {
    installs += 1
    return () => {}
  }
  const deferred = createDeferredWikidotDocumentBehaviors(async () => ({
    installWikidotDocumentBehaviors: install
  }))

  const destroy = deferred(parameters(true))
  destroy()
  await Promise.resolve()
  await Promise.resolve()

  assert.equal(installs, 0)
})

test("the production document behavior runtime exposes the composed installer", async () => {
  const runtime = await loadWikidotDocumentBehaviors()
  assert.equal(typeof runtime.installWikidotDocumentBehaviors, "function")
})
