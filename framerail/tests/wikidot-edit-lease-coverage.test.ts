import assert from "node:assert/strict"
import test from "node:test"

import {
  EDIT_LEASE_OTHER_LOCKS_CODE,
  EDIT_LEASE_PAGE_CHANGED_CODE,
  WikidotEditLeaseSession,
  classifyEditLeaseSaveError,
  createEditLeaseTransport,
  type EditLeaseCredentials,
  type EditLeaseTransport
} from "../src/lib/wikidot/wikidot-edit-lease.ts"

const grant = (overrides: Record<string, unknown> = {}) => ({
  lock_id: 11,
  lock_secret: "secret",
  base_revision_id: 22,
  expires_at: new Date(120_000).toISOString(),
  ...overrides
})

const granted = (overrides: Record<string, unknown> = {}) => ({
  grant: grant(overrides),
  conflicts: []
})

const conflict = (overrides: Record<string, unknown> = {}) => ({
  user_id: 7,
  mode: "section",
  section_index: 2,
  seconds_remaining: 9,
  ...overrides
})

const transportFor = (
  overrides: Partial<EditLeaseTransport> = {}
): EditLeaseTransport => ({
  acquire: async () => granted(),
  renew: async (credentials) => ({
    lock_id: credentials.lockId,
    lock_secret: credentials.lockSecret,
    base_revision_id: 33,
    expires_at: new Date(180_000).toISOString()
  }),
  release: async () => true,
  ...overrides
})

