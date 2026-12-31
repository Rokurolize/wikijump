import assert from "node:assert/strict"
import { after, before, test } from "node:test"
import { registerHooks } from "node:module"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

type TestState = {
  calls: { name: string; args: unknown[] }[]
  session: { user_id: number } | null
  superValid: boolean
  roles: { role_id: number; is_virtual: boolean }[]
  domains: { domain: string }[]
  responses: Record<string, unknown>
  errors: Record<string, unknown>
}

declare global {
  var __adminActionTest: TestState | undefined
}

const siteId = 23
const sessionToken = "admin-actions-session"
const ipAddress = "192.0.2.63"
const role = { role_id: 7, is_virtual: false }

const state = (): TestState => {
  const current = globalThis.__adminActionTest
  if (!current) throw new Error("admin action test state is not installed")
  return current
}

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

const actionErrorUrl = dataModule(`
export class MissingActionSessionError extends Error {}
export class PageActionContextMismatchError extends Error { constructor(message) { super(message); this.code = 403 } }
export const requireActionSession = (session) => {
  if (session === null || session === undefined) throw new MissingActionSessionError("Authentication required.")
  return session
}
export const failForActionError = (error, body = {}) => {
  const status = error?.code === 403 ? 403 : error instanceof MissingActionSessionError ? 401 : 500
  return { status, data: { ...body, message: error?.message ?? String(error) } }
}
`)

const authUrl = dataModule(`
export const authGetSession = async (token) => {
  const current = globalThis.__adminActionTest
  if (!current) throw new Error("admin action test state is not installed")
  current.calls.push({ name: "authGetSession", args: [token] })
  if ("authGetSession" in current.errors) throw current.errors.authGetSession
  return current.session
}
`)

const sharedUrl = dataModule(`
const rejected = () => Object.assign(new Error("Permission denied."), { code: 403 })
const integer = (data, name) => {
  const value = data.get(name)
  if (typeof value !== "string" || value.trim() === "") return -1
  const parsed = Number(value)
  return Number.isSafeInteger(parsed) ? parsed : -1
}
export const submittedInteger = integer
export const submittedRevision = integer
export const submittedText = (data, name) => {
  const value = data.get(name)
  return typeof value === "string" ? value.trim() : ""
}
export const loadTrustedAdminSiteId = (request, submittedSiteId) => {
  const actual = Number(request.headers.get("X-Wikijump-Site-Id"))
  if (submittedSiteId !== actual) throw rejected()
  return actual
}
export const requireSiteRole = async (siteId, roleId, context) => {
  const current = globalThis.__adminActionTest
  current.calls.push({ name: "requireSiteRole", args: [siteId, roleId, context] })
  if ("requireSiteRole" in current.errors) throw current.errors.requireSiteRole
  const found = current.roles.find((entry) => entry.role_id === roleId)
  if (!found) throw rejected()
  return found
}
export const parseRolePermissions = (value) => {
  if (typeof value !== "string") throw new Error("Invalid permissions.")
  const parsed = JSON.parse(value)
  if (!Array.isArray(parsed)) throw new Error("Invalid permissions.")
  return parsed.map((entry) => {
    if (!entry || typeof entry !== "object") throw new Error("Invalid permissions.")
    const permission = entry
    if (
      typeof permission.resource_type !== "string" ||
      typeof permission.action !== "string" ||
      (permission.resource_category !== null &&
        typeof permission.resource_category !== "string" &&
        typeof permission.resource_category !== "number")
    ) throw new Error("Invalid permissions.")
    return {
      resource_type: permission.resource_type,
      resource_category: permission.resource_category,
      action: permission.action
    }
  })
}
`)

