import type { SsrModuleExport } from "./test-types.ts"
import type { JSONRPCParams } from "json-rpc-2.0"
import { strict as assert } from "node:assert"
import test from "node:test"

import { editFailureMessage } from "../src/lib/wikidot/edit-failure-message.ts"
import {
  WikidotEditLeaseSession,
  classifyEditLeaseSaveError,
  createEditLeaseTransport
} from "../src/lib/wikidot/wikidot-edit-lease.ts"

const grantOutput = (overrides = {}) => ({
  grant: {
    lock_id: 85076288,
    lock_secret: "grant-secret",
    base_revision_id: 1547973327,
    expires_at: new Date(Date.now() + 900_000).toISOString(),
    ...overrides
  },
  conflicts: []
})

const conflictOutput = () => ({
  grant: null,
  conflicts: [
    {
      user_id: 8955132,
      mode: "page",
      section_index: null,
      seconds_remaining: 781
    }
  ]
})

const recordingTransport = (handlers: SsrModuleExport = {}) => {
  const calls: JSONRPCParams[] = []
  return {
    calls,
    acquire: async (request: SsrModuleExport) => {
      calls.push({ kind: "acquire", request })
      return handlers.acquire ? handlers.acquire(request) : grantOutput()
    },
    renew: async (credentials: SsrModuleExport) => {
      calls.push({ kind: "renew", credentials })
      return handlers.renew
        ? handlers.renew(credentials)
        : {
            lock_id: credentials.lockId,
            lock_secret: credentials.lockSecret,
            base_revision_id: 1547973327,
            lock_recreated: false,
            expires_at: new Date(Date.now() + 900_000).toISOString()
          }
    },
    release: async (credentials: SsrModuleExport) => {
      calls.push({ kind: "release", credentials })
      return handlers.release ? handlers.release(credentials) : true
    }
  }
}

test("acquire on open stores the credentials, base and expiry", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)

  const status = await session.open("page", undefined)

  assert.equal(status, "held")
  assert.equal(session.status, "held")
  assert.equal(session.lockId, 85076288)
  assert.equal(session.lockSecret, "grant-secret")
  assert.equal(session.baseRevisionId, 1547973327)
  assert.ok(session.secondsRemaining() > 890)
  assert.deepEqual(transport.calls, [
    { kind: "acquire", request: { force: false, mode: "page", sectionIndex: undefined } }
  ])
})

test("conflict on open carries holder, mode and remaining seconds; force path grants", async () => {
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1 ? conflictOutput() : grantOutput()
    }
  })
  const session = new WikidotEditLeaseSession(transport)

  const status = await session.open("page", undefined)

  assert.equal(status, "conflict")
  assert.equal(session.held, false)
  const rows = session.conflictRows(session.conflictsAt + 61_000)
  assert.deepEqual(rows, [
    { userId: 8955132, mode: "page", sectionIndex: null, secondsRemaining: 720 }
  ])
  assert.equal(session.secondsRemaining(session.conflictsAt + 61_000), 720)

  const forced = await session.forceOpen()

  assert.equal(forced, "held")
  assert.equal(session.lockId, 85076288)
  assert.deepEqual(transport.calls[1], {
    kind: "acquire",
    request: { force: true, mode: "page", sectionIndex: undefined }
  })
})

test("section open passes the section index through to acquisition", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)

  await session.open("section", 3)

  assert.deepEqual(transport.calls[0].request, {
    force: false,
    mode: "section",
    sectionIndex: 3
  })
  assert.equal((session.saveFields() as SsrModuleExport).sectionIndex, 3)
})

test("save fields are a snapshot of the session state at submit time", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const fields = session.saveFields()
  session.baseRevisionId = 999999
  session.lockSecret = "rotated-elsewhere"

  assert.deepEqual(fields, {
    lockId: 85076288,
    lockSecret: "grant-secret",
    mode: "page",
    sectionIndex: undefined,
    lastRevisionId: 1547973327
  })
})