const deferred = <T>() => {
  let resolve!: (value: T) => void
  let reject!: (reason: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

const unauthenticated = () => Object.assign(new Error("expired"), { status: 401 })

test("classifies only the two documented save error codes", () => {
  assert.equal(classifyEditLeaseSaveError(EDIT_LEASE_PAGE_CHANGED_CODE), "page_changed")
  assert.equal(classifyEditLeaseSaveError(EDIT_LEASE_OTHER_LOCKS_CODE), "other_locks")
  assert.equal(classifyEditLeaseSaveError(0), null)
  assert.equal(classifyEditLeaseSaveError("4303"), null)
  assert.equal(classifyEditLeaseSaveError(undefined), null)
})

test("starts idle, exposes credentials only while held, and handles null acquisition output", async () => {
  const session = new WikidotEditLeaseSession(transportFor({ acquire: async () => null }))
  assert.equal(session.held, false)
  assert.equal(session.credentials(), undefined)
  assert.equal(session.sessionExpired, false)
  assert.equal(await session.renew(), false)
  assert.equal(session.saveFields(), undefined)
  assert.equal(await session.open("append", undefined), "conflict")
  assert.equal(session.held, false)
  assert.deepEqual(session.conflicts, [])
  assert.equal(session.expiresAt, null)
  assert.equal(session.secondsRemaining(), 0)
  assert.deepEqual(session.conflictRows(), [])
})

test("acquires grants with null fields and normalizes every conflict shape", async () => {
  const requests: unknown[] = []
  let attempt = 0
  const session = new WikidotEditLeaseSession(
    transportFor({
      acquire: async (request) => {
        requests.push(request)
        attempt += 1
        return attempt === 1
          ? {
              grant: {
                lock_id: 1,
                lock_secret: "one",
                base_revision_id: null,
                expires_at: null
              }
            }
          : {
              grant: null,
              conflicts: [
                conflict({ section_index: null }),
                conflict({
                  user_id: 8,
                  mode: "page",
                  section_index: 0,
                  seconds_remaining: 3
                })
              ]
            }
      }
    })
  )

  assert.equal(await session.open("section", 4), "held")
  assert.equal(session.baseRevisionId, null)
  assert.equal(session.expiresAt, null)
  assert.deepEqual(session.saveFields(), {
    lockId: 1,
    lockSecret: "one",
    mode: "section",
    sectionIndex: 4,
    lastRevisionId: 0
  })
  assert.equal(await session.reopen(), "conflict")
  assert.deepEqual(session.conflicts, [
    { userId: 7, mode: "section", sectionIndex: null, secondsRemaining: 9 },
    { userId: 8, mode: "page", sectionIndex: 0, secondsRemaining: 3 }
  ])
  assert.deepEqual(requests, [
    { force: false, mode: "section", sectionIndex: 4 },
    { force: false, mode: "section", sectionIndex: 4 }
  ])
})

test("reports conflict countdowns and expiry countdowns with clamping", async () => {
  const session = new WikidotEditLeaseSession(
    transportFor({
      acquire: async () => ({
        grant: null,
        conflicts: [conflict(), conflict({ seconds_remaining: 4 })]
      })
    })
  )
  await session.open("page", undefined)
  const at = session.conflictsAt
  assert.equal(session.secondsRemaining(at - 1_000), 5)
  assert.equal(session.secondsRemaining(at + 10_000), 0)
  assert.deepEqual(session.conflictRows(at + 5_500), [
    { userId: 7, mode: "section", sectionIndex: 2, secondsRemaining: 4 },
    { userId: 7, mode: "section", sectionIndex: 2, secondsRemaining: 0 }
  ])

  session.status = "held"
  session.expiresAt = new Date(10_000).toISOString()
  assert.equal(session.secondsRemaining(20_000), 0)
  assert.equal(session.secondsRemaining(0), 10)
  session.expiresAt = null
  assert.equal(session.secondsRemaining(), 0)
})

test("restores the previous status for a current acquisition failure", async () => {
  const failure = new Error("acquire failed")
  const session = new WikidotEditLeaseSession(
    transportFor({
      acquire: async () => {
        throw failure
      }
    })
  )
  await assert.rejects(session.open("page", undefined), failure)
  assert.equal(session.status, "idle")
})

test("force acquisition selects the force request and aborts an earlier renewal", async () => {
  const pending = deferred<unknown>()
  const signals: AbortSignal[] = []
  let acquireCount = 0
  const session = new WikidotEditLeaseSession({
    acquire: async () => {
      acquireCount += 1
      return granted({ lock_id: acquireCount, lock_secret: `secret-${acquireCount}` })
    },
    renew: async (_credentials, signal) => {
      signals.push(signal!)
      return pending.promise
    },
    release: async () => true
  })
  await session.open("page", undefined)
  const renewal = session.renew()
  assert.equal(await session.forceOpen(), "held")
  assert.equal(signals[0].aborted, true)
  pending.resolve(grant({ lock_id: 99 }))
  assert.equal(await renewal, false)
  assert.equal(session.lockId, 2)
})

test("renewal is single-flight, updates fallback fields, and records non-superseding errors", async () => {
  const pending = deferred<{
    lock_id: number
    lock_secret: string
    base_revision_id: number | null
    expires_at: string | null
  }>()
  let calls = 0
  const session = new WikidotEditLeaseSession(
    transportFor({
      renew: async () => {
        calls += 1
        if (calls === 1) return pending.promise
        throw new Error("temporary")
      }
    })
  )
  await session.open("page", undefined)
  const first = session.renew()
  const second = session.renew()
  pending.resolve({
    lock_id: 12,
    lock_secret: "renewed",
    base_revision_id: null,
    expires_at: null
  })
  assert.equal(await first, true)
  assert.equal(await second, true)
  assert.equal(calls, 1)
  assert.equal(session.lockId, 12)
  assert.equal(session.baseRevisionId, 22)
  assert.equal(session.expiresAt, null)
  assert.equal(await session.renew(), false)
  assert.equal(session.status, "held")
  assert.equal(session.lastRenewError instanceof Error, true)
})

test("renewal handles superseded and unauthenticated failures", async () => {
  let mode = "superseded"
  const session = new WikidotEditLeaseSession(
    transportFor({
      renew: async () => {
        if (mode === "superseded") throw Object.assign(new Error("lost"), { code: 4304 })
        throw unauthenticated()
      }
    })
  )
  await session.open("page", undefined)
  assert.equal(await session.renew(), false)
  assert.equal(session.status, "superseded")
  assert.equal(session.sessionExpired, false)
  mode = "expired"
  session.status = "held"
  assert.equal(await session.renew(), false)
  assert.equal(session.status, "held")
  assert.equal(session.sessionExpired, true)
})

test("stale acquisition and renewal completions cannot revive a closed session", async () => {
  const acquirePending = deferred<unknown>()
  let acquires = 0
  const session = new WikidotEditLeaseSession(
    transportFor({
      acquire: async () => {
        acquires += 1
        return acquires === 1 ? granted() : acquirePending.promise
      }
    })
  )
  await session.open("page", undefined)
  const reopening = session.reopen()
  await session.close()
  acquirePending.resolve(granted({ lock_id: 88 }))
  assert.equal(await reopening, "closed")
  assert.equal(session.lockId, undefined)

  const renewPending = deferred<unknown>()
  const renewalSession = new WikidotEditLeaseSession(
    transportFor({ renew: async () => renewPending.promise })
  )
  await renewalSession.open("page", undefined)
  const renewal = renewalSession.renew()
  await renewalSession.close()
  renewPending.reject(new Error("stale renewal"))
  assert.equal(await renewal, false)
  assert.equal(renewalSession.status, "closed")
})

test("save transitions, rejection handling, and close release paths are idempotent", async () => {
  const releases: EditLeaseCredentials[] = []
  const session = new WikidotEditLeaseSession(
    transportFor({
      release: async (credentials) => {
        releases.push(credentials)
      }
    })
  )
  await session.open("page", undefined)
  session.noteSaveRejected("page_changed")
  assert.equal(session.status, "held")
  session.noteSaveRejected("other_locks")
  assert.equal(session.status, "superseded")
  session.noteSaveSucceeded({ revision_id: "not a number" })
  assert.equal(session.status, "released")
  assert.equal(session.baseRevisionId, 22)
  assert.equal(await session.afterSave({ revision_id: 44 }, false), "released")
  assert.equal(session.baseRevisionId, 44)
  await session.close()
  assert.deepEqual(releases, [])

  const active = new WikidotEditLeaseSession(
    transportFor({
      release: async () => {
        throw new Error("release failed")
      }
    })
  )
  await active.open("page", undefined)
  await active.close()
  assert.equal(active.status, "closed")
  assert.equal(active.held, false)
})

test("close releases active and superseded credentials, but not conflict sessions", async () => {
  const calls: EditLeaseCredentials[] = []
  const transport = transportFor({
    release: async (credentials) => {
      calls.push(credentials)
    }
  })
  const held = new WikidotEditLeaseSession(transport)
  await held.open("page", undefined)
  await held.close()
  const superseded = new WikidotEditLeaseSession(transport)
  await superseded.open("page", undefined)
  superseded.status = "superseded"
  await superseded.close()
  const conflictSession = new WikidotEditLeaseSession(
    transportFor({ acquire: async () => ({ grant: null, conflicts: [] }) })
  )
  await conflictSession.open("page", undefined)
  await conflictSession.close()
  assert.equal(calls.length, 2)
})

test("afterSave while staying open re-acquires using the current mode and section", async () => {
  const requests: unknown[] = []
  const session = new WikidotEditLeaseSession(
    transportFor({
      acquire: async (request) => {
        requests.push(request)
        return granted()
      }
    })
  )
  await session.open("section", 3)
  assert.equal(await session.afterSave({ revision_id: 55 }, true), "held")
  assert.equal(session.baseRevisionId, 22)
  assert.deepEqual(requests, [
    { force: false, mode: "section", sectionIndex: 3 },
    { force: false, mode: "section", sectionIndex: 3 }
  ])
})

test("transport maps force, nullish sections, credentials, and renewal signals", async () => {
  const posts: {
    action: string
    payload: Record<string, unknown>
    signal?: AbortSignal
  }[] = []
  const transport = createEditLeaseTransport(async (action, payload, signal) => {
    posts.push({ action, payload, signal })
    return action === "editLockAcquire" || action === "editLockForceAcquire"
      ? granted()
      : grant()
  })
  await transport.acquire({ force: false, mode: "page", sectionIndex: undefined })
  await transport.acquire({ force: true, mode: "append", sectionIndex: 1 })
  const credentials: EditLeaseCredentials = {
    lockId: 4,
    lockSecret: "s",
    mode: "section",
    sectionIndex: undefined
  }
  const controller = new AbortController()
  await transport.renew(credentials, controller.signal)
  await transport.release({ ...credentials, sectionIndex: 2 })
  assert.deepEqual(
    posts.map(({ action, payload }) => ({ action, payload })),
    [
      { action: "editLockAcquire", payload: { mode: "page", sectionIndex: null } },
      { action: "editLockForceAcquire", payload: { mode: "append", sectionIndex: 1 } },
      {
        action: "editLockRenew",
        payload: { lockId: 4, lockSecret: "s", mode: "section", sectionIndex: null }
      },
      { action: "editLockRelease", payload: { lockId: 4, lockSecret: "s" } }
    ]
  )
  assert.equal(posts[2].signal, controller.signal)
})
