import assert from "node:assert/strict"
import { createRequire } from "node:module"
import { after, before, test } from "node:test"
import { pathToFileURL } from "node:url"

import type { JSONRPCParams } from "json-rpc-2.0"

import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"
import { createTestViteServer } from "./vite-test-server.ts"

type EventLike = {
  request: Request
  cookies: { get: (name: string) => string | undefined }
  getClientAddress: () => string
}

type ActionResult = {
  status?: number
  data?: Record<string, unknown>
  form?: { valid: boolean; data: Record<string, unknown> }
  [key: string]: unknown
}

type Action = (event: EventLike) => Promise<ActionResult>
type ActionSet = Record<string, Action>

const siteId = 17
const categoryId = 23
const sessionToken = "admin-action-session"
const clientAddress = "192.0.2.63"

let moduleHooks: ReturnType<typeof registerPageActionModuleHooks>
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let categoryActions: ActionSet
let moderationActions: ActionSet
let auditActions: ActionSet

const require = createRequire(import.meta.url)
const valibotUrl = pathToFileURL(require.resolve("valibot")).href
const superformsStubUrl = `data:text/javascript,${encodeURIComponent(`
  import { safeParse } from "${valibotUrl}"
  const numberFields = new Set(["siteId", "categoryId", "expectedSettingsRevision", "templatePageId", "builtinId"])
  const booleanFields = new Set(["inherit", "enabled", "caseSensitive"])
  const toData = (formData) => {
    const data = {}
    for (const [name, raw] of formData.entries()) {
      const value = String(raw)
      const converted = numberFields.has(name) ? (value === "" ? null : Number(value)) : booleanFields.has(name) ? value === "true" : value
      if (Object.hasOwn(data, name)) data[name] = Array.isArray(data[name]) ? [...data[name], converted] : [data[name], converted]
      else data[name] = converted
    }
    return data
  }
  export const superValidate = async (request, schema) => {
    const data = toData(await request.formData())
    const result = safeParse(schema, data)
    return result.success ? { valid: true, data: result.output } : { valid: false, data }
  }
  export const fail = (status, data) => ({ status, data })
  export const valibot = (schema) => schema
`)}`

before(async () => {
  if (process.env.NODE_V8_COVERAGE) {
    moduleHooks = registerPageActionModuleHooks(superformsStubUrl)
    ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
    originalClientRequest = client.request.bind(client)
    categoryActions =
      (await import("../src/lib/server/load/admin/category-settings.ts")) as unknown as ActionSet
    moderationActions =
      (await import("../src/lib/server/load/admin/filters-and-moderation.ts")) as unknown as ActionSet
    auditActions =
      (await import("../src/lib/server/load/admin/platform-and-audit.ts")) as unknown as ActionSet
  } else {
    vite = await createTestViteServer()
    ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
    originalClientRequest = client.request.bind(client)
    categoryActions = (await vite.ssrLoadModule(
      "/src/lib/server/load/admin/category-settings.ts"
    )) as ActionSet
    moderationActions = (await vite.ssrLoadModule(
      "/src/lib/server/load/admin/filters-and-moderation.ts"
    )) as ActionSet
    auditActions = (await vite.ssrLoadModule(
      "/src/lib/server/load/admin/platform-and-audit.ts"
    )) as ActionSet
  }
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (moduleHooks) moduleHooks.deregister()
  if (vite) await vite.close()
})

const actionEvent = (
  fields: Record<string, unknown>,
  token: string | undefined | null = sessionToken,
  headers: Record<string, string> = {}
): EventLike => {
  const data = new FormData()
  for (const [name, value] of Object.entries(fields)) {
    if (Array.isArray(value)) {
      for (const entry of value) data.append(name, String(entry))
    } else if (value !== undefined) {
      data.set(name, String(value))
    }
  }
  return {
    request: new Request("https://wikijump.test/--/admin", {
      method: "POST",
      body: data,
      headers: {
        "X-Wikijump-Site-Id": String(siteId),
        "X-Wikijump-Site-Slug": "test",
        ...headers
      }
    }),
    cookies: { get: () => (token === null ? undefined : token) },
    getClientAddress: () => clientAddress
  }
}

