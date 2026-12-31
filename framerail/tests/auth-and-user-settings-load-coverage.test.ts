import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, afterEach, before, beforeEach, describe, test } from "node:test"

import { safeParse, type GenericSchema } from "valibot"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const siteHeaders = {
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "test"
}

const activeSession = {
  session_token: "test-session",
  user_id: 42,
  created_at: "2026-01-01T00:00:00.000Z",
  expires_at: "2030-01-01T00:00:00.000Z",
  ip_address: "192.0.2.10",
  user_agent: "Test-Agent/1.0",
  restricted: false
}

const REGISTER_PASSWORD = "Register-Secret-Password-2026"
const PASSWORD_CURRENT = "Current-Secret-Password-2026"
const PASSWORD_NEW = "New-Secret-Password-2026"
const LOGIN_PASSWORD = "Login-Secret-Password-2026"
const MFA_PASSWORD = "Mfa-Secret-Password-2026"

const USER_TYPE_STUB =
  'export const UserType = { Regular: "regular", System: "system", Site: "site", Bot: "bot" };'
const SUPERFORMS_STUB =
  "export default class TestSvelteComponent {};" +
  "export const superValidate = (...args) => globalThis.__wjAuthTestSuperValidate(args);" +
  "export const fail = () => ({});" +
  "export const withFiles = (value) => value;"
const ADAPTERS_STUB = "export const valibot = (schema) => schema;"

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

interface SchemaNode {
  type?: unknown
  entries?: Record<string, unknown>
  item?: unknown
  wrapped?: unknown
}

interface FormState {
  id: string
  valid: boolean
  posted: boolean
  data: Record<string, unknown>
  errors: Record<string, string[]>
}

type SuperValidateHandler = (args: unknown[]) => Promise<FormState>

interface GlobalWithSuperValidate {
  __wjAuthTestSuperValidate?: SuperValidateHandler
}

const testGlobal = globalThis as typeof globalThis & GlobalWithSuperValidate

const asRecord = (value: unknown): Record<string, unknown> => {
  assert.ok(value !== null && typeof value === "object")
  return value as Record<string, unknown>
}

const asSchemaNode = (value: unknown): SchemaNode | null =>
  value !== null && typeof value === "object" ? (value as SchemaNode) : null

const unwrapSchema = (value: unknown): SchemaNode | null => {
  let node = asSchemaNode(value)
  while (
    node &&
    ["optional", "nullable", "nullish", "undefinedable"].includes(String(node.type))
  ) {
    node = asSchemaNode(node.wrapped)
  }
  return node
}

const schemaType = (value: unknown): string | undefined => {
  const node = unwrapSchema(value)
  return typeof node?.type === "string" ? node.type : undefined
}

const coerceValue = (value: FormDataEntryValue, type: string | undefined): unknown => {
  if (typeof value !== "string") return value
  if (type === "boolean") return value !== "false" && value !== ""
  if (type === "number" || type === "integer") return Number(value)
  return value
}

const parseFormData = (formData: FormData, schema: unknown): Record<string, unknown> => {
  const root = asSchemaNode(schema)
  const entries = root?.entries && typeof root.entries === "object" ? root.entries : {}
  const grouped = new Map<string, FormDataEntryValue[]>()
  for (const [key, value] of formData.entries()) {
    grouped.set(key, [...(grouped.get(key) ?? []), value])
  }
  const data: Record<string, unknown> = {}
  for (const [key, values] of grouped) {
    const entry = Object.hasOwn(entries, key) ? entries[key] : undefined
    const base = unwrapSchema(entry)
    if (base?.type === "array") {
      const itemType = schemaType(base.item)
      data[key] = values.map((value) => coerceValue(value, itemType))
      continue
    }
    const raw = values[values.length - 1]
    if (raw !== undefined) {
      data[key] = coerceValue(raw, schemaType(entry))
    }
  }
  return data
}

const collectErrors = (issues: unknown): Record<string, string[]> => {
  if (!Array.isArray(issues)) return {}
  const errors: Record<string, string[]> = {}
  for (const issue of issues) {
    if (issue === null || typeof issue !== "object") continue
    const record = issue as { message?: unknown; path?: unknown }
    const message = typeof record.message === "string" ? record.message : "Invalid value"
    const path = Array.isArray(record.path) ? record.path : []
    const first = path[0] as { key?: unknown } | undefined
    const key = typeof first?.key === "string" ? first.key : "_errors"
    errors[key] = [...(errors[key] ?? []), message]
  }
  return errors
}

const createFormState = (
  valid: boolean,
  posted: boolean,
  data: Record<string, unknown>,
  errors: Record<string, string[]>
): FormState => ({
  id: "test-form",
  valid,
  posted,
  data,
  errors
})

const handleSuperValidate: SuperValidateHandler = async (args) => {
  if (args.length === 1) {
    return createFormState(true, false, {}, {})
  }
  const input = args[0]
  const schema = args[1]
  const options =
    args[2] !== null && typeof args[2] === "object"
      ? (args[2] as { errors?: unknown })
      : undefined
  let data: Record<string, unknown>
  let posted = false
  if (input instanceof FormData) {
    data = parseFormData(input, schema)
    posted = true
  } else if (input instanceof Request) {
    data = parseFormData(await input.formData(), schema)
    posted = true
  } else if (input !== null && typeof input === "object") {
    data = { ...(input as Record<string, unknown>) }
  } else {
    data = {}
  }
  const result = safeParse(schema as GenericSchema, data)
  if (result.success) {
    const output =
      result.output !== null && typeof result.output === "object"
        ? (result.output as Record<string, unknown>)
        : {}
    return createFormState(true, posted, output, {})
  }
  const errors = options?.errors === false ? {} : collectErrors(result.issues)
  return createFormState(false, posted, data, errors)
}

const makeFormData = (fields: Record<string, string | File | string[]>): FormData => {
  const formData = new FormData()
  for (const [key, value] of Object.entries(fields)) {
    if (Array.isArray(value)) {
      for (const item of value) formData.append(key, item)
    } else {
      formData.append(key, value)
    }
  }
  return formData
}

const makeFormRequest = (
  path: string,
  fieldsOrData: Record<string, string | File | string[]> | FormData,
  options: { userAgent?: string; headers?: Record<string, string> } = {}
): Request => {
  const body =
    fieldsOrData instanceof FormData ? fieldsOrData : makeFormData(fieldsOrData)
  const headers: Record<string, string> = {
    ...siteHeaders,
    ...(options.headers ?? {})
  }
  if (options.userAgent !== undefined) headers["User-Agent"] = options.userAgent
  return new Request(`https://wikijump.test${path}`, {
    method: "POST",
    headers,
    body
  })
}

const makeLoadRequest = (path: string, headers: Record<string, string> = {}): Request =>
  new Request(`https://wikijump.test${path}`, {
    headers: { ...siteHeaders, ...headers }
  })

const createCookies = (token?: string | null) => {
  const writes: {
    name: string
    value: string
    options: Record<string, unknown>
  }[] = []
  const cookies = {
    get: (name: string) =>
      name === "wikijump_token" && typeof token === "string" ? token : undefined,
    set: (name: string, value: string, options: Record<string, unknown>) => {
      writes.push({ name, value, options })
    }
  }
  return { cookies, writes }
}

interface RpcCall {
  method: string
  params: unknown
  context: unknown
}

type RpcHandler = (params: unknown, context: unknown) => unknown | Promise<unknown>

const rpcHandlers = (
  overrides: Record<string, RpcHandler> = {}
): Record<string, RpcHandler> => ({
  translate: () => ({}),
  ...overrides
})

const failureOf = (value: unknown) => {
  const record = asRecord(value)
  assert.equal(typeof record.status, "number")
  assert.ok(record.data !== null && typeof record.data === "object")
  return {
    status: record.status as number,
    data: record.data as Record<string, unknown>
  }
}

const formOf = (value: unknown) => {
  const record = asRecord(value)
  const form = asRecord(record.form)
  const data = asRecord(form.data)
  return { form, data }
}

const assertNoSecret = (value: unknown, secret: string) => {
  const serialized = JSON.stringify(value)
  assert.ok(typeof serialized === "string")
  assert.equal(serialized.includes(secret), false)
}

const callOf = (calls: RpcCall[], method: string, index = 0): RpcCall => {
  const matching = calls.filter((call) => call.method === method)
  const call = matching[index]
  assert.ok(call, `missing RPC call ${method}`)
  return call
}

const paramsOf = (call: RpcCall): Record<string, unknown> => asRecord(call.params)

const thrownError = (message: string, code?: number, data?: unknown) => {
  const error = new Error(message) as Error & { code?: number; data?: unknown }
  if (code !== undefined) error.code = code
  if (data !== undefined) error.data = data
  return error
}

const expectRedirect = async (run: () => Promise<unknown>, location: string) => {
  await assert.rejects(run, (error: unknown) => {
    if (error === null || typeof error !== "object") return false
    const record = error as { status?: unknown; location?: unknown }
    return record.status === 303 && record.location === location
  })
}