test("renew extends the expiry and adopts re-created credentials and base", async () => {
  const renewedExpiry = new Date(Date.now() + 800_000).toISOString()
  const transport = recordingTransport({
    renew: async () => ({
      lock_id: 85076300,
      lock_secret: "recreated-secret",
      base_revision_id: 1547973400,
      lock_recreated: true,
      expires_at: renewedExpiry
    })
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const ok = await session.renew()

  assert.equal(ok, true)
  assert.equal(session.status, "held")
  assert.equal(session.lockId, 85076300)
  assert.equal(session.lockSecret, "recreated-secret")
  assert.equal(session.baseRevisionId, 1547973400)
  assert.equal(session.expiresAt, renewedExpiry)
  assert.deepEqual(transport.calls[1].credentials, {
    lockId: 85076288,
    lockSecret: "grant-secret",
    mode: "page",
    sectionIndex: undefined
  })
})

test("renew rejected with 4304 surfaces the superseded state", async () => {
  const transport = recordingTransport({
    renew: async () => {
      throw Object.assign(new Error("conflict"), { code: 4304 })
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const ok = await session.renew()

  assert.equal(ok, false)
  assert.equal(session.status, "superseded")
  assert.equal(session.held, true)
})

test("renew without credentials is a no-op", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)

  assert.equal(await session.renew(), false)
  assert.equal(transport.calls.length, 0)
})

test("save error classification selects the rejection dialog by code", () => {
  assert.equal(classifyEditLeaseSaveError(4303), "page_changed")
  assert.equal(classifyEditLeaseSaveError(4304), "other_locks")
  assert.equal(classifyEditLeaseSaveError(3106), null)
  assert.equal(classifyEditLeaseSaveError(undefined), null)
  assert.equal(classifyEditLeaseSaveError("4303"), null)
})

test("a successful save releases the lease; staying open re-acquires with the new base", async () => {
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1
        ? grantOutput()
        : grantOutput({ lock_id: 85076400, base_revision_id: 1547973350 })
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const status = await session.afterSave(
    {
      revision_id: 1547973350,
      revision_number: 12,
      lock_recreated: false
    } as SsrModuleExport,
    true
  )

  assert.equal(status, "held")
  assert.equal(session.lockId, 85076400)
  assert.equal(session.baseRevisionId, 1547973350)
  assert.equal((session.saveFields() as SsrModuleExport).lastRevisionId, 1547973350)
  assert.equal(transport.calls.filter((call) => call.kind === "acquire").length, 2)
  assert.equal(transport.calls.filter((call) => call.kind === "release").length, 0)
})

test("a successful save without staying open does not re-acquire", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const status = await session.afterSave({ revision_id: 1547973350 }, false)

  assert.equal(status, "released")
  assert.equal(session.held, false)
  assert.equal(session.baseRevisionId, 1547973350)
  assert.equal(transport.calls.filter((call) => call.kind === "acquire").length, 1)
})

test("close releases the held lease with its credentials", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)
  await session.open("append", undefined)

  await session.close()

  assert.equal(session.status, "closed")
  assert.deepEqual(transport.calls[1], {
    kind: "release",
    credentials: {
      lockId: 85076288,
      lockSecret: "grant-secret",
      mode: "append",
      sectionIndex: undefined
    }
  })
})

test("close after a successful save does not release again", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)
  session.noteSaveSucceeded({ revision_id: 1547973350 })

  await session.close()

  assert.equal(transport.calls.filter((call) => call.kind === "release").length, 0)
})

test("a save rejected as other_locks marks the session superseded", async () => {
  const transport = recordingTransport()
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  session.noteSaveRejected(classifyEditLeaseSaveError(4304))

  assert.equal(session.status, "superseded")
})

