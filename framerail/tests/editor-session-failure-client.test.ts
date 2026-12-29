import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, beforeEach, test } from "node:test"

const root = new URL("../", import.meta.url)
const originalFetch = globalThis.fetch
const page: { data?: Record<string, unknown>; error?: Record<string, unknown> } = {}
const pageKey = Symbol.for("editor-session-failure-client.page")
Object.assign(globalThis, { [pageKey]: page })

const appModules: Record<string, string> = {
  "$app/state": `export const page = globalThis[Symbol.for("${pageKey.description}")]`,
  "$app/forms": "export const deserialize = JSON.parse"
}

const hooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier in appModules) {
      return {
        url: `data:text/javascript,${encodeURIComponent(appModules[specifier])}`,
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
const { currentEditFailureMessage, currentEditorLabels, formatEditorLabel } =
  await import("../src/lib/wikidot/editor-labels-client.ts")
const { postPageEditorAction } =
  await import("../src/routes/(app)/[slug]/[...extra]/edit-lease-client.ts")
hooks.deregister()

beforeEach(() => {
  page.data = {}
  page.error = undefined
})

after(() => {
  globalThis.fetch = originalFetch
  Reflect.deleteProperty(globalThis, pageKey)
})

test("a session failure is described from the page the editor is on", () => {
  const failure = { status: 401, message: "Authentication required." }
  const signedIn = {
    internationalization: { "error-api.INVALID_SESSION": "Localized expiry." },
    user_session: { user: { user_id: 41 } }
  }

  page.data = signedIn
  assert.equal(currentEditFailureMessage(failure), "Localized expiry.")
  page.data = undefined
  page.error = signedIn
  assert.equal(currentEditFailureMessage(failure), "Localized expiry.")
  page.error = undefined
  assert.equal(currentEditFailureMessage(failure), "Authentication required.")
  assert.equal(currentEditFailureMessage(null), "The edit lock request failed.")
  assert.equal(currentEditFailureMessage(null, "Custom fallback"), "Custom fallback")
  assert.equal(
    formatEditorLabel(currentEditorLabels(), "lockStatusReason", { reason: "spam" }),
    "Reason: spam"
  )
})

test("a rejected editor action carries its HTTP status to the editor", async () => {
  globalThis.fetch = async () =>
    Response.json({
      type: "failure",
      status: 401,
      data: { message: "Authentication required." }
    })
  await assert.rejects(postPageEditorAction("editLockRenew", {}), {
    message: "Authentication required.",
    status: 401
  })
})