const superformsUrl = dataModule(`
const numericFields = new Set(["siteId", "userId", "parentRoleId"])
const boolFields = new Set(["wwwRedirect"])
export const fail = (status, data) => ({ status, data })
export const superValidate = async (request) => {
  const current = globalThis.__adminActionTest
  const data = await request.formData()
  const output = {}
  for (const [key, value] of data.entries()) {
    if (typeof value !== "string") continue
    if (numericFields.has(key)) output[key] = Number(value)
    else if (boolFields.has(key)) output[key] = value === "true" || value === "on"
    else output[key] = value
  }
  return { valid: current.superValid, data: output }
}
`)

const adaptersUrl = dataModule(`export const valibot = (schema) => schema`)
const deepwellUrl = (exports: string) => dataModule(exports)
const roleUrl = deepwellUrl(`
const invoke = async (name, args) => { const current = globalThis.__adminActionTest; current.calls.push({ name, args }); if (name in current.errors) throw current.errors[name]; return current.responses[name] }
export const roleCreate = (...args) => invoke("roleCreate", args)
export const roleDelete = (...args) => invoke("roleDelete", args)
export const roleUpdateInfo = (...args) => invoke("roleUpdateInfo", args)
export const roleUpdatePermissions = (...args) => invoke("roleUpdatePermissions", args)
`)
const domainUrl = deepwellUrl(`
export const customDomainCreate = async (...args) => { globalThis.__adminActionTest.calls.push({ name: "customDomainCreate", args }); if ("customDomainCreate" in globalThis.__adminActionTest.errors) throw globalThis.__adminActionTest.errors.customDomainCreate; return globalThis.__adminActionTest.responses.customDomainCreate }
export const customDomainList = async (...args) => { globalThis.__adminActionTest.calls.push({ name: "customDomainList", args }); if ("customDomainList" in globalThis.__adminActionTest.errors) throw globalThis.__adminActionTest.errors.customDomainList; return globalThis.__adminActionTest.domains }
export const customDomainRemove = async (...args) => { globalThis.__adminActionTest.calls.push({ name: "customDomainRemove", args }); if ("customDomainRemove" in globalThis.__adminActionTest.errors) throw globalThis.__adminActionTest.errors.customDomainRemove; return globalThis.__adminActionTest.responses.customDomainRemove }
`)
const blocksUrl = deepwellUrl(`
const invoke = async (name, args) => { const current = globalThis.__adminActionTest; current.calls.push({ name, args }); if (name in current.errors) throw current.errors[name]; return current.responses[name] }
export const siteBanSearchUpdate = (...args) => invoke("siteBanSearchUpdate", args)
export const siteBanGet = (...args) => invoke("siteBanGet", args)
export const siteBanRemove = (...args) => invoke("siteBanRemove", args)
export const siteBanSet = (...args) => invoke("siteBanSet", args)
export const siteBanSetBatch = (...args) => invoke("siteBanSetBatch", args)
export const userDisplayName = (...args) => invoke("userDisplayName", args)
`)
const adminUrl = deepwellUrl(`
export const siteBanSearchUpdate = (...args) => { const current = globalThis.__adminActionTest; current.calls.push({ name: "siteBanSearchUpdate", args }); if ("siteBanSearchUpdate" in current.errors) throw current.errors.siteBanSearchUpdate; return current.responses.siteBanSearchUpdate }
`)