test("transport posts to the lease actions with the held secret under its key", async () => {
  const posts: SsrModuleExport[] = []
  const transport = createEditLeaseTransport(async (action, payload) => {
    posts.push({ action, payload })
    if (action === "editLockRenew") {
      return {
        lock_id: 85076288,
        lock_secret: "grant-secret",
        base_revision_id: 1547973327,
        lock_recreated: false,
        expires_at: new Date(Date.now() + 900_000).toISOString()
      }
    }
    if (action === "editLockRelease") return true
    return grantOutput()
  })
  const session = new WikidotEditLeaseSession(transport)

  await session.open("section", 2)
  await session.renew()
  await session.close()

  assert.deepEqual(posts, [
    { action: "editLockAcquire", payload: { mode: "section", sectionIndex: 2 } },
    {
      action: "editLockRenew",
      payload: {
        lockId: 85076288,
        lockSecret: "grant-secret",
        mode: "section",
        sectionIndex: 2
      }
    },
    {
      action: "editLockRelease",
      payload: { lockId: 85076288, lockSecret: "grant-secret" }
    }
  ])
})

test("transport force acquisition posts to the force action", async () => {
  const posts: SsrModuleExport[] = []
  const transport = createEditLeaseTransport(async (action, payload) => {
    posts.push({ action, payload })
    return conflictOutput()
  })
  const session = new WikidotEditLeaseSession(transport)

  await session.open("page", undefined)
  await session.forceOpen()

  assert.deepEqual(
    posts.map((post) => post.action),
    ["editLockAcquire", "editLockForceAcquire"]
  )
})

const unauthenticated = () =>
  Object.assign(new Error("Authentication required."), { status: 401 })