describe("auth and user settings load and action coverage", () => {
  let baseHooks: { deregister: () => void } | undefined
  let overrideHooks: { deregister: () => void } | undefined
  let client: (typeof import("../src/lib/server/deepwell/index.ts"))["client"]
  let originalClientRequest: typeof client.request
  let clearTranslationCache: (typeof import("../src/lib/server/deepwell/translate.ts"))["clearTranslationCache"]
  let settings: typeof import("../src/lib/server/load/user-settings.ts")
  let registration: typeof import("../src/lib/server/load/register.ts")
  let authentication: typeof import("../src/lib/server/load/login.ts")

  const installRpc = (handlers: Record<string, RpcHandler>) => {
    const calls: RpcCall[] = []
    client.request = (async (method: string, params: unknown, context: unknown) => {
      calls.push({ method, params, context })
      const handler = handlers[method]
      if (!handler) throw new Error(`Unexpected RPC method: ${method}`)
      return await handler(params, context)
    }) as unknown as typeof client.request
    return calls
  }

  before(async () => {
    baseHooks = registerNodeTestModuleHooks()
    overrideHooks = registerHooks({
      resolve(specifier, context, nextResolve) {
        if (specifier === "$lib/types") {
          return { url: dataModule(USER_TYPE_STUB), shortCircuit: true }
        }
        if (specifier === "sveltekit-superforms") {
          return { url: dataModule(SUPERFORMS_STUB), shortCircuit: true }
        }
        if (specifier === "sveltekit-superforms/adapters") {
          return { url: dataModule(ADAPTERS_STUB), shortCircuit: true }
        }
        return nextResolve(specifier, context)
      }
    })
    testGlobal.__wjAuthTestSuperValidate = handleSuperValidate
    const importFresh = async <T>(path: string): Promise<T> => {
      const url = new URL(path, import.meta.url)
      url.searchParams.set("auth-coverage-instance", "1")
      return (await import(url.href)) as T
    }
    try {
      client = (await import("../src/lib/server/deepwell/index.ts")).client
      clearTranslationCache = (await import("../src/lib/server/deepwell/translate.ts"))
        .clearTranslationCache
      settings = await importFresh<
        typeof import("../src/lib/server/load/user-settings.ts")
      >("../src/lib/server/load/user-settings.ts")
      registration = await importFresh<
        typeof import("../src/lib/server/load/register.ts")
      >("../src/lib/server/load/register.ts")
      authentication = await importFresh<
        typeof import("../src/lib/server/load/login.ts")
      >("../src/lib/server/load/login.ts")
    } catch (error) {
      overrideHooks.deregister()
      baseHooks.deregister()
      throw error
    }
    originalClientRequest = client.request.bind(client)
  })

  beforeEach(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    clearTranslationCache?.()
    testGlobal.__wjAuthTestSuperValidate = handleSuperValidate
  })

  afterEach(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    clearTranslationCache?.()
    testGlobal.__wjAuthTestSuperValidate = handleSuperValidate
  })

  after(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    overrideHooks?.deregister()
    baseHooks?.deregister()
    Reflect.deleteProperty(testGlobal, "__wjAuthTestSuperValidate")
  })

  const userSettingsParent = (user: Record<string, unknown>) =>
    (async () => ({
      locales: ["en"],
      user_session: { user: { user_id: 41, revision: 7, ...user } }
    })) as never

  test("load settings fills defaults, deduplicates locales, and loads warning tags", async () => {
    const locals = {
      requestContext: { sessionToken: "test-session", siteId: 17 }
    }
    const warningPreferences = [
      {
        tag: "scp",
        mode: "warn",
        created_at: "2026-01-01T00:00:00.000Z",
        updated_at: "2026-01-01T00:00:00.000Z"
      }
    ]
    const calls = installRpc(
      rpcHandlers({
        user_content_warning_tags_get: () => warningPreferences
      })
    )
    const result = await settings.loadUserSettings(
      userSettingsParent({
        locales: ["ja-JP", "en", "ja-JP"],
        forum_signature: "Signature",
        color_scheme: "dark",
        font_preference: "open-dyslexic",
        no_redirect: true,
        desktop_notifications_enabled: true,
        notify_forum_replies: false,
        notification_display_mode: "badge-only",
        email_verified_at: "2026-01-01T00:00:00.000Z"
      }),
      locals as never
    )
    assert.deepEqual(result.contentWarningPreferences, warningPreferences)
    assert.deepEqual(result.displaySettingsForm.data.locales, ["ja-JP", "en"])
    assert.equal(result.displaySettingsForm.data.signature, "Signature")
    assert.equal(result.displaySettingsForm.data.colorScheme, "dark")
    assert.equal(result.displaySettingsForm.data.fontPreference, "open-dyslexic")
    assert.equal(result.displaySettingsForm.data.noRedirect, true)
    assert.equal(result.displaySettingsForm.data.desktopNotificationsEnabled, true)
    assert.equal(result.displaySettingsForm.data.notifyForumReplies, false)
    assert.equal(result.displaySettingsForm.data.notificationDisplayMode, "badge-only")
    assert.equal(result.emailVerified, true)
    assert.deepEqual(
      result.userInterfaceLocales.filter((locale) => locale.value === "ja-JP"),
      [{ value: "ja-JP", label: "ja-JP (current)" }]
    )
    assert.ok(result.userInterfaceLocales.some((locale) => locale.value === "en"))
    assert.equal(result.accountSettingsLabels.heading, "Account security")
    assert.equal(result.displayPreferenceLabels.colorScheme, "Color scheme")
    const warningCall = callOf(calls, "user_content_warning_tags_get")
    assert.deepEqual(warningCall.context, locals.requestContext)
  })

  test("load settings defaults missing preferences and non-empty locale fallback", async () => {
    const translateParams: Record<string, unknown>[] = []
    installRpc(
      rpcHandlers({
        translate: (params) => {
          translateParams.push(asRecord(params))
          return {}
        }
      })
    )
    const minimal = await settings.loadUserSettings(
      userSettingsParent({
        locales: undefined,
        forum_signature: undefined,
        color_scheme: undefined,
        font_preference: undefined,
        no_redirect: undefined,
        desktop_notifications_enabled: undefined,
        notify_forum_replies: undefined,
        notification_display_mode: undefined,
        email_verified_at: null
      })
    )
    assert.deepEqual(minimal.displaySettingsForm.data.locales, ["en"])
    assert.equal(minimal.displaySettingsForm.data.signature, "")
    assert.equal(minimal.displaySettingsForm.data.colorScheme, "system")
    assert.equal(minimal.displaySettingsForm.data.fontPreference, "default")
    assert.equal(minimal.displaySettingsForm.data.noRedirect, false)
    assert.equal(minimal.displaySettingsForm.data.desktopNotificationsEnabled, false)
    assert.equal(minimal.displaySettingsForm.data.notifyForumReplies, true)
    assert.equal(minimal.displaySettingsForm.data.notificationDisplayMode, "standard")
    assert.equal(minimal.emailVerified, false)
    assert.deepEqual(minimal.contentWarningPreferences, [])
    assert.ok(Object.hasOwn(translateParams[0], "messages"))
    const emptyLocales = await settings.loadUserSettings(
      userSettingsParent({ locales: [], email_verified_at: null })
    )
    assert.deepEqual(emptyLocales.displaySettingsForm.data.locales, ["en"])
  })

  test("load settings redirects anonymous or missing user sessions", async () => {
    installRpc(rpcHandlers())
    for (const userSession of [null, undefined, { user: { user_id: 0, revision: 1 } }]) {
      await assert.rejects(
        settings.loadUserSettings((async () => ({
          locales: ["en"],
          user_session: userSession
        })) as never),
        (error: { status?: number; location?: string }) =>
          error?.status === 303 && error?.location === "/-/login"
      )
    }
  })

  const displayFields = (overrides: Record<string, string | File | string[]> = {}) => ({
    expectedUserRevision: "5",
    locales: ["ja_JP", "ja-JP", "en-US"],
    signature: "line1\r\nline2\rline3\nline4",
    colorScheme: "light",
    fontPreference: "open-dyslexic",
    noRedirect: "true",
    desktopNotificationsEnabled: "true",
    notifyForumReplies: "false",
    notificationDisplayMode: "subtle",
    ...overrides
  })

  const displayLocals = {
    requestContext: { sessionToken: "test-session", siteId: 17 }
  }

  const displayEvent = (
    fields: Record<string, string | File | string[]> = displayFields(),
    options: { token?: string; cookies?: ReturnType<typeof createCookies> } = {}
  ) => {
    const cookieState = options.cookies ?? createCookies(options.token)
    return {
      request: makeFormRequest("/-/settings?/display", fields),
      cookies: cookieState.cookies,
      getClientAddress: () => "192.0.2.63",
      locals: displayLocals,
      writes: cookieState.writes
    }
  }

  test("display settings action rejects invalid forms, long signatures, and missing sessions", async () => {
    const calls = installRpc(rpcHandlers())
    const invalidEvent = displayEvent(displayFields({ locales: [] }))
    const invalid = failureOf(
      await settings.userDisplaySettingsAction(invalidEvent as never)
    )
    assert.equal(invalid.status, 400)
    assert.equal(formOf(invalid.data).form.valid, false)
    assert.equal(calls.length, 0)

    const longSignature = failureOf(
      await settings.userDisplaySettingsAction(
        displayEvent(displayFields({ signature: "1\r\n2\r3\n4\n5" })) as never
      )
    )
    assert.equal(longSignature.status, 400)
    assert.equal(
      longSignature.data.message,
      "Forum signatures are limited to four lines."
    )
    assert.equal(calls.length, 0)

    const missingSession = failureOf(
      await settings.userDisplaySettingsAction(displayEvent() as never)
    )
    assert.equal(missingSession.status, 401)
    assert.equal(missingSession.data.message, "Authentication required.")
    assert.equal(calls.length, 0)
  })

  test("display settings action rejects empty normalized locales and session failures", async () => {
    const emptyLocalesCalls = installRpc(
      rpcHandlers({ session_get: () => activeSession })
    )
    const emptyLocales = failureOf(
      await settings.userDisplaySettingsAction(
        displayEvent(displayFields({ locales: [""] }), {
          token: "test-session"
        }) as never
      )
    )
    assert.equal(emptyLocales.status, 400)
    assert.equal(emptyLocales.data.message, "At least one display language is required.")
    assert.deepEqual(
      emptyLocalesCalls.map((call) => call.method),
      ["session_get"]
    )

    const nullSessionCalls = installRpc(rpcHandlers({ session_get: () => null }))
    const nullSession = failureOf(
      await settings.userDisplaySettingsAction(
        displayEvent(displayFields(), { token: "test-session" }) as never
      )
    )
    assert.equal(nullSession.status, 401)
    assert.equal(nullSession.data.message, "Authentication required.")
    assert.deepEqual(
      nullSessionCalls.map((call) => call.method),
      ["session_get"]
    )

    const staleCalls = installRpc(
      rpcHandlers({
        session_get: () => {
          throw thrownError("Session expired", 3001)
        }
      })
    )
    const stale = failureOf(
      await settings.userDisplaySettingsAction(
        displayEvent(displayFields(), { token: "stale-token" }) as never
      )
    )
    assert.equal(stale.status, 401)
    assert.equal(stale.data.code, 3001)
    assert.equal(stale.data.message, "Session expired")
    assert.deepEqual(
      staleCalls.map((call) => call.method),
      ["session_get"]
    )
  })

  test("display settings action persists normalized preferences and revised revisions", async () => {
    const calls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_edit: () => ({ user_id: 42, revision: 12 })
      })
    )
    const event = displayEvent(displayFields(), { token: "test-session" })
    const result = asRecord(await settings.userDisplaySettingsAction(event as never))
    const { data } = formOf(result)
    assert.deepEqual(data.locales, ["ja-JP", "en-US"])
    assert.equal(data.expectedUserRevision, 12)
    const edit = callOf(calls, "user_edit")
    assert.deepEqual(paramsOf(edit), {
      user: 42,
      ip_address: "192.0.2.63",
      bypass_filter: false,
      locales: ["ja-JP", "en-US"],
      forum_signature: "line1\nline2\nline3\nline4",
      color_scheme: "light",
      font_preference: "open-dyslexic",
      no_redirect: true,
      desktop_notifications_enabled: true,
      notify_forum_replies: false,
      notification_display_mode: "subtle",
      expected_user_revision: 5
    })
    assert.deepEqual(edit.context, displayLocals.requestContext)
    assert.deepEqual(event.writes, [])

    const secondCalls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_edit: () => ({ user_id: 42 })
      })
    )
    const blankSignature = asRecord(
      await settings.userDisplaySettingsAction(
        displayEvent(displayFields({ signature: "", locales: ["en"] }), {
          token: "test-session"
        }) as never
      )
    )
    const blankData = formOf(blankSignature).data
    assert.equal(blankData.expectedUserRevision, 5)
    assert.deepEqual(blankData.locales, ["en"])
    const secondEdit = callOf(secondCalls, "user_edit")
    assert.equal(paramsOf(secondEdit).forum_signature, null)
  })

  test("display settings action surfaces revision conflicts", async () => {
    installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_edit: () => {
          throw thrownError("User revision conflict", 4112, {
            expected_revision: 5,
            current_revision: 6
          })
        }
      })
    )
    const conflict = failureOf(
      await settings.userDisplaySettingsAction(
        displayEvent(displayFields(), { token: "test-session" }) as never
      )
    )
    assert.equal(conflict.status, 409)
    assert.equal(conflict.data.code, 4112)
    assert.equal(conflict.data.message, "User revision conflict")
    assert.equal(formOf(conflict.data).form.valid, true)
  })

  test("content warning tag set action validates tag and mode", async () => {
    const calls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_content_warning_tag_set: () => ({
          tag: "scp",
          mode: "warn",
          created_at: "2026-01-01T00:00:00.000Z",
          updated_at: "2026-01-01T00:00:00.000Z"
        })
      })
    )
    const makeEvent = (fields: Record<string, string>) => ({
      request: makeFormRequest("/-/settings?/tagSet", fields),
      cookies: createCookies("test-session").cookies,
      locals: displayLocals
    })
    const missingTag = failureOf(
      await settings.userContentWarningTagSetAction(makeEvent({ mode: "warn" }) as never)
    )
    assert.equal(missingTag.status, 400)
    assert.equal(missingTag.data.message, "Choose a tag and warning mode.")
    const invalidMode = failureOf(
      await settings.userContentWarningTagSetAction(
        makeEvent({ tag: "scp", mode: "other" }) as never
      )
    )
    assert.equal(invalidMode.status, 400)
    assert.equal(invalidMode.data.message, "Choose a tag and warning mode.")
    const missingMode = failureOf(
      await settings.userContentWarningTagSetAction(makeEvent({ tag: "scp" }) as never)
    )
    assert.equal(missingMode.status, 400)
    assert.equal(missingMode.data.message, "Choose a tag and warning mode.")
    assert.equal(calls.length, 0)

    const warn = asRecord(
      await settings.userContentWarningTagSetAction(
        makeEvent({ tag: "  scp  ", mode: "warn" }) as never
      )
    )
    assert.equal(warn.contentWarningSaved, true)
    const warnCall = callOf(calls, "user_content_warning_tag_set", 0)
    assert.deepEqual(paramsOf(warnCall), { tag: "scp", mode: "warn" })
    assert.deepEqual(warnCall.context, displayLocals.requestContext)

    const hide = asRecord(
      await settings.userContentWarningTagSetAction(
        makeEvent({ tag: "scp", mode: "hide" }) as never
      )
    )
    assert.equal(hide.contentWarningSaved, true)
    const hideCall = callOf(calls, "user_content_warning_tag_set", 1)
    assert.deepEqual(paramsOf(hideCall), { tag: "scp", mode: "hide" })
  })

  test("content warning tag set action handles missing sessions and RPC errors", async () => {
    const nullCalls = installRpc(rpcHandlers({ session_get: () => null }))
    const missing = failureOf(
      await settings.userContentWarningTagSetAction({
        request: makeFormRequest("/-/settings?/tagSet", {
          tag: "scp",
          mode: "warn"
        }),
        cookies: createCookies("test-session").cookies,
        locals: displayLocals
      } as never)
    )
    assert.equal(missing.status, 401)
    assert.equal(missing.data.message, "Authentication required.")
    assert.deepEqual(
      nullCalls.map((call) => call.method),
      ["session_get"]
    )

    installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_content_warning_tag_set: () => {
          throw thrownError("Permission denied", 3106)
        }
      })
    )
    const denied = failureOf(
      await settings.userContentWarningTagSetAction({
        request: makeFormRequest("/-/settings?/tagSet", {
          tag: "scp",
          mode: "warn"
        }),
        cookies: createCookies("test-session").cookies,
        locals: displayLocals
      } as never)
    )
    assert.equal(denied.status, 403)
    assert.equal(denied.data.code, 3106)
  })

  test("content warning tag delete action validates tag and handles session and RPC errors", async () => {
    const calls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_content_warning_tag_delete: () => true
      })
    )
    const makeEvent = (fields: Record<string, string>) => ({
      request: makeFormRequest("/-/settings?/tagDelete", fields),
      cookies: createCookies("test-session").cookies,
      locals: displayLocals
    })
    const missingTag = failureOf(
      await settings.userContentWarningTagDeleteAction(makeEvent({}) as never)
    )
    assert.equal(missingTag.status, 400)
    assert.equal(missingTag.data.message, "Choose a tag to remove.")
    const trimmedTag = failureOf(
      await settings.userContentWarningTagDeleteAction(makeEvent({ tag: "  " }) as never)
    )
    assert.equal(trimmedTag.status, 400)
    assert.equal(calls.length, 0)

    const removed = asRecord(
      await settings.userContentWarningTagDeleteAction(
        makeEvent({ tag: "  scp  " }) as never
      )
    )
    assert.equal(removed.contentWarningRemoved, true)
    const deleteCall = callOf(calls, "user_content_warning_tag_delete")
    assert.deepEqual(paramsOf(deleteCall), { tag: "scp" })
    assert.deepEqual(deleteCall.context, displayLocals.requestContext)

    installRpc(rpcHandlers({ session_get: () => null }))
    const missingSession = failureOf(
      await settings.userContentWarningTagDeleteAction(makeEvent({ tag: "scp" }) as never)
    )
    assert.equal(missingSession.status, 401)

    installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_content_warning_tag_delete: () => {
          throw thrownError("Tag delete failed")
        }
      })
    )
    const failed = failureOf(
      await settings.userContentWarningTagDeleteAction(makeEvent({ tag: "scp" }) as never)
    )
    assert.equal(failed.status, 500)
    assert.equal(failed.data.message, "Tag delete failed")
  })

  test("locale switch return-to sanitizer rejects unsafe destinations", () => {
    assert.equal(settings.sanitizeLocaleSwitchReturnTo(""), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("relative"), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("//evil.example"), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("/ok\\bad"), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("/ok\u0000bad"), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("/ok\u001fbad"), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("/ok\u007fbad"), "/")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("/x/y?z=1#frag"), "/x/y?z=1#frag")
    assert.equal(settings.sanitizeLocaleSwitchReturnTo("/"), "/")
  })

  test("locale switch return-to sanitizer rejects cross-origin and unparsable URLs", () => {
    const OriginalUrl = globalThis.URL
    try {
      globalThis.URL = class {
        origin = "https://elsewhere.invalid"
        pathname = "/safe"
        search = ""
        hash = ""
      } as unknown as typeof URL
      assert.equal(settings.sanitizeLocaleSwitchReturnTo("/safe"), "/")
      globalThis.URL = class {
        constructor() {
          throw new TypeError("invalid url")
        }
      } as unknown as typeof URL
      assert.equal(settings.sanitizeLocaleSwitchReturnTo("/safe"), "/")
    } finally {
      globalThis.URL = OriginalUrl
    }
  })

  const localeFields = (overrides: Record<string, string> = {}) => ({
    locale: "ja",
    returnTo: "/dashboard",
    ...overrides
  })

  const localeEvent = (
    fields: Record<string, string> = localeFields(),
    token: string | null = "test-session"
  ) => ({
    request: makeFormRequest("/-/settings?/locale", fields),
    cookies: createCookies(token).cookies,
    getClientAddress: () => "192.0.2.63",
    locals: displayLocals
  })

  test("locale switch action validates forms, session, account, and redirects safely", async () => {
    const invalidCalls = installRpc(rpcHandlers())
    const invalid = failureOf(
      await settings.userLocaleSwitchAction(
        localeEvent(localeFields({ locale: "xx" })) as never
      )
    )
    assert.equal(invalid.status, 400)
    assert.equal(formOf(invalid.data).form.valid, false)
    assert.equal(invalidCalls.length, 0)

    const missingSession = failureOf(
      await settings.userLocaleSwitchAction(localeEvent(localeFields(), null) as never)
    )
    assert.equal(missingSession.status, 401)
    assert.equal(missingSession.data.message, "Authentication required.")
    assert.equal(invalidCalls.length, 0)

    installRpc(rpcHandlers({ session_get: () => null }))
    const nullSession = failureOf(
      await settings.userLocaleSwitchAction(localeEvent() as never)
    )
    assert.equal(nullSession.status, 401)

    installRpc(
      rpcHandlers({
        session_get: () => {
          throw thrownError("Session expired", 3001)
        }
      })
    )
    const stale = failureOf(await settings.userLocaleSwitchAction(localeEvent() as never))
    assert.equal(stale.status, 401)
    assert.equal(stale.data.code, 3001)

    const nullAccountCalls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_get: () => null,
        user_edit: () => ({ user_id: 42 })
      })
    )
    await expectRedirect(
      async () => settings.userLocaleSwitchAction(localeEvent() as never),
      "/dashboard"
    )
    assert.deepEqual(
      nullAccountCalls.map((call) => call.method),
      ["session_get", "user_get", "user_edit"]
    )
    const userGetCall = callOf(nullAccountCalls, "user_get")
    assert.deepEqual(paramsOf(userGetCall), { user: 42 })
    assert.deepEqual(userGetCall.context, displayLocals.requestContext)
    const editCall = callOf(nullAccountCalls, "user_edit")
    assert.deepEqual(paramsOf(editCall), {
      user: 42,
      ip_address: "192.0.2.63",
      bypass_filter: false,
      locales: ["ja"]
    })

    const reorderCalls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_get: () => ({ user_id: 42, locales: ["ja", "en", "ja"] }),
        user_edit: () => ({ user_id: 42 })
      })
    )
    await expectRedirect(
      async () =>
        settings.userLocaleSwitchAction(
          localeEvent(localeFields({ returnTo: "//evil.example" })) as never
        ),
      "/"
    )
    const reorderEdit = callOf(reorderCalls, "user_edit")
    assert.deepEqual(paramsOf(reorderEdit).locales, ["ja", "en"])

    installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_get: () => {
          throw thrownError("User lookup failed")
        }
      })
    )
    const lookupFailure = failureOf(
      await settings.userLocaleSwitchAction(localeEvent() as never)
    )
    assert.equal(lookupFailure.status, 500)
    assert.equal(lookupFailure.data.message, "User lookup failed")

    installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_get: () => ({ user_id: 42, locales: "not-an-array" }),
        user_edit: () => {
          throw thrownError("User revision conflict", 4112)
        }
      })
    )
    const editFailure = failureOf(
      await settings.userLocaleSwitchAction(localeEvent() as never)
    )
    assert.equal(editFailure.status, 409)
    assert.equal(editFailure.data.code, 4112)
    assert.equal(formOf(editFailure.data).form.valid, true)
  })

  const passwordFields = (overrides: Record<string, string> = {}) => ({
    currentPassword: PASSWORD_CURRENT,
    newPassword: PASSWORD_NEW,
    confirmPassword: PASSWORD_NEW,
    ...overrides
  })

  const passwordEvent = (
    fields: Record<string, string> = passwordFields(),
    token: string | null = "test-session"
  ) => ({
    request: makeFormRequest("/-/settings?/password", fields),
    cookies: createCookies(token).cookies,
    getClientAddress: () => "192.0.2.63",
    locals: displayLocals
  })

  test("password change action rejects invalid and missing-session submissions without leaks", async () => {
    const calls = installRpc(rpcHandlers())
    const mismatchSecret = "Mismatch-Secret-2026"
    const mismatch = failureOf(
      await settings.userPasswordChangeAction(
        passwordEvent(passwordFields({ confirmPassword: mismatchSecret })) as never
      )
    )
    assert.equal(mismatch.status, 400)
    const mismatchForm = formOf(mismatch.data)
    assert.equal(mismatchForm.data.currentPassword, "")
    assert.equal(mismatchForm.data.newPassword, "")
    assert.equal(mismatchForm.data.confirmPassword, "")
    assertNoSecret(mismatch.data, PASSWORD_CURRENT)
    assertNoSecret(mismatch.data, PASSWORD_NEW)
    assertNoSecret(mismatch.data, mismatchSecret)

    const shortSecret = "tiny-secret"
    const shortPassword = failureOf(
      await settings.userPasswordChangeAction(
        passwordEvent(
          passwordFields({ newPassword: shortSecret, confirmPassword: shortSecret })
        ) as never
      )
    )
    assert.equal(shortPassword.status, 400)
    assertNoSecret(shortPassword.data, shortSecret)
    assert.equal(calls.length, 0)

    const missingSession = failureOf(
      await settings.userPasswordChangeAction(
        passwordEvent(passwordFields(), null) as never
      )
    )
    assert.equal(missingSession.status, 401)
    assert.equal(missingSession.data.message, "Authentication required.")
    assert.equal(formOf(missingSession.data).data.newPassword, "")
    assertNoSecret(missingSession.data, PASSWORD_NEW)
    assert.equal(calls.length, 0)
  })

  test("password change action handles session failures, success, and backend errors", async () => {
    installRpc(rpcHandlers({ session_get: () => null }))
    const nullSession = failureOf(
      await settings.userPasswordChangeAction(passwordEvent() as never)
    )
    assert.equal(nullSession.status, 401)
    assert.equal(nullSession.data.message, "Authentication required.")
    assert.equal(formOf(nullSession.data).data.currentPassword, "")
    assertNoSecret(nullSession.data, PASSWORD_CURRENT)

    installRpc(
      rpcHandlers({
        session_get: () => {
          throw thrownError("Session expired", 3001)
        }
      })
    )
    const stale = failureOf(
      await settings.userPasswordChangeAction(passwordEvent() as never)
    )
    assert.equal(stale.status, 401)
    assert.equal(stale.data.code, 3001)
    assert.equal(formOf(stale.data).data.currentPassword, "")

    const successCalls = installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_password_change: () => ({
          password_changed: true,
          other_sessions_revoked: 2
        })
      })
    )
    const success = asRecord(
      await settings.userPasswordChangeAction(passwordEvent() as never)
    )
    assert.equal(success.passwordChanged, true)
    assert.equal(success.otherSessionsRevoked, 2)
    const successForm = formOf(success)
    assert.equal(successForm.data.currentPassword, "")
    assert.equal(successForm.data.newPassword, "")
    assert.equal(successForm.data.confirmPassword, "")
    assertNoSecret(success, PASSWORD_CURRENT)
    assertNoSecret(success, PASSWORD_NEW)
    assert.deepEqual(
      successCalls.map((call) => call.method),
      ["session_get", "user_password_change"]
    )
    const changeCall = callOf(successCalls, "user_password_change")
    assert.deepEqual(paramsOf(changeCall), {
      current_password: PASSWORD_CURRENT,
      new_password: PASSWORD_NEW,
      ip_address: "192.0.2.63"
    })
    assert.deepEqual(changeCall.context, displayLocals.requestContext)

    installRpc(
      rpcHandlers({
        session_get: () => activeSession,
        user_password_change: () => {
          throw thrownError(`Invalid current password ${PASSWORD_CURRENT}`, 3000, {
            echo: PASSWORD_NEW
          })
        }
      })
    )
    const failure = failureOf(
      await settings.userPasswordChangeAction(passwordEvent() as never)
    )
    assert.equal(failure.status, 401)
    assert.equal(failure.data.code, 3000)
    assert.equal(formOf(failure.data).data.currentPassword, "")
    assertNoSecret(failure.data, PASSWORD_CURRENT)
    assertNoSecret(failure.data, PASSWORD_NEW)
  })

  const registrationInfo = (overrides: Record<string, unknown> = {}) => ({
    registration_open: true,
    ...overrides
  })

  const registerFields = (overrides: Record<string, string | File | string[]> = {}) => ({
    username: "new-user",
    email: "new-user@example.test",
    password: REGISTER_PASSWORD,
    confirmPassword: REGISTER_PASSWORD,
    ...overrides
  })

  const registrationChallenge = {
    token: "replacement-token",
    operation: "add",
    left_operand: 1,
    right_operand: 2,
    expires_at: "2030-01-01T00:00:00.000Z"
  }

  const registerLoad = (loggedIn: boolean) => async () => ({
    locales: ["en"],
    user_session: loggedIn ? { user: { user_id: 41 } } : null
  })

  test("register load handles logged-in, closed, passcode, and challenge states", async () => {
    const calls = installRpc(
      rpcHandlers({
        info: () => registrationInfo(),
        registration_challenge_issue: () => registrationChallenge
      })
    )
    const open = await registration.loadRegisterPage(
      makeLoadRequest("/-/register"),
      registerLoad(false) as never,
      "192.0.2.10"
    )
    assert.equal(open.isLoggedIn, false)
    assert.equal(open.registrationOpen, true)
    assert.equal(open.registrationMode, "open")
    assert.equal(open.registrationChallengeRequired, false)
    assert.equal(open.registrationChallenge, null)
    assert.equal(open.userInterfaceLocales.length, 6)
    assert.equal(typeof open.legalDestinations.termsOfService, "string")
    assert.equal(typeof open.legalDestinations.privacyPolicy, "string")
    assert.equal(
      calls.some((call) => call.method === "registration_challenge_issue"),
      false
    )

    installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_open: false })
      })
    )
    const closed = await registration.loadRegisterPage(
      makeLoadRequest("/-/register"),
      registerLoad(true) as never,
      "192.0.2.10"
    )
    assert.equal(closed.isLoggedIn, true)
    assert.equal(closed.registrationMode, "closed")
    assert.equal(closed.registrationChallenge, null)

    installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_open: false,
            registration_mode: "passcode"
          })
      })
    )
    const passcode = await registration.loadRegisterPage(
      makeLoadRequest("/-/register"),
      registerLoad(false) as never,
      "192.0.2.10"
    )
    assert.equal(passcode.registrationMode, "passcode")

    const challengeCalls = installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_challenge_required: true
          }),
        registration_challenge_issue: () => registrationChallenge
      })
    )
    const challenged = await registration.loadRegisterPage(
      makeLoadRequest("/-/register"),
      registerLoad(false) as never,
      "192.0.2.10"
    )
    assert.equal(challenged.registrationChallengeRequired, true)
    assert.deepEqual(challenged.registrationChallenge, registrationChallenge)
    const issueCall = callOf(challengeCalls, "registration_challenge_issue")
    assert.deepEqual(paramsOf(issueCall), { ip_address: "192.0.2.10" })

    const closedChallengeCalls = installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_mode: "closed",
            registration_challenge_required: true
          })
      })
    )
    const closedChallenge = await registration.loadRegisterPage(
      makeLoadRequest("/-/register"),
      registerLoad(false) as never,
      "192.0.2.10"
    )
    assert.equal(closedChallenge.registrationChallengeRequired, true)
    assert.equal(closedChallenge.registrationChallenge, null)
    assert.equal(
      closedChallengeCalls.some((call) => call.method === "registration_challenge_issue"),
      false
    )
  })

  const reloadEvent = (fields: Record<string, string | File | string[]> = {}) => ({
    request: makeFormRequest("/-/register?/reloadChallenge", {
      ...registerFields(),
      ...fields
    }),
    getClientAddress: () => "192.0.2.20"
  })

  test("challenge reload issues, skips, and tolerates failed replacement challenges", async () => {
    const calls = installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_mode: "open",
            registration_challenge_required: true
          }),
        registration_challenge_issue: () => registrationChallenge
      })
    )
    const reloaded = asRecord(
      await registration.reloadRegistrationChallengeAction(
        reloadEvent({
          challengeToken: "old-token",
          challengeResponse: "42"
        }) as never
      )
    )
    assert.equal(reloaded.registrationChallengeReloaded, true)
    assert.deepEqual(reloaded.registrationChallenge, registrationChallenge)
    const reloadForm = formOf(reloaded)
    assert.equal(reloadForm.data.challengeToken, "")
    assert.equal(reloadForm.data.challengeResponse, "")
    assert.equal(reloadForm.data.password, "")
    assert.equal(reloadForm.data.confirmPassword, "")
    assertNoSecret(reloaded, REGISTER_PASSWORD)
    const issueCall = callOf(calls, "registration_challenge_issue")
    assert.deepEqual(paramsOf(issueCall), { ip_address: "192.0.2.20" })

    installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_open: false })
      })
    )
    const closed = asRecord(
      await registration.reloadRegistrationChallengeAction(reloadEvent() as never)
    )
    assert.equal(closed.registrationChallengeReloaded, false)
    assert.equal(closed.registrationChallenge, null)

    installRpc(
      rpcHandlers({
        info: () => registrationInfo()
      })
    )
    const open = asRecord(
      await registration.reloadRegistrationChallengeAction(reloadEvent() as never)
    )
    assert.equal(open.registrationChallengeReloaded, false)

    const closedModeCalls = installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_mode: "closed",
            registration_challenge_required: true
          })
      })
    )
    const closedMode = asRecord(
      await registration.reloadRegistrationChallengeAction(reloadEvent() as never)
    )
    assert.equal(closedMode.registrationChallengeReloaded, false)
    assert.equal(
      closedModeCalls.some((call) => call.method === "registration_challenge_issue"),
      false
    )

    installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_challenge_required: true
          }),
        registration_challenge_issue: () => {
          throw thrownError("challenge issue unavailable")
        }
      })
    )
    const failedIssue = asRecord(
      await registration.reloadRegistrationChallengeAction(reloadEvent() as never)
    )
    assert.equal(failedIssue.registrationChallengeReloaded, false)
    assert.equal(failedIssue.registrationChallenge, null)
  })

  const registerActionEvent = (
    fields: Record<string, string | File | string[]> = registerFields(),
    ipAddress = "192.0.2.99"
  ) => ({
    request: makeFormRequest("/-/register", fields),
    getClientAddress: () => ipAddress
  })

  test("register action rejects invalid forms, mismatched passwords, short passwords, and unsupported locales", async () => {
    const calls = installRpc(rpcHandlers())
    const mismatchSecret = "Mismatch-Register-Secret-2026"
    const invalidCases = [
      registerFields({ password: "short-password", confirmPassword: "short-password" }),
      registerFields({ confirmPassword: mismatchSecret }),
      registerFields({ locale: ["xx"] })
    ]
    for (const fields of invalidCases) {
      const failure = failureOf(
        await registration.registerAction(registerActionEvent(fields) as never)
      )
      assert.equal(failure.status, 400)
      const form = formOf(failure.data)
      assert.equal(form.data.password, "")
      assert.equal(form.data.confirmPassword, "")
      assertNoSecret(failure.data, "short-password")
      assertNoSecret(failure.data, mismatchSecret)
      assertNoSecret(failure.data, REGISTER_PASSWORD)
    }
    assert.equal(calls.length, 0)
  })

  test("register action rejects closed registration and missing or whitespace passcodes", async () => {
    const closedCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_open: false })
      })
    )
    const closed = failureOf(
      await registration.registerAction(registerActionEvent() as never)
    )
    assert.equal(closed.status, 403)
    assert.equal(formOf(closed.data).data.password, "")
    assertNoSecret(closed.data, REGISTER_PASSWORD)
    assert.deepEqual(
      closedCalls.map((call) => call.method),
      ["info"]
    )

    const passcodeCalls = installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_open: false,
            registration_mode: "passcode"
          })
      })
    )
    const missingPasscode = failureOf(
      await registration.registerAction(registerActionEvent() as never)
    )
    assert.equal(missingPasscode.status, 400)
    assert.equal(missingPasscode.data.message, "A registration passcode is required.")
    const whitespacePasscode = failureOf(
      await registration.registerAction(
        registerActionEvent(registerFields({ passcode: "   " })) as never
      )
    )
    assert.equal(whitespacePasscode.status, 400)
    assert.deepEqual(
      passcodeCalls.map((call) => call.method),
      ["info", "info"]
    )
  })

  test("register action reports honeypots with and without challenge requirements", async () => {
    const plainCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo()
      })
    )
    const plain = failureOf(
      await registration.registerAction(
        registerActionEvent(registerFields({ leaveBlank: "on" })) as never
      )
    )
    assert.equal(plain.status, 400)
    assert.equal(Object.hasOwn(plain.data, "registrationFailed"), false)
    assert.equal(formOf(plain.data).data.password, "")
    assert.deepEqual(
      plainCalls.map((call) => call.method),
      ["info"]
    )

    const challengeCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_issue: () => registrationChallenge,
        user_create: () => {
          throw new Error("user_create must not run for honeypot")
        },
        registration_challenge_verify: () => {
          throw new Error("verify must not run for honeypot")
        }
      })
    )
    const challenged = failureOf(
      await registration.registerAction(
        registerActionEvent(registerFields({ leaveBlank: "1" })) as never
      )
    )
    assert.equal(challenged.status, 400)
    assert.equal(challenged.data.registrationFailed, true)
    assert.deepEqual(challenged.data.registrationChallenge, registrationChallenge)
    assertNoSecret(challenged.data, REGISTER_PASSWORD)
    const issueCall = callOf(challengeCalls, "registration_challenge_issue")
    assert.deepEqual(paramsOf(issueCall), { ip_address: "192.0.2.99" })
    assert.equal(
      challengeCalls.some((call) => call.method === "user_create"),
      false
    )
    assert.equal(
      challengeCalls.some((call) => call.method === "registration_challenge_verify"),
      false
    )
  })

  test("register action succeeds with default locales, passcodes, and email verification failures", async () => {
    const defaultCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo(),
        user_create: () => ({ user_id: 77, slug: "new-user" }),
        email_verify_issue: () => {
          throw new Error("email service unavailable")
        }
      })
    )
    const created = asRecord(
      await registration.registerAction(registerActionEvent() as never)
    )
    assert.equal(created.isRegistered, true)
    assert.deepEqual(created.res, { user_id: 77, slug: "new-user" })
    const createdForm = formOf(created)
    assert.equal(createdForm.data.password, "")
    assert.equal(createdForm.data.confirmPassword, "")
    assertNoSecret(created, REGISTER_PASSWORD)
    const createCall = callOf(defaultCalls, "user_create")
    assert.deepEqual(paramsOf(createCall), {
      user_type: "regular",
      name: "new-user",
      email: "new-user@example.test",
      locales: ["en"],
      password: REGISTER_PASSWORD,
      ip_address: "192.0.2.99",
      bypass_filter: false,
      bypass_email_verification: false
    })
    const emailCall = callOf(defaultCalls, "email_verify_issue")
    assert.deepEqual(paramsOf(emailCall), {
      email: "new-user@example.test",
      username: "new-user",
      ip_address: "192.0.2.99"
    })

    const passcodeCalls = installRpc(
      rpcHandlers({
        info: () =>
          registrationInfo({
            registration_open: false,
            registration_mode: "passcode"
          }),
        user_create: () => ({ user_id: 78, slug: "passcode-user" }),
        email_verify_issue: () => undefined
      })
    )
    const passcodeCreated = asRecord(
      await registration.registerAction(
        registerActionEvent(
          registerFields({
            passcode: "  SECRET-CODE-123  ",
            locale: ["en", "ja"]
          })
        ) as never
      )
    )
    assert.equal(passcodeCreated.isRegistered, true)
    const passcodeCall = callOf(passcodeCalls, "user_create")
    assert.deepEqual(paramsOf(passcodeCall), {
      user_type: "regular",
      name: "new-user",
      email: "new-user@example.test",
      locales: ["en", "ja"],
      password: REGISTER_PASSWORD,
      ip_address: "192.0.2.99",
      passcode: "SECRET-CODE-123",
      bypass_filter: false,
      bypass_email_verification: false
    })
  })

  test("register action rejects missing challenge fields", async () => {
    const calls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_issue: () => registrationChallenge
      })
    )
    for (const fields of [
      registerFields({ challengeResponse: "41" }),
      registerFields({ challengeToken: "token-present", challengeResponse: "   " })
    ]) {
      const failure = failureOf(
        await registration.registerAction(registerActionEvent(fields) as never)
      )
      assert.equal(failure.status, 400)
      assert.equal(failure.data.registrationFailed, true)
      assert.deepEqual(failure.data.registrationChallenge, registrationChallenge)
      assertNoSecret(failure.data, REGISTER_PASSWORD)
    }
    assert.equal(calls.filter((call) => call.method === "user_create").length, 0)
    assert.equal(
      calls.filter((call) => call.method === "registration_challenge_verify").length,
      0
    )
  })

  test("register action verifies challenges and forwards proofs to user creation", async () => {
    const calls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => ({ proof_token: "proof-token-1" }),
        user_create: () => ({ user_id: 79, slug: "challenged-user" }),
        email_verify_issue: () => undefined
      })
    )
    const created = asRecord(
      await registration.registerAction(
        registerActionEvent(
          registerFields({
            challengeToken: "  token-1  ",
            challengeResponse: " 41 ",
            locale: ["en", "ja"]
          })
        ) as never
      )
    )
    assert.equal(created.isRegistered, true)
    const verifyCall = callOf(calls, "registration_challenge_verify")
    assert.deepEqual(paramsOf(verifyCall), {
      token: "token-1",
      response: "41",
      ip_address: "192.0.2.99"
    })
    const createCall = callOf(calls, "user_create")
    assert.deepEqual(paramsOf(createCall), {
      user_type: "regular",
      name: "new-user",
      email: "new-user@example.test",
      locales: ["en", "ja"],
      password: REGISTER_PASSWORD,
      ip_address: "192.0.2.99",
      registration_proof: "proof-token-1",
      bypass_filter: false,
      bypass_email_verification: false
    })

    const emptyProofCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => ({ proof_token: "" }),
        user_create: () => ({ user_id: 80, slug: "empty-proof-user" }),
        email_verify_issue: () => undefined
      })
    )
    const emptyProof = asRecord(
      await registration.registerAction(
        registerActionEvent(
          registerFields({
            challengeToken: "token-2",
            challengeResponse: "42"
          })
        ) as never
      )
    )
    assert.equal(emptyProof.isRegistered, true)
    const emptyProofCreate = callOf(emptyProofCalls, "user_create")
    assert.equal(Object.hasOwn(paramsOf(emptyProofCreate), "registration_proof"), false)
  })

  test("register action rejects invalid and failing challenge verification", async () => {
    installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => {
          throw thrownError("Expired challenge", 4114)
        },
        registration_challenge_issue: () => registrationChallenge,
        user_create: () => {
          throw new Error("user_create must not run")
        }
      })
    )
    const invalidChallenge = failureOf(
      await registration.registerAction(
        registerActionEvent(
          registerFields({ challengeToken: "token", challengeResponse: "42" })
        ) as never
      )
    )
    assert.equal(invalidChallenge.status, 400)
    assert.equal(invalidChallenge.data.registrationFailed, true)
    assert.deepEqual(invalidChallenge.data.registrationChallenge, registrationChallenge)
    assertNoSecret(invalidChallenge.data, REGISTER_PASSWORD)

    const secret = REGISTER_PASSWORD
    const verifyCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => {
          throw thrownError(`Challenge verification failed ${secret}`, 500, {
            echo: secret
          })
        }
      })
    )
    const failedVerify = failureOf(
      await registration.registerAction(
        registerActionEvent(
          registerFields({ challengeToken: "token", challengeResponse: "42" })
        ) as never
      )
    )
    assert.equal(failedVerify.status, 500)
    assert.equal(failedVerify.data.code, 500)
    assert.equal(formOf(failedVerify.data).data.password, "")
    assertNoSecret(failedVerify.data, secret)
    assert.match(String(failedVerify.data.message), /Challenge verification failed/u)
    assert.equal(verifyCalls.filter((call) => call.method === "user_create").length, 0)
  })

  test("register action rejects user creation failures with challenge-aware replacement layers", async () => {
    const rateLimitedCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => ({ proof_token: "proof" }),
        registration_challenge_issue: () => registrationChallenge,
        user_create: () => {
          throw thrownError("Too many attempts", 1203)
        }
      })
    )
    const rateLimited = failureOf(
      await registration.registerAction(
        registerActionEvent(
          registerFields({ challengeToken: "token", challengeResponse: "42" })
        ) as never
      )
    )
    assert.equal(rateLimited.status, 400)
    assert.equal(rateLimited.data.registrationFailed, true)
    assert.deepEqual(rateLimited.data.registrationChallenge, registrationChallenge)
    assert.equal(
      rateLimitedCalls.filter((call) => call.method === "email_verify_issue").length,
      0
    )

    installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => ({ proof_token: "proof" }),
        registration_challenge_issue: () => registrationChallenge,
        user_create: () => {
          throw thrownError("Challenge invalidated", 4114)
        }
      })
    )
    const invalidated = failureOf(
      await registration.registerAction(
        registerActionEvent(
          registerFields({ challengeToken: "token", challengeResponse: "42" })
        ) as never
      )
    )
    assert.equal(invalidated.status, 400)
    assert.equal(invalidated.data.registrationFailed, true)
    assert.deepEqual(invalidated.data.registrationChallenge, registrationChallenge)

    const noChallengeRateCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo(),
        user_create: () => {
          throw thrownError("Too many attempts", 1203)
        }
      })
    )
    const noChallengeRate = failureOf(
      await registration.registerAction(registerActionEvent() as never)
    )
    assert.equal(noChallengeRate.status, 429)
    assert.equal(noChallengeRate.data.code, 1203)
    assert.equal(noChallengeRate.data.registrationChallenge, null)
    assertNoSecret(noChallengeRate.data, REGISTER_PASSWORD)
    assert.equal(
      noChallengeRateCalls.some((call) => call.method === "registration_challenge_issue"),
      false
    )
  })

  test("register action maps existing users and generic user creation errors", async () => {
    const existsCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => ({ proof_token: "proof" }),
        registration_challenge_issue: () => registrationChallenge,
        user_create: () => {
          throw thrownError("Username is already in use", 2100, {
            field: "username"
          })
        }
      })
    )
    const exists = failureOf(
      await registration.registerAction(
        registerActionEvent(
          registerFields({ challengeToken: "token", challengeResponse: "42" })
        ) as never
      )
    )
    assert.equal(exists.status, 400)
    assert.equal(exists.data.code, 2100)
    assert.equal(exists.data.message, "Username is already in use")
    assert.deepEqual(exists.data.data, { field: "username" })
    assert.deepEqual(exists.data.registrationChallenge, registrationChallenge)
    assertNoSecret(exists.data, REGISTER_PASSWORD)
    const existsIssue = callOf(existsCalls, "registration_challenge_issue")
    assert.deepEqual(paramsOf(existsIssue), { ip_address: "192.0.2.99" })

    const secret = REGISTER_PASSWORD
    const genericCalls = installRpc(
      rpcHandlers({
        info: () => registrationInfo({ registration_challenge_required: true }),
        registration_challenge_verify: () => ({ proof_token: "proof" }),
        registration_challenge_issue: () => registrationChallenge,
        user_create: () => {
          throw thrownError(`Creation failed ${secret}`, 500, { echo: secret })
        }
      })
    )
    const generic = failureOf(
      await registration.registerAction(
        registerActionEvent(
          registerFields({ challengeToken: "token", challengeResponse: "42" })
        ) as never
      )
    )
    assert.equal(generic.status, 500)
    assert.equal(generic.data.code, 500)
    assert.deepEqual(generic.data.registrationChallenge, registrationChallenge)
    assert.equal(formOf(generic.data).data.password, "")
    assertNoSecret(generic.data, secret)
    assert.match(String(generic.data.message), /Creation failed/u)
    assert.equal(
      genericCalls.filter((call) => call.method === "email_verify_issue").length,
      0
    )
  })

  const loginFields = (overrides: Record<string, string> = {}) => ({
    nameOrEmail: "login-user",
    password: LOGIN_PASSWORD,
    ...overrides
  })

  const loginEvent = (
    fields: Record<string, string | File | string[]> | FormData = loginFields(),
    options: { token?: string; userAgent?: string; ip?: string } = {}
  ) => {
    const cookieState = createCookies(options.token)
    return {
      request: makeFormRequest("/-/login", fields, {
        userAgent: options.userAgent
      }),
      getClientAddress: () => options.ip ?? "203.0.113.5",
      cookies: cookieState.cookies,
      writes: cookieState.writes
    }
  }

  test("login load builds translations, MFA labels, and login form for anonymous and logged-in users", async () => {
    const translateCalls: Record<string, unknown>[] = []
    installRpc(
      rpcHandlers({
        translate: (params) => {
          const record = asRecord(params)
          translateCalls.push(record)
          const messages = asRecord(record.messages)
          if (Object.hasOwn(messages, "mfa-code")) {
            return { "mfa-code": "One-time code" }
          }
          return { login: "Log in", cancel: "Cancel" }
        }
      })
    )
    const request = makeLoadRequest("/-/login", { "Accept-Language": "ja,en" })
    const anonymous = await authentication.loadLoginPage(request, (async () => ({
      locales: ["ja", "en"],
      user_session: null
    })) as never)
    assert.equal(anonymous.isLoggedIn, false)
    assert.equal(anonymous.internationalization.login, "Log in")
    assert.equal(anonymous.internationalization["mfa-code"], "One-time code")
    assert.equal(anonymous.loginForm.valid, true)

    const loggedIn = await authentication.loadLoginPage(request, (async () => ({
      locales: ["ja", "en"],
      user_session: { user: { user_id: 42 } }
    })) as never)
    assert.equal(loggedIn.isLoggedIn, true)
    assert.ok(
      translateCalls.some((call) => Object.hasOwn(asRecord(call.messages), "mfa-code"))
    )
  })

  const USER_FOUND_REGULAR_VERIFIED = {
    type: "user_found",
    data: {
      user: {
        user_type: "regular",
        email_verified_at: "2026-01-01T00:00:00.000Z"
      }
    }
  }
  const USER_FOUND_REGULAR_UNVERIFIED = {
    type: "user_found",
    data: {
      user: { user_type: "regular", email_verified_at: null }
    }
  }
  const USER_FOUND_SYSTEM_UNVERIFIED = {
    type: "user_found",
    data: {
      user: { user_type: "system", email_verified_at: null }
    }
  }
  const USER_MISSING = { type: "user_missing" }

  const sessionGetHandler: RpcHandler = (params) => {
    const token = Array.isArray(params) ? params[0] : undefined
    return {
      ...activeSession,
      session_token: typeof token === "string" ? token : ""
    }
  }

  const loginRpc = (
    loginResult: { session_token: string; needs_mfa: boolean },
    overrides: Record<string, RpcHandler> = {}
  ) =>
    rpcHandlers({
      login: () => loginResult,
      user_view: () => USER_FOUND_REGULAR_VERIFIED,
      session_get: sessionGetHandler,
      logout: () => undefined,
      ...overrides
    })

  test("login action authenticates regular verified users and sets session cookies", async () => {
    const calls = installRpc(
      loginRpc(
        { session_token: "session-token", needs_mfa: false },
        { user_view: () => USER_FOUND_REGULAR_VERIFIED }
      )
    )
    const event = loginEvent(loginFields(), { userAgent: "Test-Agent/1.0" })
    const result = asRecord(await authentication.loginAction(event as never))
    assert.equal(result.isLoggedIn, true)
    assert.equal(result.needsMfa, false)
    assert.equal(result.session_token, undefined)
    const { data } = formOf(result)
    assert.equal(data.password, "")
    assertNoSecret(result, LOGIN_PASSWORD)
    assert.deepEqual(
      event.writes.map((write) => write.name),
      ["wikijump_token", "wikijump_token_expiry"]
    )
    assert.equal(event.writes[0]?.value, "session-token")
    assert.equal(event.writes[1]?.value, activeSession.expires_at)
    const options = event.writes[0]?.options ?? {}
    assert.equal(options.path, "/")
    assert.equal(options.httpOnly, true)
    assert.equal(options.secure, true)
    assert.equal(options.sameSite, "lax")
    assert.equal(Object.hasOwn(options, "domain"), false)
    assert.ok(options.expires instanceof Date)
    assert.equal(options.expires.toISOString(), activeSession.expires_at)
    const loginCall = callOf(calls, "login")
    assert.deepEqual(paramsOf(loginCall), {
      name_or_email: "login-user",
      password: LOGIN_PASSWORD,
      ip_address: "203.0.113.5",
      user_agent: "Test-Agent/1.0"
    })
    const viewCall = callOf(calls, "user_view")
    const viewParams = paramsOf(viewCall)
    assert.equal(viewParams.site_id, 17)
    assert.equal(viewParams.session_token, "session-token")
    assert.deepEqual(viewParams.locales, ["en"])
    assert.equal(viewParams.user, undefined)
    const sessionCall = callOf(calls, "session_get")
    assert.deepEqual(sessionCall.params, ["session-token"])
    assert.deepEqual(
      calls.map((call) => call.method),
      ["login", "user_view", "session_get"]
    )
  })

  test("login action allows missing user views without a user agent and handles missing sessions", async () => {
    const missingUserCalls = installRpc(
      loginRpc(
        { session_token: "session-two", needs_mfa: false },
        { user_view: () => USER_MISSING }
      )
    )
    const missingUserEvent = loginEvent()
    const missingUser = asRecord(
      await authentication.loginAction(missingUserEvent as never)
    )
    assert.equal(missingUser.isLoggedIn, true)
    assert.deepEqual(
      missingUserEvent.writes.map((write) => write.name),
      ["wikijump_token", "wikijump_token_expiry"]
    )
    const loginCall = callOf(missingUserCalls, "login")
    assert.equal(paramsOf(loginCall).user_agent, "")

    installRpc(
      loginRpc(
        { session_token: "session-three", needs_mfa: false },
        { session_get: () => null }
      )
    )
    const failedSession = failureOf(
      await authentication.loginAction(loginEvent() as never)
    )
    assert.equal(failedSession.status, 401)
    assert.equal(failedSession.data.message, "Authentication required.")
    assert.equal(formOf(failedSession.data).data.password, "")
  })

  test("login action returns MFA challenge states and empty session tokens truthfully", async () => {
    const mfaCalls = installRpc(loginRpc({ session_token: "mfa-token", needs_mfa: true }))
    const mfaEvent = loginEvent()
    const mfa = asRecord(await authentication.loginAction(mfaEvent as never))
    assert.equal(mfa.needsMfa, true)
    assert.equal(mfa.isLoggedIn, false)
    assert.equal(mfa.session_token, "mfa-token")
    assert.equal(formOf(mfa).data.password, "")
    assert.deepEqual(mfaEvent.writes, [])
    assert.deepEqual(
      mfaCalls.map((call) => call.method),
      ["login"]
    )

    const emptyTokenCalls = installRpc(loginRpc({ session_token: "", needs_mfa: false }))
    const emptyTokenEvent = loginEvent()
    const emptyToken = asRecord(
      await authentication.loginAction(emptyTokenEvent as never)
    )
    assert.equal(emptyToken.isLoggedIn, true)
    assert.equal(emptyToken.needsMfa, false)
    assert.equal(emptyToken.session_token, undefined)
    assert.deepEqual(emptyTokenEvent.writes, [])
    assert.deepEqual(
      emptyTokenCalls.map((call) => call.method),
      ["login"]
    )
  })

  test("login action rejects invalid credentials form and blocked unverified emails", async () => {
    const invalidCalls = installRpc(loginRpc({ session_token: "x", needs_mfa: false }))
    const invalid = failureOf(
      await authentication.loginAction(
        loginEvent(loginFields({ nameOrEmail: "" })) as never
      )
    )
    assert.equal(invalid.status, 400)
    assert.equal(formOf(invalid.data).data.password, "")
    assertNoSecret(invalid.data, LOGIN_PASSWORD)
    assert.equal(invalidCalls.length, 0)

    const blockedCalls = installRpc(
      loginRpc(
        { session_token: "unverified-token", needs_mfa: false },
        { user_view: () => USER_FOUND_REGULAR_UNVERIFIED }
      )
    )
    const blockedEvent = loginEvent()
    const blocked = failureOf(await authentication.loginAction(blockedEvent as never))
    assert.equal(blocked.status, 403)
    assert.equal(
      blocked.data.message,
      "Your e-mail address has not been verified. Verify your e-mail address to log in."
    )
    assert.equal(blocked.data.emailVerificationRequired, true)
    assert.equal(formOf(blocked.data).data.password, "")
    assertNoSecret(blocked.data, LOGIN_PASSWORD)
    assert.deepEqual(blockedEvent.writes, [])
    assert.deepEqual(
      blockedCalls.map((call) => call.method),
      ["login", "user_view", "logout"]
    )
    const logoutCall = callOf(blockedCalls, "logout")
    assert.deepEqual(logoutCall.params, ["unverified-token"])
  })

  test("login action surfaces backend errors with redacted payloads", async () => {
    const secret = LOGIN_PASSWORD
    installRpc(
      loginRpc(
        {
          session_token: "unused",
          needs_mfa: false
        },
        {
          login: () => {
            throw thrownError(`Invalid credentials ${secret}`, 3000, {
              echo: secret
            })
          }
        }
      )
    )
    const failure = failureOf(await authentication.loginAction(loginEvent() as never))
    assert.equal(failure.status, 401)
    assert.equal(failure.data.code, 3000)
    assert.equal(formOf(failure.data).data.password, "")
    assertNoSecret(failure.data, secret)
    assert.match(String(failure.data.message), /Invalid credentials/u)
  })

  test("login action MFA path validates required session and code values", async () => {
    const calls = installRpc(rpcHandlers())
    const variants: Record<string, string | File>[] = [
      { password: MFA_PASSWORD, totpOrCode: "123456" },
      { password: MFA_PASSWORD, mfaSessionToken: "", totpOrCode: "123456" },
      { password: MFA_PASSWORD, mfaSessionToken: "mfa-session" },
      { password: MFA_PASSWORD, mfaSessionToken: "mfa-session", totpOrCode: "   " }
    ]
    for (const fields of variants) {
      const event = loginEvent(fields)
      const failure = failureOf(await authentication.loginAction(event as never))
      assert.equal(failure.status, 400)
      assert.equal(failure.data.message, "MFA code is required")
      assert.equal(formOf(failure.data).data.password, "")
      assertNoSecret(failure.data, MFA_PASSWORD)
      assert.deepEqual(event.writes, [])
    }
    assert.equal(calls.length, 0)
  })

  test("login action MFA path authenticates, allows non-regular unverified users, and sets cookies", async () => {
    const calls = installRpc(
      rpcHandlers({
        mfa_verify: () => "mfa-issued-token",
        user_view: () => USER_FOUND_SYSTEM_UNVERIFIED,
        session_get: sessionGetHandler
      })
    )
    const event = loginEvent(
      {
        nameOrEmail: "mfa-user",
        password: MFA_PASSWORD,
        mfaSessionToken: "mfa-session",
        totpOrCode: "123456"
      },
      { userAgent: "MFA-Agent/1.0", ip: "198.51.100.4" }
    )
    const result = asRecord(await authentication.loginAction(event as never))
    assert.equal(result.isLoggedIn, true)
    assert.equal(result.needsMfa, false)
    assert.equal(result.session_token, undefined)
    assert.equal(formOf(result).data.password, "")
    assertNoSecret(result, MFA_PASSWORD)
    assert.deepEqual(
      event.writes.map((write) => write.name),
      ["wikijump_token", "wikijump_token_expiry"]
    )
    assert.equal(event.writes[0]?.value, "mfa-issued-token")
    const mfaCall = callOf(calls, "mfa_verify")
    assert.deepEqual(paramsOf(mfaCall), {
      session_token: "mfa-session",
      totp_or_code: "123456",
      ip_address: "198.51.100.4",
      user_agent: "MFA-Agent/1.0"
    })
    const viewCall = callOf(calls, "user_view")
    assert.equal(paramsOf(viewCall).session_token, "mfa-issued-token")
    assert.deepEqual(
      calls.map((call) => call.method),
      ["mfa_verify", "user_view", "session_get"]
    )
  })

  test("login action MFA path blocks unverified users and tolerates logout failures", async () => {
    const calls = installRpc(
      rpcHandlers({
        mfa_verify: () => "mfa-unverified-token",
        user_view: () => USER_FOUND_REGULAR_UNVERIFIED,
        logout: () => {
          throw new Error("logout failed")
        }
      })
    )
    const event = loginEvent({
      nameOrEmail: "mfa-user",
      password: MFA_PASSWORD,
      mfaSessionToken: "mfa-session",
      totpOrCode: "123456"
    })
    const blocked = failureOf(await authentication.loginAction(event as never))
    assert.equal(blocked.status, 403)
    assert.equal(blocked.data.emailVerificationRequired, true)
    assert.equal(formOf(blocked.data).data.password, "")
    assertNoSecret(blocked.data, MFA_PASSWORD)
    assert.deepEqual(event.writes, [])
    assert.deepEqual(
      calls.map((call) => call.method),
      ["mfa_verify", "user_view", "logout"]
    )
  })

  test("login action MFA path redacts verification errors", async () => {
    const secret = MFA_PASSWORD
    const calls = installRpc(
      rpcHandlers({
        mfa_verify: () => {
          throw thrownError(`Invalid TOTP ${secret}`, 3000, { echo: secret })
        }
      })
    )
    const failure = failureOf(
      await authentication.loginAction(
        loginEvent({
          nameOrEmail: "mfa-user",
          password: secret,
          mfaSessionToken: "mfa-session",
          totpOrCode: "000000"
        }) as never
      )
    )
    assert.equal(failure.status, 401)
    assert.equal(failure.data.code, 3000)
    assert.equal(formOf(failure.data).data.password, "")
    assertNoSecret(failure.data, secret)
    assert.deepEqual(
      calls.map((call) => call.method),
      ["mfa_verify"]
    )
  })
})