const hooks = registerPageActionModuleHooks()
const overrides = registerHooks({
  resolve(specifier, context, nextResolve) {
    const parent = context.parentURL ?? ""
    if (specifier === "sveltekit-superforms") {
      return { url: superformsUrl, shortCircuit: true }
    }
    if (specifier === "sveltekit-superforms/adapters") {
      return { url: adaptersUrl, shortCircuit: true }
    }
    if (specifier === "$lib/server/auth/get-session") {
      return { url: authUrl, shortCircuit: true }
    }
    if (specifier === "$lib/server/load/action-error") {
      return { url: actionErrorUrl, shortCircuit: true }
    }
    if (specifier === "$lib/server/deepwell/role") {
      return { url: roleUrl, shortCircuit: true }
    }
    if (specifier === "$lib/server/deepwell/domain") {
      return { url: domainUrl, shortCircuit: true }
    }
    if (specifier === "$lib/server/deepwell/blocks") {
      return { url: blocksUrl, shortCircuit: true }
    }
    if (specifier === "$lib/server/deepwell/admin") {
      return { url: adminUrl, shortCircuit: true }
    }
    if (specifier === "./shared" && parent.includes("/load/admin/")) {
      return { url: sharedUrl, shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})

type ActionResult = {
  status: number
  data: Record<string, unknown>
  res: unknown
  user: unknown
  ban: unknown
  blockBatch: { results: unknown }
}
type Action = (event: unknown) => Promise<ActionResult>

const actions = (
  await Promise.all([
    import("../src/lib/server/load/admin/roles.ts"),
    import("../src/lib/server/load/admin/blocks.ts"),
    import("../src/lib/server/load/admin/domains.ts")
  ])
).reduce((all, module) => Object.assign(all, module), {}) as unknown as Record<
  string,
  Action
>

after(() => {
  delete globalThis.__adminActionTest
  overrides.deregister()
  hooks.deregister()
})

before(() => {
  globalThis.__adminActionTest = {
    calls: [],
    session: { user_id: 41 },
    superValid: true,
    roles: [role],
    domains: [{ domain: "wiki.example.com" }],
    responses: {},
    errors: {}
  }
})

const reset = (overrides: Partial<TestState> = {}) => {
  const current = state()
  current.calls = []
  current.session = { user_id: 41 }
  current.superValid = true
  current.roles = [role]
  current.domains = [{ domain: "wiki.example.com" }]
  current.responses = {}
  current.errors = {}
  Object.assign(current, overrides)
}

const event = (fields: Record<string, string>, token: string | null = sessionToken) => {
  const body = new FormData()
  for (const [name, value] of Object.entries(fields)) body.set(name, value)
  return {
    request: new Request("https://wikijump.test/--/admin", {
      method: "POST",
      body,
      headers: { "X-Wikijump-Site-Id": String(siteId) }
    }),
    cookies: { get: () => token ?? undefined },
    getClientAddress: () => ipAddress
  }
}

const names = () => state().calls.map((entry) => entry.name)

// Domains

test("domainCreateAction validates forms, authenticates, normalizes, and reports failures", async () => {
  reset({ superValid: false })
  assert.equal((await actions.domainCreateAction(event({}))).status, 400)

  reset()
  assert.equal(
    (
      await actions.domainCreateAction(
        event({ siteId: String(siteId), domain: "   ", wwwRedirect: "false" })
      )
    ).status,
    400
  )

  reset()
  const anonymous = await actions.domainCreateAction(
    event(
      { siteId: String(siteId), domain: "wiki.example.com", wwwRedirect: "true" },
      null
    )
  )
  assert.equal(anonymous.status, 401)

  reset({ responses: { customDomainCreate: "created" } })
  const created = await actions.domainCreateAction(
    event({ siteId: String(siteId), domain: " Wiki.Example.COM ", wwwRedirect: "true" })
  )
  assert.deepEqual(created, {
    form: {
      valid: true,
      data: { siteId, domain: " Wiki.Example.COM ", wwwRedirect: true }
    },
    res: true
  })
  assert.deepEqual(state().calls, [
    { name: "authGetSession", args: [sessionToken] },
    {
      name: "customDomainCreate",
      args: [siteId, "wiki.example.com", true, { sessionToken, siteId }]
    }
  ])

  reset()
  const wrongSite = await actions.domainCreateAction(
    event({ siteId: "999", domain: "other.example.com", wwwRedirect: "false" })
  )
  assert.equal(wrongSite.status, 403)

  reset({ errors: { customDomainCreate: new Error("domain unavailable") } })
  const failed = await actions.domainCreateAction(
    event({ siteId: String(siteId), domain: "new.example.com", wwwRedirect: "false" })
  )
  assert.equal(failed.status, 500)
})

test("domainRemoveAction requires membership in the returned domain list", async () => {
  reset()
  assert.equal(
    (
      await actions.domainRemoveAction(
        event({ siteId: String(siteId), domain: "wiki.example.com" }, null)
      )
    ).status,
    401
  )

  reset()
  const removed = await actions.domainRemoveAction(
    event({ siteId: String(siteId), domain: "wiki.example.com" })
  )
  assert.deepEqual(removed, { siteId, domain: "wiki.example.com", res: true })
  assert.deepEqual(names(), ["customDomainList", "customDomainRemove"])

  reset()
  const denied = await actions.domainRemoveAction(
    event({ siteId: String(siteId), domain: "other.example.com" })
  )
  assert.equal(denied.status, 403)
  assert.deepEqual(names(), ["customDomainList"])
})

// Roles

test("roleCreateAction validates fields, checks parent role, and records attribution", async () => {
  reset({ superValid: false })
  assert.equal((await actions.roleCreateAction(event({}))).status, 400)

  reset()
  assert.equal(
    (
      await actions.roleCreateAction(
        event({ siteId: String(siteId), name: "  ", description: "", parentRoleId: "7" })
      )
    ).status,
    400
  )
  reset()
  assert.equal(
    (
      await actions.roleCreateAction(
        event({ siteId: String(siteId), name: "New", description: "", parentRoleId: "0" })
      )
    ).status,
    400
  )
  reset()
  assert.equal(
    (
      await actions.roleCreateAction(
        event(
          { siteId: String(siteId), name: "New", description: "", parentRoleId: "7" },
          null
        )
      )
    ).status,
    401
  )

  reset({ responses: { roleCreate: { role_id: 8 } } })
  const created = await actions.roleCreateAction(
    event({
      siteId: String(siteId),
      name: " New ",
      description: " Description ",
      parentRoleId: "7"
    })
  )
  assert.deepEqual(created.res, { role_id: 8 })
  assert.deepEqual(state().calls.at(-1), {
    name: "roleCreate",
    args: [
      {
        siteId,
        name: "New",
        description: "Description",
        parentRoleId: 7,
        creatingUserId: 41,
        ipAddress
      },
      { sessionToken, siteId }
    ]
  })

  reset({ roles: [] })
  const denied = await actions.roleCreateAction(
    event({ siteId: String(siteId), name: "New", description: "", parentRoleId: "7" })
  )
  assert.equal(denied.status, 403)
})

test("roleDeleteAction blocks virtual roles and passes reparenting to Deepwell", async () => {
  reset()
  assert.equal(
    (
      await actions.roleDeleteAction(
        event({ siteId: String(siteId), roleId: "7", reparentChildren: "true" }, null)
      )
    ).status,
    401
  )

  reset({ roles: [{ role_id: 7, is_virtual: true }] })
  assert.equal(
    (
      await actions.roleDeleteAction(
        event({ siteId: String(siteId), roleId: "7", reparentChildren: "true" })
      )
    ).status,
    403
  )

  reset({ responses: { roleDelete: { deleted: true } } })
  const deleted = await actions.roleDeleteAction(
    event({ siteId: String(siteId), roleId: "7", reparentChildren: "false" })
  )
  assert.deepEqual(deleted, {
    siteId,
    roleId: 7,
    reparentChildren: false,
    res: { deleted: true }
  })
  assert.deepEqual(state().calls.at(-1), {
    name: "roleDelete",
    args: [
      { siteId, roleId: 7, deletingUserId: 41, reparentChildren: false, ipAddress },
      { sessionToken, siteId }
    ]
  })
})

test("roleUpdateInfoAction validates revision and text limits after role lookup", async () => {
  reset()
  assert.equal(
    (
      await actions.roleUpdateInfoAction(
        event(
          {
            siteId: String(siteId),
            roleId: "7",
            expectedRoleRevision: "1",
            name: "x",
            description: ""
          },
          null
        )
      )
    ).status,
    401
  )

  reset({ roles: [{ role_id: 7, is_virtual: true }] })
  assert.equal(
    (
      await actions.roleUpdateInfoAction(
        event({
          siteId: String(siteId),
          roleId: "7",
          expectedRoleRevision: "1",
          name: "x",
          description: ""
        })
      )
    ).status,
    403
  )

  for (const fields of [
    { expectedRoleRevision: "", name: "x", description: "" },
    { expectedRoleRevision: "1", name: "", description: "" },
    { expectedRoleRevision: "1", name: "x".repeat(101), description: "" },
    { expectedRoleRevision: "1", name: "x", description: "x".repeat(501) }
  ]) {
    reset()
    const result = await actions.roleUpdateInfoAction(
      event({ siteId: String(siteId), roleId: "7", ...fields })
    )
    assert.equal(result.status, 400)
  }

  reset({ responses: { roleUpdateInfo: { revision: 2 } } })
  const updated = await actions.roleUpdateInfoAction(
    event({
      siteId: String(siteId),
      roleId: "7",
      expectedRoleRevision: "1",
      name: "Name",
      description: "Description"
    })
  )
  assert.deepEqual(updated.res, { revision: 2 })
})

test("rolePermissionsUpdateAction handles revision, permission JSON, cascade flags, and success", async () => {
  reset()
  assert.equal(
    (
      await actions.rolePermissionsUpdateAction(
        event({ siteId: String(siteId), roleId: "7", permissions: "[]" }, null)
      )
    ).status,
    401
  )

  reset()
  const missing = await actions.rolePermissionsUpdateAction(
    event({ siteId: String(siteId), roleId: "7", permissions: "[]" })
  )
  assert.equal(missing.status, 400)
  assert.equal(missing.data.message, "Missing role revision.")

  for (const permissions of [
    "not-json",
    "{}",
    JSON.stringify([null]),
    JSON.stringify([{ resource_type: "page" }])
  ]) {
    reset()
    const invalid = await actions.rolePermissionsUpdateAction(
      event({
        siteId: String(siteId),
        roleId: "7",
        expectedRoleRevision: "1",
        permissions
      })
    )
    assert.equal(invalid.status, 400)
    assert.equal(invalid.data.message, "Invalid permissions.")
  }

  reset()
  const valid = await actions.rolePermissionsUpdateAction(
    event({
      siteId: String(siteId),
      roleId: "7",
      expectedRoleRevision: "1",
      permissions: JSON.stringify([
        { resource_type: "page", resource_category: null, action: "view" }
      ]),
      cascadeRemovals: "off"
    })
  )
  assert.deepEqual(valid, { siteId, roleId: 7, res: true })
  assert.deepEqual(state().calls.at(-1), {
    name: "roleUpdatePermissions",
    args: [
      {
        siteId,
        roleId: 7,
        expectedRoleRevision: 1,
        permissions: [{ resource_type: "page", resource_category: null, action: "view" }],
        cascadeRemovals: false,
        updatingUserId: 41,
        ipAddress
      },
      { sessionToken, siteId }
    ]
  })
  reset({ errors: { roleUpdatePermissions: new Error("role update failed") } })
  const failed = await actions.rolePermissionsUpdateAction(
    event({
      siteId: String(siteId),
      roleId: "7",
      expectedRoleRevision: "1",
      permissions: "[]"
    })
  )
  assert.equal(failed.status, 500)
})

// Blocks

test("blockLookupAction validates lookup, session, and parallel lookup dependencies", async () => {
  reset({ superValid: false })
  assert.equal((await actions.blockLookupAction(event({}))).status, 400)
  reset()
  assert.equal(
    (await actions.blockLookupAction(event({ siteId: String(siteId), userId: "0" })))
      .status,
    400
  )
  reset()
  assert.equal(
    (
      await actions.blockLookupAction(
        event({ siteId: String(siteId), userId: "42" }, null)
      )
    ).status,
    401
  )

  reset({
    responses: {
      userDisplayName: { user_id: 42, name: "Test User" },
      siteBanGet: { relation_id: 9 }
    }
  })
  const found = await actions.blockLookupAction(
    event({ siteId: String(siteId), userId: "42" })
  )
  assert.deepEqual(found.user, { user_id: 42, name: "Test User" })
  assert.deepEqual(found.ban, { relation_id: 9 })
  assert.deepEqual(names(), ["userDisplayName", "siteBanGet"])

  reset({ errors: { siteBanGet: new Error("lookup failed") } })
  assert.equal(
    (await actions.blockLookupAction(event({ siteId: String(siteId), userId: "42" })))
      .status,
    500
  )
})

test("banSearchSettingsAction validates revision and sends actor settings", async () => {
  reset()
  assert.equal(
    (
      await actions.banSearchSettingsAction(
        event(
          {
            siteId: String(siteId),
            expectedSettingsRevision: "2",
            banSearchEnabled: "on"
          },
          null
        )
      )
    ).status,
    401
  )
  reset()
  assert.equal(
    (
      await actions.banSearchSettingsAction(
        event({
          siteId: String(siteId),
          expectedSettingsRevision: "",
          banSearchEnabled: "on"
        })
      )
    ).status,
    400
  )
  reset({ responses: { siteBanSearchUpdate: { revision: 3 } } })
  const result = await actions.banSearchSettingsAction(
    event({
      siteId: String(siteId),
      expectedSettingsRevision: "2",
      banSearchEnabled: "off"
    })
  )
  assert.deepEqual(result.res, { revision: 3 })
  assert.deepEqual(state().calls.at(-1), {
    name: "siteBanSearchUpdate",
    args: [siteId, 2, 41, ipAddress, false, { sessionToken, siteId }]
  })
  reset({ errors: { siteBanSearchUpdate: new Error("settings failed") } })
  const failed = await actions.banSearchSettingsAction(
    event({
      siteId: String(siteId),
      expectedSettingsRevision: "2",
      banSearchEnabled: "on"
    })
  )
  assert.equal(failed.status, 500)
})

test("blockSetAction rejects malformed details and emits normalized ban metadata", async () => {
  reset()
  assert.equal(
    (
      await actions.blockSetAction(
        event(
          {
            siteId: String(siteId),
            userId: "42",
            reason: "ok",
            privateReason: "",
            bannedUntil: ""
          },
          null
        )
      )
    ).status,
    401
  )
  for (const fields of [
    { userId: "0", reason: "ok", privateReason: "", bannedUntil: "" },
    { userId: "42", reason: "", privateReason: "", bannedUntil: "" },
    { userId: "42", reason: "x".repeat(201), privateReason: "", bannedUntil: "" },
    { userId: "42", reason: "ok", privateReason: "x".repeat(201), bannedUntil: "" }
  ]) {
    reset()
    assert.equal(
      (await actions.blockSetAction(event({ siteId: String(siteId), ...fields }))).status,
      400
    )
  }
  reset()
  assert.equal(
    (
      await actions.blockSetAction(
        event({
          siteId: String(siteId),
          userId: "42",
          reason: "ok",
          privateReason: "",
          bannedUntil: "2026/12/31"
        })
      )
    ).status,
    400
  )

  reset()
  const noExpiry = await actions.blockSetAction(
    event({
      siteId: String(siteId),
      userId: "42",
      reason: " ok ",
      privateReason: " note ",
      bannedUntil: ""
    })
  )
  assert.equal(noExpiry.res, true)
  assert.deepEqual(state().calls.at(-1), {
    name: "siteBanSet",
    args: [
      {
        siteId,
        userId: 42,
        publicReason: "ok",
        privateReason: "note",
        bannedUntil: null,
        createdBy: 41,
        ipAddress
      },
      { sessionToken, siteId }
    ]
  })
  reset({ errors: { siteBanSet: new Error("ban failed") } })
  const failed = await actions.blockSetAction(
    event({
      siteId: String(siteId),
      userId: "42",
      reason: "ok",
      privateReason: "",
      bannedUntil: ""
    })
  )
  assert.equal(failed.status, 500)
})

test("blockBatchAction parses bounded unique IDs, validates dates, and returns outcomes", async () => {
  reset()
  assert.equal(
    (
      await actions.blockBatchAction(
        event(
          {
            siteId: String(siteId),
            userIdsText: "42",
            reason: "ok",
            privateReason: "",
            bannedUntil: ""
          },
          null
        )
      )
    ).status,
    401
  )
  for (const userIdsText of ["", "42 42", "42 nope", "9007199254740992"]) {
    reset()
    const result = await actions.blockBatchAction(
      event({
        siteId: String(siteId),
        userIdsText,
        reason: "ok",
        privateReason: "",
        bannedUntil: ""
      })
    )
    assert.equal(result.status, 400, userIdsText)
  }
  reset()
  assert.equal(
    (
      await actions.blockBatchAction(
        event({
          siteId: String(siteId),
          userIdsText: "42",
          reason: "ok",
          privateReason: "",
          bannedUntil: "bad"
        })
      )
    ).status,
    400
  )
  reset()
  const tooMany = Array.from({ length: 101 }, (_, index) => String(index + 1)).join(",")
  assert.equal(
    (
      await actions.blockBatchAction(
        event({
          siteId: String(siteId),
          userIdsText: tooMany,
          reason: "ok",
          privateReason: "",
          bannedUntil: ""
        })
      )
    ).status,
    400
  )

  reset({
    responses: { siteBanSetBatch: { results: [{ user_id: 42, outcome: "banned" }] } }
  })
  const result = await actions.blockBatchAction(
    event({
      siteId: String(siteId),
      userIdsText: "42, 43\n999",
      reason: " cleanup ",
      privateReason: " note ",
      bannedUntil: "2026-12-31"
    })
  )
  assert.equal(result.res, true)
  assert.deepEqual(result.blockBatch.results, [{ user_id: 42, outcome: "banned" }])
  assert.deepEqual(state().calls.at(-1), {
    name: "siteBanSetBatch",
    args: [
      {
        siteId,
        userIds: [42, 43, 999],
        publicReason: "cleanup",
        privateReason: "note",
        bannedUntil: "2026-12-31",
        createdBy: 41,
        ipAddress
      },
      { sessionToken, siteId }
    ]
  })
  reset({ errors: { siteBanSetBatch: new Error("batch failed") } })
  const failed = await actions.blockBatchAction(
    event({
      siteId: String(siteId),
      userIdsText: "42",
      reason: "ok",
      privateReason: "",
      bannedUntil: ""
    })
  )
  assert.equal(failed.status, 500)
})

test("blockRemoveAction validates reason and returns Deepwell response", async () => {
  reset()
  assert.equal(
    (
      await actions.blockRemoveAction(
        event({ siteId: String(siteId), userId: "42", reason: "ok" }, null)
      )
    ).status,
    401
  )
  for (const fields of [
    { userId: "0", reason: "ok" },
    { userId: "42", reason: "" },
    { userId: "42", reason: "x".repeat(201) }
  ]) {
    reset()
    assert.equal(
      (await actions.blockRemoveAction(event({ siteId: String(siteId), ...fields })))
        .status,
      400
    )
  }
  reset({ responses: { siteBanRemove: { relation_id: 9 } } })
  const removed = await actions.blockRemoveAction(
    event({ siteId: String(siteId), userId: "42", reason: "Appealed" })
  )
  assert.deepEqual(removed.res, { relation_id: 9 })
  reset({ errors: { siteBanRemove: new Error("remove failed") } })
  const failed = await actions.blockRemoveAction(
    event({ siteId: String(siteId), userId: "42", reason: "Appealed" })
  )
  assert.equal(failed.status, 500)
})