test("a heartbeat without a session keeps the lease and reports the expiry until renewed", async () => {
  let signedIn = false
  const transport = recordingTransport({
    renew: async (credentials: SsrModuleExport) => {
      if (!signedIn) throw unauthenticated()
      return {
        lock_id: credentials.lockId,
        lock_secret: credentials.lockSecret,
        base_revision_id: 1547973327,
        expires_at: new Date(Date.now() + 900_000).toISOString()
      }
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)
  assert.equal(session.sessionExpired, false)

  assert.equal(await session.renew(), false)
  assert.equal(session.sessionExpired, true)
  assert.equal(session.status, "held")
  assert.equal(session.held, true)

  signedIn = true
  assert.equal(await session.renew(), true)
  assert.equal(session.sessionExpired, false)
})

test("a failed re-acquisition leaves the editor state and credentials as they were", async () => {
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      if (attempt === 2) throw unauthenticated()
      return attempt === 1 ? grantOutput() : conflictOutput()
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)
  session.noteSaveRejected("other_locks")

  await assert.rejects(session.reopen(), /Authentication required/)
  assert.equal(session.status, "superseded")
  assert.equal(session.held, true)

  assert.equal(await session.reopen(), "conflict")
  assert.equal(session.held, false)
})

test("only a signed-in editor's 401 is described as an expired session", () => {
  const context = {
    signedIn: true,
    sessionExpired: "Your session has expired.",
    fallback: "The request failed."
  }
  assert.equal(
    editFailureMessage(unauthenticated(), context),
    "Your session has expired."
  )
  assert.equal(
    editFailureMessage(unauthenticated(), { ...context, signedIn: false }),
    "Authentication required."
  )
  assert.equal(
    editFailureMessage({ status: 403, message: "Permission denied." }, context),
    "Permission denied."
  )
  assert.equal(editFailureMessage(null, context), "The request failed.")
})

const deferred = <T>() => {
  let resolve!: (value: T) => void
  let reject!: (error: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

const renewedOutput = (lockId: number, lockSecret: string) => ({
  lock_id: lockId,
  lock_secret: lockSecret,
  base_revision_id: 1547973327,
  lock_recreated: true,
  expires_at: new Date(Date.now() + 900_000).toISOString()
})

test("overlapping renewals are single-flight and share one request", async () => {
  const pending = deferred<SsrModuleExport>()
  let renewals = 0
  const transport = recordingTransport({
    renew: async () => {
      renewals += 1
      return pending.promise
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const first = session.renew()
  const second = session.renew()
  assert.equal(renewals, 1)

  pending.resolve(renewedOutput(85076300, "recreated-secret"))
  assert.equal(await first, true)
  assert.equal(await second, true)
  assert.equal(session.lockId, 85076300)
  assert.equal(session.lockSecret, "recreated-secret")
})

test("a renewal resolving after close cannot revive the session", async () => {
  const pending = deferred<SsrModuleExport>()
  const transport = recordingTransport({ renew: async () => pending.promise })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const renewal = session.renew()
  await session.close()
  pending.resolve(renewedOutput(85076999, "stale-secret"))

  assert.equal(await renewal, false)
  assert.equal(session.status, "closed")
  assert.equal(session.lockId, undefined)
  assert.equal(session.lockSecret, undefined)
  assert.equal(session.saveFields(), undefined)
})

test("a renewal resolving after reopen cannot replace the fresh credentials", async () => {
  const pending = deferred<SsrModuleExport>()
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1
        ? grantOutput()
        : grantOutput({ lock_id: 85076111, lock_secret: "fresh-secret" })
    },
    renew: async () => pending.promise
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const renewal = session.renew()
  await session.reopen()
  pending.resolve(renewedOutput(85076999, "stale-secret"))

  assert.equal(await renewal, false)
  assert.equal(session.status, "held")
  assert.equal(session.lockId, 85076111)
  assert.equal(session.lockSecret, "fresh-secret")
  assert.equal((session.saveFields() as SsrModuleExport).lockSecret, "fresh-secret")
})

test("a renewal resolving after forceOpen cannot replace the forced credentials", async () => {
  const pending = deferred<SsrModuleExport>()
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1
        ? grantOutput()
        : grantOutput({ lock_id: 85076222, lock_secret: "forced-secret" })
    },
    renew: async () => pending.promise
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const renewal = session.renew()
  await session.forceOpen()
  pending.resolve(renewedOutput(85076999, "stale-secret"))

  assert.equal(await renewal, false)
  assert.equal(session.status, "held")
  assert.equal(session.lockId, 85076222)
  assert.equal(session.lockSecret, "forced-secret")
})

test("a stale renewal failure after a successful re-acquire changes nothing", async () => {
  const pending = deferred<SsrModuleExport>()
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1
        ? grantOutput()
        : grantOutput({ lock_id: 85076333, lock_secret: "fresh-secret" })
    },
    renew: async () => pending.promise
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const renewal = session.renew()
  await session.reopen()
  pending.reject(Object.assign(new Error("conflict"), { code: 4304 }))

  assert.equal(await renewal, false)
  assert.equal(session.status, "held")
  assert.equal(session.lockId, 85076333)
  assert.equal(session.lockSecret, "fresh-secret")
  assert.equal(session.lastRenewError, null)
  assert.equal(session.sessionExpired, false)
})

test("an acquisition resolving after close cannot revive the session", async () => {
  const pending = deferred<SsrModuleExport>()
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1 ? grantOutput() : pending.promise
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const reopening = session.reopen()
  await session.close()
  pending.resolve(grantOutput({ lock_id: 85076444, lock_secret: "stale-secret" }))

  assert.equal(await reopening, "closed")
  assert.equal(session.status, "closed")
  assert.equal(session.lockId, undefined)
  assert.equal(session.saveFields(), undefined)
})

test("an acquisition failing after close does not restore the earlier status", async () => {
  const pending = deferred<SsrModuleExport>()
  let attempt = 0
  const transport = recordingTransport({
    acquire: async () => {
      attempt += 1
      return attempt === 1 ? grantOutput() : pending.promise
    }
  })
  const session = new WikidotEditLeaseSession(transport)
  await session.open("page", undefined)

  const reopening = session.reopen()
  await session.close()
  pending.reject(unauthenticated())

  await assert.rejects(reopening, /Authentication required/)
  assert.equal(session.status, "closed")
  assert.equal(session.lockId, undefined)
})