const methods = (calls: JSONRPCParams[]) => calls.map(({ method }) => method)

const setClientHandler = (
  calls: JSONRPCParams[],
  handler: (method: string, params: never, context: never) => unknown
) => {
  client.request = async (method, params, context) => {
    calls.push({ method, params, context })
    return handler(method, params as never, context as never)
  }
}

const session = { user_id: 41 }

test("category settings, moderation, and audit actions enforce boundaries and shape RPCs", async () => {
  const calls: JSONRPCParams[] = []
  setClientHandler(calls, (method) => {
    if (method === "session_get") return session
    if (method === "category_update") {
      return { category_id: categoryId, settings_revision: 8 }
    }
    return { ok: true }
  })

  const categoryCases: {
    name: string
    fields: Record<string, unknown>
    expected: Record<string, unknown>
  }[] = [
    {
      name: "discussionAction",
      fields: {
        siteId,
        categoryId,
        expectedSettingsRevision: 7,
        state: "enable"
      },
      expected: { per_page_discussion: true }
    },
    {
      name: "templateAction",
      fields: { siteId, categoryId, expectedSettingsRevision: 7, templatePageId: 91 },
      expected: { template_page_id: 91 }
    },
    {
      name: "licenseAction",
      fields: {
        siteId,
        categoryId,
        expectedSettingsRevision: 7,
        inherit: false,
        license: "cc-by-sa-3.0",
        licenseOther: ""
      },
      expected: { license: "cc-by-sa-3.0", license_other: null }
    },
    {
      name: "ratingAction",
      fields: {
        siteId,
        categoryId,
        expectedSettingsRevision: 7,
        inherit: false,
        enabled: true,
        permission: "members",
        visibility: "anonymous",
        ratingType: "plus_minus"
      },
      expected: {
        rating_enabled: true,
        rating_permission: "members",
        rating_visibility: "anonymous",
        rating_type: "plus_minus"
      }
    },
    {
      name: "navigationAction",
      fields: {
        siteId,
        categoryId,
        expectedSettingsRevision: 7,
        inherit: false,
        topBarPage: "nav:top",
        sideBarPage: "nav:side"
      },
      expected: { top_bar_page: "nav:top", side_bar_page: "nav:side" }
    },
    {
      name: "themeAction",
      fields: {
        siteId,
        categoryId,
        expectedSettingsRevision: 7,
        themeType: "custom",
        builtinId: 2,
        externalUrl: "",
        customCss: "body { color: red }"
      },
      expected: { theme: { type: "custom", css: "body { color: red }" } }
    },
    {
      name: "autonumberAction",
      fields: { siteId, categoryId, expectedSettingsRevision: 7, enabled: true },
      expected: { autonumber_enabled: true }
    }
  ]

  for (const categoryCase of categoryCases) {
    calls.length = 0
    const result = await categoryActions[categoryCase.name](
      actionEvent(categoryCase.fields)
    )
    assert.equal(result.form?.valid, true, categoryCase.name)
    assert.deepEqual(
      methods(calls),
      ["session_get", "category_update"],
      categoryCase.name
    )
    for (const [key, value] of Object.entries(categoryCase.expected)) {
      assert.deepEqual(calls[1].params[key], value, categoryCase.name)
    }
    assert.deepEqual(calls[1].context, { sessionToken, siteId }, categoryCase.name)
  }

  calls.length = 0
  const inheritedRating = await categoryActions.ratingAction(
    actionEvent({
      siteId,
      categoryId,
      expectedSettingsRevision: 7,
      inherit: true,
      enabled: true,
      permission: "members",
      visibility: "anonymous",
      ratingType: "plus_minus"
    })
  )
  assert.equal(inheritedRating.form?.valid, true)
  assert.equal(calls[1].params.rating_enabled, null)
  assert.equal(calls[1].params.rating_permission, null)
  assert.equal(calls[1].params.rating_visibility, null)
  assert.equal(calls[1].params.rating_type, null)

  for (const name of [
    "discussionAction",
    "templateAction",
    "licenseAction",
    "ratingAction",
    "navigationAction",
    "themeAction",
    "autonumberAction"
  ]) {
    const fields = categoryCases.find((entry) => entry.name === name)!.fields
    const missing = await categoryActions[name](actionEvent(fields, null))
    assert.equal(missing.status, 401, name)
  }

  const mismatch = await categoryActions.autonumberAction(
    actionEvent({
      siteId: siteId + 1,
      categoryId,
      expectedSettingsRevision: 7,
      enabled: true
    })
  )
  assert.equal(mismatch.status, 403)

  const invalid = await categoryActions.ratingAction(
    actionEvent({
      siteId,
      categoryId,
      expectedSettingsRevision: 7,
      inherit: false,
      enabled: true,
      permission: "not-a-permission",
      visibility: "anonymous",
      ratingType: "plus_minus"
    })
  )
  assert.equal(invalid.status, 400)

  setClientHandler(calls, (method) => {
    if (method === "session_get") return session
    throw Object.assign(new Error("rate limited"), { code: 1203 })
  })
  const failedCategory = await categoryActions.discussionAction(
    actionEvent({
      siteId,
      categoryId,
      expectedSettingsRevision: 7,
      state: "disable"
    })
  )
  assert.equal(failedCategory.status, 429)

  setClientHandler(calls, (method) => {
    if (method === "filter_create") return { filter_id: 5 }
    if (method === "filter_update") return { filter_id: 5, regex: "updated" }
    if (method === "filter_delete") return { filter_id: 5, deleted_at: "now" }
    if (method === "filter_restore") return { filter_id: 5, deleted_at: null }
    if (method === "slug_rule_create") return { slug_rule_id: 8 }
    if (method === "slug_rule_delete") return { slug_rule_id: 8, deleted_at: "now" }
    if (method === "moderation_review_resolve") return { review_item_id: 12 }
    return { ok: true }
  })

  calls.length = 0
  const createdFilter = await moderationActions.filterCreateAction(
    actionEvent({
      regex: "  spam  ",
      description: "  block spam  ",
      filterTypes: "User",
      caseSensitive: true,
      matchKind: "regex",
      severity: "block",
      publicReason: ""
    })
  )
  assert.equal(createdFilter.filterManagement, true)
  assert.equal(calls[0].method, "filter_create")
  assert.equal(calls[0].params.site_id, siteId)
  assert.equal(calls[0].params.regex, "spam")
  assert.equal(calls[0].params.affects_user, true)
  assert.equal(calls[0].params.case_sensitive, true)

  const platformFilter = await moderationActions.filterCreateAction(
    actionEvent({
      regex: "needle",
      description: "",
      filterTypes: "Page",
      caseSensitive: false,
      matchKind: "substring",
      severity: "flag",
      publicReason: "",
      scope: "platform"
    })
  )
  assert.equal(platformFilter.filterManagement, true)
  assert.equal(calls[1].params.site_id, null)

  const updatedFilter = await moderationActions.filterUpdateAction(
    actionEvent({
      filterId: 5,
      regex: "new",
      description: "desc",
      filterTypes: ["Email", "Message"],
      caseSensitive: false,
      matchKind: "substring",
      severity: "block",
      publicReason: "Public reason"
    })
  )
  assert.equal(updatedFilter.filterManagement, true)
  assert.equal(calls[2].method, "filter_update")
  assert.equal(calls[2].params.filter_id, 5)
  assert.equal(calls[2].params.affects_email, true)
  assert.equal(calls[2].params.affects_message, true)

  for (const [name, fields] of [
    ["filterDeleteAction", { filterId: 5 }],
    ["filterRestoreAction", { filterId: 5 }],
    ["slugRuleDeleteAction", { slugRuleId: 8 }]
  ] as const) {
    const result = await moderationActions[name](actionEvent(fields))
    assert.equal(result.filterManagement || result.slugRuleManagement, true, name)
  }

  const slug = await moderationActions.slugRuleCreateAction(
    actionEvent({ pattern: "  bad slug  ", kind: "whitelist", note: "  review  " })
  )
  assert.equal(slug.slugRuleManagement, true)
  assert.equal(calls[6].params.pattern, "bad slug")
  assert.equal(calls[6].params.note, "review")

  const resolved = await moderationActions.moderationReviewResolveAction(
    actionEvent({ reviewItemId: 12, outcome: "no_action", resolutionNote: "  checked  " })
  )
  assert.equal(resolved.moderationReview, true)
  assert.equal(calls.at(-1)!.params.resolution_note, "checked")

  for (const [name, fields, message] of [
    ["filterCreateAction", { regex: "", filterTypes: "User" }, "invalid filter regex"],
    ["filterCreateAction", { regex: "x", filterTypes: "Bad" }, "invalid filter type"],
    [
      "filterCreateAction",
      { regex: "x", filterTypes: "User", matchKind: "bad" },
      "invalid filter tier fields"
    ],
    [
      "filterCreateAction",
      { regex: "x", filterTypes: "User", matchKind: "substring", severity: "block" },
      "literal block filters require a public reason"
    ],
    [
      "filterUpdateAction",
      { filterId: 0, regex: "x", filterTypes: "User" },
      "invalid filterId"
    ],
    ["filterDeleteAction", { filterId: "nope" }, "invalid filterId"],
    [
      "slugRuleCreateAction",
      { pattern: "", kind: "blacklist" },
      "invalid slug rule pattern"
    ],
    ["slugRuleCreateAction", { pattern: "x", kind: "other" }, "invalid slug rule kind"],
    ["slugRuleDeleteAction", { slugRuleId: 0 }, "invalid slugRuleId"],
    [
      "moderationReviewResolveAction",
      { reviewItemId: 0, outcome: "no_action" },
      "invalid moderation review resolution"
    ]
  ] as const) {
    const result = await moderationActions[name](actionEvent(fields))
    assert.equal(result.status, 400, message)
    assert.equal(result.data?.message, message)
  }

  for (const name of [
    "filterCreateAction",
    "filterUpdateAction",
    "filterDeleteAction",
    "filterRestoreAction",
    "slugRuleCreateAction",
    "slugRuleDeleteAction",
    "moderationReviewResolveAction"
  ]) {
    const result = await moderationActions[name](actionEvent({}, null))
    assert.equal(result.status, 401, name)
  }

  setClientHandler(calls, (method) => {
    if (method === "platform_setting_update") return { allow_registration_override: true }
    if (method === "registration_passcode_issue") {
      return { passcode_id: 9, passcode: "secret" }
    }
    if (method === "registration_passcode_revoke") return undefined
    if (method === "audit_monitor_create") return { monitor_id: 4 }
    if (method === "audit_monitor_delete") return undefined
    return { ok: true }
  })

  const settings = await auditActions.platformSettingUpdateAction(
    actionEvent({
      allowRegistrationMode: "open",
      registrationChallengeRequiredMode: "disabled",
      allowWikidotDbImportMode: "allowed",
      allowWikidotLiveImportMode: "denied",
      wikidotLiveImportCutoff: " 2026-01-01 "
    })
  )
  assert.deepEqual(settings.settings, { allow_registration_override: true })
  const settingParams = calls.find(
    (call) => call.method === "platform_setting_update"
  )!.params
  assert.deepEqual(settingParams, {
    allow_registration: true,
    registration_challenge_required: false,
    allow_wikidot_db_import: true,
    allow_wikidot_live_import: false,
    wikidot_live_import_cutoff: "2026-01-01",
    ip_address: clientAddress
  })

  const defaults = await auditActions.platformSettingUpdateAction(
    actionEvent({
      allowRegistrationMode: "default",
      registrationChallengeRequiredMode: "default",
      allowWikidotDbImportMode: "unknown",
      wikidotLiveImportCutoff: ""
    })
  )
  assert.deepEqual(defaults.settings, { allow_registration_override: true })

  const issued = await auditActions.registrationPasscodeIssueAction(
    actionEvent({ label: "  invite ", expiresInSeconds: "bad", passcode: "  abc " })
  )
  assert.deepEqual(issued.issuedPasscode, { passcode_id: 9, passcode: "secret" })
  const issueParams = calls.find(
    (call) => call.method === "registration_passcode_issue"
  )!.params
  assert.deepEqual(issueParams, {
    label: "invite",
    expires_in_seconds: 86400,
    max_uses: null,
    passcode: "abc",
    ip_address: clientAddress
  })

  const issuedWithLimits = await auditActions.registrationPasscodeIssueAction(
    actionEvent({ expiresInSeconds: "123.9", maxUses: "4", passcode: "" })
  )
  assert.deepEqual(issuedWithLimits.issuedPasscode, {
    passcode_id: 9,
    passcode: "secret"
  })

  const revoked = await auditActions.registrationPasscodeRevokeAction(
    actionEvent({ passcodeId: 9 })
  )
  assert.equal(revoked.revokedPasscodeId, 9)

  const monitor = await auditActions.auditMonitorCreateAction(
    actionEvent({
      siteId,
      name: "  monitor ",
      eventType: "page.edit",
      eventTypePrefix: "page."
    })
  )
  assert.equal(monitor.monitor_id, undefined)
  assert.deepEqual(monitor.monitor, { monitor_id: 4 })
  const monitorParams = calls.find(
    (call) => call.method === "audit_monitor_create"
  )!.params
  assert.deepEqual(monitorParams.query, {
    scope: "site",
    site_id: siteId,
    event_type: "page.edit",
    event_type_prefix: "page.",
    limit: 25
  })

  const deleted = await auditActions.auditMonitorDeleteAction(
    actionEvent({ siteId, monitorId: 4 })
  )
  assert.equal(deleted.deletedMonitorId, 4)

  for (const [name, fields, message] of [
    ["registrationPasscodeIssueAction", { maxUses: "0" }, "invalid maxUses"],
    ["registrationPasscodeRevokeAction", { passcodeId: 0 }, "invalid passcodeId"],
    ["auditMonitorCreateAction", { siteId, name: "" }, "monitor name is required"],
    ["auditMonitorDeleteAction", { siteId, monitorId: 0 }, "invalid monitorId"]
  ] as const) {
    const result = await auditActions[name](actionEvent(fields))
    assert.equal(result.status, 400, message)
    assert.equal(result.data?.message, message)
  }

  for (const name of [
    "platformSettingUpdateAction",
    "registrationPasscodeIssueAction",
    "registrationPasscodeRevokeAction",
    "auditMonitorCreateAction",
    "auditMonitorDeleteAction"
  ]) {
    const result = await auditActions[name](actionEvent({}, null))
    assert.equal(result.status, 401, name)
  }

  const auditMismatch = await auditActions.auditMonitorDeleteAction(
    actionEvent({ siteId: siteId + 1, monitorId: 4 })
  )
  assert.equal(auditMismatch.status, 403)

  setClientHandler(calls, (method) => {
    if (method === "platform_setting_update") {
      throw Object.assign(new Error("permission denied"), { code: 3106 })
    }
    return { ok: true }
  })
  const failedPlatform = await auditActions.platformSettingUpdateAction(actionEvent({}))
  assert.equal(failedPlatform.status, 403)
})
