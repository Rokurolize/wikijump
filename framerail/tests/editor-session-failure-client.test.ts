import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { mock, test } from "node:test"

const root = new URL("../", import.meta.url)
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
const { postPageEditorAction, startEditLeaseTimers } =
  await import("../src/routes/(app)/[slug]/[...extra]/edit-lease-client.ts")
const { currentPageLockStatusLabels, formatPageLockStatusReason } =
  await import("../src/lib/wikidot/page-lock-status-labels.ts")
hooks.deregister()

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

test("page lock status labels use localized catalogue entries with English fallbacks", () => {
  page.data = {
    internationalization: {
      "editor-lock-status": "Localized lock",
      "editor-lock-status-reason": "Localized reason: { $reason }",
      "editor-lock-status-editable": "Localized editable"
    }
  }

  assert.deepEqual(currentPageLockStatusLabels(), {
    lockStatus: "Localized lock",
    lockStatusEditable: "Localized editable",
    lockReasonNone: "no reason given"
  })
  assert.equal(formatPageLockStatusReason("spam"), "Localized reason: spam")

  page.data = undefined
  page.error = {
    internationalization: {
      "editor-lock-status": "Error lock",
      "editor-lock-status-reason": "Error reason: { $reason }"
    }
  }
  assert.equal(currentPageLockStatusLabels().lockStatus, "Error lock")
  assert.equal(formatPageLockStatusReason("spam"), "Error reason: spam")

  page.error = undefined
  assert.deepEqual(currentPageLockStatusLabels(), {
    lockStatus: "This page is locked.",
    lockStatusEditable: "You have permission to edit this page despite the lock.",
    lockReasonNone: "no reason given"
  })
  assert.equal(formatPageLockStatusReason("spam"), "Reason: spam")
})

test("a rejected editor action carries its HTTP status to the editor", async (t) => {
  t.mock.method(globalThis, "fetch", async () =>
    Response.json({
      type: "failure",
      status: 401,
      data: { message: "Authentication required." }
    })
  )
  await assert.rejects(postPageEditorAction("editLockRenew", {}), {
    message: "Authentication required.",
    status: 401
  })
})

test("the lease timer settles a rejected renewal instead of leaking it", async () => {
  const rejections: unknown[] = []
  const onRejection = (reason: unknown) => {
    rejections.push(reason)
  }
  process.on("unhandledRejection", onRejection)
  mock.timers.enable({ apis: ["setInterval"] })
  try {
    let renewals = 0
    const stop = startEditLeaseTimers(
      { status: "held" } as never,
      () => {},
      async () => {
        renewals += 1
        throw new Error("renewal failed")
      }
    )
    mock.timers.tick(60_000)
    stop()
    await new Promise((resolve) => setTimeout(resolve, 0))
    assert.equal(renewals, 1)
    assert.deepEqual(rejections, [])
  } finally {
    mock.timers.reset()
    process.off("unhandledRejection", onRejection)
  }
})
