import {
  buildAccountSettingsLabels,
  accountSettingsLabelKeys
} from "$lib/account-settings-labels"
import {
  buildDisplayPreferenceLabels,
  displayPreferenceLabelKeys
} from "$lib/display-preference-labels"
import { authGetSession } from "$lib/server/auth/get-session"
import { translate } from "$lib/server/deepwell/translate"
import {
  userContentWarningTagDelete,
  userContentWarningTagSet,
  userContentWarningTagsGet,
  userEdit,
  userGet,
  userPasswordChange
} from "$lib/server/deepwell/user"
import {
  ACCOUNT_PASSWORD_TOO_SHORT,
  accountPasswordMeetsMinimum
} from "$lib/account-password-policy.js"
import { redactAuthActionPayload } from "$lib/server/load/auth-form-redaction"
import {
  failForActionError,
  failForMissingSession,
  requireActionSession
} from "$lib/server/load/action-error"
import { getRequestContext } from "$lib/server/request-context"
import { parseUserLocalePreferences } from "$lib/user-settings.js"
import { uniqueLocales } from "$lib/locales.js"
import {
  USER_INTERFACE_LOCALES,
  isSupportedUserInterfaceLocale,
  USER_INTERFACE_LOCALE_VALUES
} from "$lib/user-interface-locales"
import { fail, redirect } from "@sveltejs/kit"
import { superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"
import {
  array,
  boolean,
  check,
  forward,
  integer,
  maxLength,
  minLength,
  minValue,
  number,
  object,
  optional,
  partialCheck,
  picklist,
  pipe,
  string
} from "valibot"

import type { PreloadDataAsync } from "$lib/server/deepwell/views"
import type { RequestEvent } from "@sveltejs/kit"

export async function loadUserSettings(parent: PreloadDataAsync, locals?: App.Locals) {
  const parentData = await parent()
  if (!parentData.user_session?.user.user_id) {
    redirect(303, "/-/login")
  }

  const savedLocales = uniqueLocales(parentData.user_session.user.locales ?? ["en"])
  const locales = savedLocales.length > 0 ? savedLocales : ["en"]
  const userInterfaceLocales = [
    ...USER_INTERFACE_LOCALES,
    ...locales
      .filter((locale) => !isSupportedUserInterfaceLocale(locale))
      .map((value) => ({ value, label: `${value} (current)` }))
  ]
  const [
    displaySettingsForm,
    passwordChangeForm,
    internationalization,
    contentWarningPreferences
  ] = await Promise.all([
    superValidate(
      {
        locales,
        signature: parentData.user_session.user.forum_signature ?? "",
        colorScheme: parentData.user_session.user.color_scheme ?? "system",
        fontPreference: parentData.user_session.user.font_preference ?? "default",
        noRedirect: parentData.user_session.user.no_redirect ?? false,
        desktopNotificationsEnabled:
          parentData.user_session.user.desktop_notifications_enabled ?? false,
        notifyForumReplies: parentData.user_session.user.notify_forum_replies ?? true,
        notificationDisplayMode:
          parentData.user_session.user.notification_display_mode ?? "standard",
        expectedUserRevision: parentData.user_session.user.revision
      },
      valibot(userDisplaySettingsSchema)
    ),
    superValidate(valibot(userPasswordChangeSchema)),
    translate(
      parentData.locales,
      {
        settings: {},
        messages: {},
        save: {},
        cancel: {},
        "user-profile-info.locales": {},
        "user-content-warning-settings": {},
        "user-content-warning-settings.note": {},
        "user-content-warning-settings.tag": {},
        "user-content-warning-settings.mode": {},
        "user-content-warning-settings.warn": {},
        "user-content-warning-settings.hide": {},
        "user-content-warning-settings.add": {},
        "user-content-warning-settings.remove": {},
        "user-content-warning-settings.empty": {},
        ...Object.fromEntries(
          Object.values(displayPreferenceLabelKeys).map((key) => [key, {}])
        ),
        ...Object.fromEntries(
          Object.values(accountSettingsLabelKeys).map((key) => [key, {}])
        )
      },
      []
    ),
    locals ? userContentWarningTagsGet(getRequestContext(locals)) : Promise.resolve([])
  ])

  return {
    contentWarningPreferences,
    displaySettingsForm,
    passwordChangeForm,
    internationalization,
    userInterfaceLocales,
    accountSettingsLabels: buildAccountSettingsLabels(internationalization),
    displayPreferenceLabels: buildDisplayPreferenceLabels(internationalization),
    emailVerified: Boolean(parentData.user_session.user.email_verified_at)
  }
}

export async function userDisplaySettingsAction({
  request,
  cookies,
  getClientAddress,
  locals
}: RequestEvent) {
  const form = await superValidate(request, valibot(userDisplaySettingsSchema))
  if (!form.valid) {
    return fail(400, { form })
  }
  const signature = form.data.signature.replace(/\r\n?/g, "\n")
  if (signature.split("\n").length > 4) {
    return fail(400, { form, message: "Forum signatures are limited to four lines." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession({ form })

  try {
    const session = requireActionSession(await authGetSession(sessionToken))
    const locales = parseUserLocalePreferences(form.data.locales.join(" "))
    if (locales.length === 0) {
      return fail(400, { form, message: "At least one display language is required." })
    }
    form.data.locales = locales

    const updated = await userEdit(
      session.user_id,
      getClientAddress(),
      {
        locales,
        forumSignature: signature || null,
        colorScheme: form.data.colorScheme,
        fontPreference: form.data.fontPreference,
        noRedirect: form.data.noRedirect,
        desktopNotificationsEnabled: form.data.desktopNotificationsEnabled,
        notifyForumReplies: form.data.notifyForumReplies,
        notificationDisplayMode: form.data.notificationDisplayMode,
        expectedUserRevision: form.data.expectedUserRevision
      },
      getRequestContext(locals)
    )
    if (typeof updated.revision === "number") {
      form.data.expectedUserRevision = updated.revision
    }
    return { form }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const userDisplaySettingsSchema = object({
  expectedUserRevision: pipe(number(), integer(), minValue(0)),
  locales: pipe(
    array(string()),
    minLength(1, "At least one display language is required.")
  ),
  signature: pipe(
    string(),
    maxLength(400, "Forum signatures are limited to 400 characters.")
  ),
  colorScheme: picklist(["system", "light", "dark"]),
  fontPreference: picklist(["default", "open-dyslexic"]),
  noRedirect: boolean(),
  desktopNotificationsEnabled: boolean(),
  notifyForumReplies: optional(boolean(), true),
  notificationDisplayMode: optional(
    picklist(["standard", "subtle", "badge-only", "muted"]),
    "standard"
  )
})

export async function userContentWarningTagSetAction({
  request,
  cookies,
  locals
}: RequestEvent) {
  const formData = await request.formData()
  const tag = String(formData.get("tag") ?? "").trim()
  const mode = String(formData.get("mode") ?? "")
  if (!tag || (mode !== "warn" && mode !== "hide")) {
    return fail(400, { message: "Choose a tag and warning mode." })
  }
  try {
    requireActionSession(await authGetSession(cookies.get("wikijump_token")))
    await userContentWarningTagSet(tag, mode, getRequestContext(locals))
    return { contentWarningSaved: true }
  } catch (error) {
    return failForActionError(error, {})
  }
}

export async function userContentWarningTagDeleteAction({
  request,
  cookies,
  locals
}: RequestEvent) {
  const formData = await request.formData()
  const tag = String(formData.get("tag") ?? "").trim()
  if (!tag) return fail(400, { message: "Choose a tag to remove." })
  try {
    requireActionSession(await authGetSession(cookies.get("wikijump_token")))
    await userContentWarningTagDelete(tag, getRequestContext(locals))
    return { contentWarningRemoved: true }
  } catch (error) {
    return failForActionError(error, {})
  }
}

export function sanitizeLocaleSwitchReturnTo(returnTo: string): string {
  if (
    !returnTo ||
    !returnTo.startsWith("/") ||
    returnTo.startsWith("//") ||
    returnTo.includes("\\") ||
    [...returnTo].some((character) => {
      const code = character.charCodeAt(0)
      return code < 0x20 || code === 0x7f
    })
  ) {
    return "/"
  }
  try {
    const resolved = new URL(returnTo, "https://wikijump.invalid")
    return resolved.origin === "https://wikijump.invalid"
      ? resolved.pathname + resolved.search + resolved.hash
      : "/"
  } catch {
    return "/"
  }
}

export async function userLocaleSwitchAction({
  request,
  cookies,
  getClientAddress,
  locals
}: RequestEvent) {
  const form = await superValidate(request, valibot(userLocaleSwitchSchema))
  if (!form.valid) {
    return fail(400, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession({ form })

  try {
    const session = requireActionSession(await authGetSession(sessionToken))
    const requestContext = getRequestContext(locals)
    const account = await userGet(session.user_id, requestContext)
    const existingLocales = uniqueLocales(
      Array.isArray(account?.locales) ? account.locales : []
    )
    const locales = uniqueLocales([
      form.data.locale,
      ...existingLocales.filter((locale) => locale !== form.data.locale)
    ])

    await userEdit(session.user_id, getClientAddress(), { locales }, requestContext)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const safeReturnTo = sanitizeLocaleSwitchReturnTo(form.data.returnTo)
  redirect(303, safeReturnTo)
}

export const userLocaleSwitchSchema = object({
  locale: picklist(USER_INTERFACE_LOCALE_VALUES),
  returnTo: string()
})

const clearPasswordChange = <T extends { data: Record<string, string> }>(form: T) => {
  form.data.currentPassword = ""
  form.data.newPassword = ""
  form.data.confirmPassword = ""
  return form
}

export async function userPasswordChangeAction({
  request,
  cookies,
  getClientAddress,
  locals
}: RequestEvent) {
  const form = await superValidate(request, valibot(userPasswordChangeSchema))
  const submitted = [
    form.data.currentPassword,
    form.data.newPassword,
    form.data.confirmPassword
  ]
  const redact = <T>(payload: T) => redactAuthActionPayload(payload, submitted)
  if (!form.valid) {
    return fail(400, redact({ form: clearPasswordChange(form) }))
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return failForMissingSession(redact({ form: clearPasswordChange(form) }))
  }

  try {
    requireActionSession(await authGetSession(sessionToken))
    const result = await userPasswordChange(
      form.data.currentPassword,
      form.data.newPassword,
      getClientAddress(),
      getRequestContext(locals)
    )
    return redact({
      form: clearPasswordChange(form),
      passwordChanged: result.password_changed,
      otherSessionsRevoked: result.other_sessions_revoked
    })
  } catch (error) {
    return failForActionError(error, { form: clearPasswordChange(form) }, 400, redact)
  }
}

export const userPasswordChangeSchema = pipe(
  object({
    currentPassword: pipe(string(), minLength(1, "Enter your current password.")),
    newPassword: pipe(
      string(),
      check(accountPasswordMeetsMinimum, ACCOUNT_PASSWORD_TOO_SHORT)
    ),
    confirmPassword: pipe(string(), minLength(1, "Confirm the new password."))
  }),
  forward(
    partialCheck(
      [["newPassword"], ["confirmPassword"]],
      ({ newPassword, confirmPassword }) => newPassword === confirmPassword,
      "The new passwords do not match."
    ),
    ["confirmPassword"]
  )
)
