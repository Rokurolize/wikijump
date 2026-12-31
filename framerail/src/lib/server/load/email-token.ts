import defaults from "$lib/defaults"

import { authGetSession } from "$lib/server/auth/get-session"
import {
  accountDeleteComplete,
  accountDeleteIssue,
  accountDeleteRedeem,
  emailVerifyIssue,
  emailVerifyRecover,
  emailVerifyRedeem,
  passwordResetComplete,
  passwordResetIssue,
  passwordResetRedeem
} from "$lib/server/deepwell/email-token"
import { translate } from "$lib/server/deepwell/translate"
import { resolveClientIp } from "$lib/server/client-ip"
import { getRequestContext } from "$lib/server/request-context"
import {
  failForActionError,
  failForMissingSession,
  requireActionSession
} from "$lib/server/load/action-error"
import {
  clearLoginPassword,
  clearRegisterPasswords,
  redactAuthActionPayload
} from "$lib/server/load/auth-form-redaction"
import {
  isEmailTokenWellFormed,
  normalizeLookupEmail
} from "$lib/server/load/email-token-validation"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { fail, redirect } from "@sveltejs/kit"
import { superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"
import {
  email as emailRule,
  forward,
  minLength,
  object,
  partialCheck,
  pipe,
  string,
  transform
} from "valibot"

import type { PreloadDataAsync } from "$lib/server/deepwell/views"
import type { TranslateKeys } from "$lib/types"
import type { RequestEvent } from "@sveltejs/kit"

function failForMalformedToken(token: unknown, buildBody: () => Record<string, unknown>) {
  if (!isEmailTokenWellFormed(token)) {
    return fail(400, {
      ...buildBody(),
      message: "The email token is invalid or expired"
    })
  }
  return null
}

const emailSchema = object({
  email: pipe(
    string(),
    transform((value) => value.trim()),
    emailRule(),
    minLength(1)
  )
})

const recoverySchema = object({
  username: pipe(
    string(),
    transform((value) => value.trim()),
    minLength(1)
  ),
  password: pipe(string(), minLength(1)),
  email: pipe(
    string(),
    transform((value) => value.trim()),
    emailRule(),
    minLength(1)
  )
})

const tokenSchema = object({
  token: pipe(string(), minLength(1))
})

const newPasswordSchema = pipe(
  object({
    grant: pipe(string(), minLength(1)),
    password: pipe(string(), minLength(1)),
    confirmPassword: pipe(string(), minLength(1))
  }),
  forward(
    partialCheck(
      [["password"], ["confirmPassword"]],
      ({ password, confirmPassword }) => password === confirmPassword,
      "Passwords do not match"
    ),
    ["confirmPassword"]
  )
)

const emptySchema = object({})

async function translateEmailTokenCopy(
  request: Request,
  locales: string[],
  translateKeys: TranslateKeys
) {
  loadSiteInfo(request.headers)
  const internationalization = await translate(locales, {
    ...defaults.translateKeys,
    ...translateKeys
  })
  return { internationalization }
}

const forgotTranslateKeys: TranslateKeys = {
  "password-recovery": {},
  "password-recovery.email-sent": {},
  "email": {},
  "send": {}
}

export async function loadForgotPage(request: Request, preloadData: PreloadDataAsync) {
  const parentData = await preloadData()
  const [copy, forgotForm] = await Promise.all([
    translateEmailTokenCopy(request, parentData.locales, forgotTranslateKeys),
    superValidate(valibot(emailSchema))
  ])
  return { ...copy, forgotForm, sent: false }
}

export async function forgotAction({ request, getClientAddress }: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(emailSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  try {
    await passwordResetIssue(
      { email: normalizeLookupEmail(form.data.email), ipAddress },
      {}
    )
    return { form, sent: true }
  } catch (error) {
    return failForActionError(error, { form }, 500)
  }
}

const verifyTranslateKeys: TranslateKeys = {
  "wiki-auth-verify-email": {},
  "wiki-auth-verify-email.intro": {},
  "wiki-auth-verify-email.email-sent": {},
  "wiki-auth-verify-email.resend-email": {},
  "wiki-auth-verify-email.recovery": {},
  "wiki-auth-verify-email.recovery-intro": {},
  "wiki-auth-verify-email.recovery-sent": {},
  "wiki-auth-verify-email.correct-email": {},
  "username": {},
  "password": {},
  "email": {},
  "send": {}
}

export async function loadVerifyPage(request: Request, preloadData: PreloadDataAsync) {
  const parentData = await preloadData()
  const [copy, verifyForm, recoveryForm] = await Promise.all([
    translateEmailTokenCopy(request, parentData.locales, verifyTranslateKeys),
    superValidate(valibot(emailSchema)),
    superValidate(valibot(recoverySchema))
  ])
  return { ...copy, verifyForm, recoveryForm, sent: false, recoverySent: false }
}

export async function verifyIssueAction({ request, getClientAddress }: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(emailSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  try {
    await emailVerifyIssue(
      { email: normalizeLookupEmail(form.data.email), ipAddress },
      {}
    )
    return { form, sent: true }
  } catch (error) {
    return failForActionError(error, { form }, 500)
  }
}

export async function verifyRecoverAction({ request, getClientAddress }: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(recoverySchema))
  const secrets = [form.data.password]

  if (!form.valid) {
    return fail(400, redactAuthActionPayload({ form: clearLoginPassword(form) }, secrets))
  }

  try {
    await emailVerifyRecover(
      {
        username: form.data.username,
        password: form.data.password,
        email: normalizeLookupEmail(form.data.email),
        ipAddress
      },
      {}
    )
    return redactAuthActionPayload(
      { form: clearLoginPassword(form), recoverySent: true },
      secrets
    )
  } catch (error) {
    return failForActionError(error, { form: clearLoginPassword(form) }, 500, (payload) =>
      redactAuthActionPayload(payload, secrets)
    )
  }
}

const verifyTokenTranslateKeys: TranslateKeys = {
  "wiki-auth-verify-email-link": {},
  "wiki-auth-verify-email-link.waiting": {},
  "wiki-auth-verify-email-link.please-interact": {},
  "wiki-auth-verify-email-link.instructions": {},
  "wiki-auth-verify-email-link.success": {}
}

export async function loadVerifyTokenPage(
  request: Request,
  preloadData: PreloadDataAsync,
  token: string
) {
  const parentData = await preloadData()
  const [copy, verifyTokenForm] = await Promise.all([
    translateEmailTokenCopy(request, parentData.locales, verifyTokenTranslateKeys),
    superValidate({ token }, valibot(tokenSchema))
  ])
  return { ...copy, verifyTokenForm, verified: false }
}

export async function verifyRedeemAction({ request, getClientAddress }: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(tokenSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  const malformed = failForMalformedToken(form.data.token, () => ({ form }))
  if (malformed) {
    return malformed
  }

  try {
    await emailVerifyRedeem({ token: form.data.token, ipAddress }, {})
    return { form, verified: true }
  } catch (error) {
    return failForActionError(error, { form }, 500)
  }
}

const resetTokenTranslateKeys: TranslateKeys = {
  "password-recovery": {},
  "reset-password": {},
  "login": {},
  "password": {},
  "confirm-password": {},
  "send": {}
}

export async function loadResetTokenPage(
  request: Request,
  preloadData: PreloadDataAsync,
  token: string
) {
  const parentData = await preloadData()
  const [copy, tokenForm, resetForm] = await Promise.all([
    translateEmailTokenCopy(request, parentData.locales, resetTokenTranslateKeys),
    superValidate({ token }, valibot(tokenSchema)),
    superValidate(valibot(newPasswordSchema))
  ])
  return { ...copy, tokenForm, resetForm, grant: null as string | null }
}

export async function resetRedeemAction({ request, getClientAddress }: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(tokenSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  const malformed = failForMalformedToken(form.data.token, () => ({ form }))
  if (malformed) {
    return malformed
  }

  try {
    const { grant } = await passwordResetRedeem({ token: form.data.token, ipAddress }, {})
    return { form, grant }
  } catch (error) {
    return failForActionError(error, { form }, 500)
  }
}

const deleteConfirmSchema = pipe(
  object({
    grant: pipe(string(), minLength(1)),
    password: pipe(string(), minLength(1)),
    confirmPassword: pipe(string(), minLength(1))
  }),
  forward(
    partialCheck(
      [["password"], ["confirmPassword"]],
      ({ password, confirmPassword }) => password === confirmPassword,
      "Passwords do not match"
    ),
    ["confirmPassword"]
  )
)

const clearDeletePasswords = <T extends { data: Record<string, string> }>(form: T) => {
  form.data.password = ""
  form.data.confirmPassword = ""
  return form
}

const deleteAccountTranslateKeys: TranslateKeys = {
  password: {},
  "confirm-password": {},
  login: {},
  send: {},
  email: {}
}

export async function loadDeleteAccountPage(
  request: Request,
  preloadData: PreloadDataAsync
) {
  const parentData = await preloadData()
  if (!parentData.user_session?.user.user_id) {
    redirect(303, "/-/login")
  }

  const [copy, deleteForm] = await Promise.all([
    translateEmailTokenCopy(request, parentData.locales, deleteAccountTranslateKeys),
    superValidate(valibot(emptySchema))
  ])
  return { ...copy, deleteForm, sent: false }
}

export async function deleteIssueAction({
  request,
  cookies,
  getClientAddress,
  locals
}: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession()

  try {
    requireActionSession(await authGetSession(sessionToken))
    await accountDeleteIssue({ ipAddress }, getRequestContext(locals))
    return { sent: true }
  } catch (error) {
    return failForActionError(error, {}, 500)
  }
}

const deleteTokenTranslateKeys: TranslateKeys = {
  password: {},
  "confirm-password": {},
  login: {},
  send: {}
}

export async function loadDeleteTokenPage(
  request: Request,
  preloadData: PreloadDataAsync,
  token: string
) {
  const parentData = await preloadData()
  const [copy, tokenForm, deleteForm] = await Promise.all([
    translateEmailTokenCopy(request, parentData.locales, deleteTokenTranslateKeys),
    superValidate({ token }, valibot(tokenSchema)),
    superValidate(valibot(deleteConfirmSchema))
  ])
  return { ...copy, tokenForm, deleteForm, grant: null as string | null, done: false }
}

export async function deleteRedeemAction({
  request,
  cookies,
  getClientAddress,
  locals
}: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(tokenSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  const malformed = failForMalformedToken(form.data.token, () => ({ form }))
  if (malformed) {
    return malformed
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession({ form })

  try {
    requireActionSession(await authGetSession(sessionToken))
    const { grant } = await accountDeleteRedeem(
      { token: form.data.token, ipAddress },
      getRequestContext(locals)
    )
    return { form, grant }
  } catch (error) {
    return failForActionError(error, { form }, 500)
  }
}

export async function deleteCompleteAction({
  request,
  cookies,
  getClientAddress,
  locals
}: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(deleteConfirmSchema))
  const secrets = [form.data.password, form.data.confirmPassword]

  if (!form.valid) {
    return fail(
      400,
      redactAuthActionPayload({ form: clearDeletePasswords(form) }, secrets)
    )
  }

  const malformed = failForMalformedToken(form.data.grant, () => ({
    form: clearDeletePasswords(form)
  }))
  if (malformed) {
    return redactAuthActionPayload(malformed, secrets)
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return failForMissingSession(
      redactAuthActionPayload({ form: clearDeletePasswords(form) }, secrets)
    )
  }

  try {
    requireActionSession(await authGetSession(sessionToken))
    const { sessions_revoked } = await accountDeleteComplete(
      {
        grant: form.data.grant,
        password: form.data.password,
        ipAddress
      },
      getRequestContext(locals)
    )
    return redactAuthActionPayload(
      { form: clearDeletePasswords(form), done: true, sessions_revoked },
      secrets
    )
  } catch (error) {
    return failForActionError(
      error,
      { form: clearDeletePasswords(form) },
      500,
      (payload) => redactAuthActionPayload(payload, secrets)
    )
  }
}

export async function resetCompleteAction({ request, getClientAddress }: RequestEvent) {
  const ipAddress: string = resolveClientIp(request, getClientAddress())
  const form = await superValidate(request, valibot(newPasswordSchema))
  const secrets = [form.data.password, form.data.confirmPassword]

  if (!form.valid) {
    return fail(
      400,
      redactAuthActionPayload({ form: clearRegisterPasswords(form) }, secrets)
    )
  }

  const malformed = failForMalformedToken(form.data.grant, () => ({
    form: clearRegisterPasswords(form)
  }))
  if (malformed) {
    return redactAuthActionPayload(malformed, secrets)
  }

  try {
    const { sessions_revoked } = await passwordResetComplete(
      {
        grant: form.data.grant,
        newPassword: form.data.password,
        ipAddress
      },
      {}
    )
    return redactAuthActionPayload(
      { form: clearRegisterPasswords(form), done: true, sessions_revoked },
      secrets
    )
  } catch (error) {
    return failForActionError(
      error,
      { form: clearRegisterPasswords(form) },
      500,
      (payload) => redactAuthActionPayload(payload, secrets)
    )
  }
}
