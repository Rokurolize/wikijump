import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { mock, test } from "node:test"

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
const { createPageDraftEditLeaseSession, postPageEditorAction, startEditLeaseTimers } =
  await import("../src/routes/(app)/[slug]/[...extra]/edit-lease-client.ts")
hooks.deregister()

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

test("startEditLeaseTimers skips overlapping ticks while a slow renewal spans two 60s intervals", async () => {
  const first = deferred<boolean>()
  const second = deferred<boolean>()
  let calls = 0
  let syncs = 0
  mock.timers.enable({ apis: ["setInterval"] })
  try {
    const stop = startEditLeaseTimers(
      { status: "held" } as never,
      () => {
        syncs += 1
      },
      async () => {
        calls += 1
        return calls === 1 ? first.promise : second.promise
      }
    )

    mock.timers.tick(60_000)
    assert.equal(calls, 1)

    mock.timers.tick(60_000)
    assert.equal(calls, 1)

    const syncsBeforeSettle = syncs
    first.resolve(true)
    await flushMicrotasks()
    assert.equal(syncs, syncsBeforeSettle + 1)

    mock.timers.tick(60_000)
    assert.equal(calls, 2)

    second.reject(new Error("transient"))
    await flushMicrotasks()
    assert.equal(syncs, syncsBeforeSettle + 62)

    stop()
    mock.timers.tick(60_000)
    assert.equal(calls, 2)
  } finally {
    mock.timers.reset()
  }
})

test("startEditLeaseTimers default callback renews only while held", async () => {
  let renewCalls = 0
  const session = {
    status: "closed",
    renew: async () => {
      renewCalls += 1
      return true
    }
  }
  mock.timers.enable({ apis: ["setInterval"] })
  try {
    const stop = startEditLeaseTimers(session as never, () => {})
    mock.timers.tick(60_000)
    assert.equal(renewCalls, 0)

    session.status = "held"
    mock.timers.tick(60_000)
    assert.equal(renewCalls, 1)
    await flushMicrotasks()
    stop()
  } finally {
    mock.timers.reset()
  }
})

test("postPageEditorAction forwards AbortSignal and aborts draft renewal on close", async (t) => {
  const seenSignals: { url: string; signal: AbortSignal | null | undefined }[] = []
  const pendingDraft = deferred<Response>()

  t.mock.method(globalThis, "fetch", async (input: string, init?: RequestInit) => {
    seenSignals.push({ url: input, signal: init?.signal })
    if (input === "?/editLockAcquire") {
      return Response.json({
        type: "success",
        data: {
          res: {
            grant: {
              lock_id: 11,
              lock_secret: "draft-secret",
              base_revision_id: 7,
              expires_at: new Date(Date.now() + 900_000).toISOString()
            },
            conflicts: []
          }
        }
      })
    }
    if (input === "?/editDraftSynchronize") {
      return pendingDraft.promise
    }
    return Response.json({ type: "success", data: { res: true } })
  })

  const controller = new AbortController()
  const direct = postPageEditorAction("editLockRelease", {}, controller.signal)
  assert.equal(await direct, true)
  assert.equal(seenSignals[0].signal, controller.signal)

  const session = createPageDraftEditLeaseSession(() => ({
    title: "Title",
    wikitext: "Body",
    comments: ""
  }))
  assert.equal(await session.open("page", undefined), "held")

  const renewal = session.renew()
  const renewSignal = seenSignals.find(
    (entry) => entry.url === "?/editDraftSynchronize"
  )?.signal
  assert.ok(renewSignal instanceof AbortSignal)
  assert.equal(renewSignal.aborted, false)

  await session.close()
  assert.equal(renewSignal.aborted, true)

  pendingDraft.reject(new DOMException("Aborted", "AbortError"))
  assert.equal(await renewal, false)
  assert.equal(session.status, "closed")
})
