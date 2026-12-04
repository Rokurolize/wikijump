import defaults from "$lib/defaults"
import {
  ACCOUNT_PASSWORD_TOO_SHORT,
  accountPasswordMeetsMinimum
} from "$lib/account-password-policy.js"

import { emailVerifyIssue } from "$lib/server/deepwell/email-token"
import {
  isInvalidRegistrationChallengeError,
  isRateLimitedError,
  isUserExistsError
} from "$lib/server/deepwell/public-error"
import { translate } from "$lib/server/deepwell/translate"
import { info } from "$lib/server/deepwell"
import { userCreate } from "$lib/server/deepwell/user"
import {
  registrationChallengeIssue,
  registrationChallengeVerify,
  type IssuedRegistrationChallenge
} from "$lib/server/deepwell/registration-challenge"
import {
  clearRegisterPasswords,
  redactAuthActionPayload
} from "$lib/server/load/auth-form-redaction"
import { failForActionError, normalizeActionError } from "$lib/server/load/action-error"
import { isRegistrationHoneypotTripped } from "$lib/server/load/register-honeypot"
import { legalDestinations } from "$lib/server/legal-links"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { fail } from "@sveltejs/kit"
import { superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"
import {
  array,
  check,
  email,
  forward,
  minLength,
  object,
  optional,
  partialCheck,
  pipe,
  string
} from "valibot"

import type { PreloadDataAsync } from "$lib/server/deepwell/views"
import { UserType, type TranslateKeys } from "$lib/types"
import type { RequestEvent } from "@sveltejs/kit"
import {
  areSupportedUserInterfaceLocales,
  USER_INTERFACE_LOCALES
} from "$lib/user-interface-locales"

export async function loadRegisterPage(
  request: Request,
  preloadData: PreloadDataAsync,
  ipAddress: string
) {
  loadSiteInfo(request.headers)

  const parentData = await preloadData()
  const locales = parentData.locales

  const isLoggedIn = Boolean(parentData.user_session)

  const translateKeys: TranslateKeys = {
    ...defaults.translateKeys,

    "cancel": {},
    "register": {},

    "username": {},
    "username.placeholder": {},
    "username.info": {},
    "email": {},
    "email.placeholder": {},
    "email.info": {},
    "password": {},
    "password.placeholder": {},
    "confirm-password": {},
    "register.toast": {},
    "register.disabled-notice": {},
    "register.challenge": {},
    "register.challenge-instruction": {},
    "register.challenge-placeholder": {},
    "register.challenge-reload": {},
    "register.failure-retry": {},
    "register.passcode": {},
    "register.passcode-info": {},
    "wiki-auth-verify-email.intro": {},
    "wiki-auth-verify-email.resend-email": {},
    "create-account": {},
    "login": {},

    "register.legal-notice": {},
    "register.legal-terms": {},
    "register.legal-conjunction": {},
    "register.legal-privacy": {},
    "register.legal-suffix": {},

    "error-form.password-mismatch": {},
    "error-form.password-too-short": {},
    "error-form.email-invalid": {},

    "dashboard-account.language": {}
  }

  const internationalization = await translate(locales, translateKeys)

  const registerForm = await superValidate(valibot(registerSchema))

  const { registration_open, registration_mode, registration_challenge_required } =
    await info()
  const registrationMode = registration_mode ?? (registration_open ? "open" : "closed")
  const registrationChallengeRequired = registration_challenge_required === true
  const registrationChallenge =
    registrationChallengeRequired && registrationMode !== "closed"
      ? await registrationChallengeIssue(ipAddress)
      : null

  return {
    isLoggedIn,
    registrationOpen: registration_open,
    registrationMode,
    registrationChallengeRequired,
    registrationChallenge,
    internationalization,
    registerForm,
    legalDestinations: legalDestinations(),
    userInterfaceLocales: USER_INTERFACE_LOCALES
  }
}

async function issueReplacementChallenge(ipAddress: string) {
  return registrationChallengeIssue(ipAddress).catch(
    (): IssuedRegistrationChallenge | null => null
  )
}

export async function reloadRegistrationChallengeAction({
  request,
  getClientAddress
}: RequestEvent) {
  const form = await superValidate(request, valibot(registerSchema), { errors: false })
  const submittedPasswords = [form.data.password, form.data.confirmPassword]
  const ipAddress = getClientAddress()
  const { registration_open, registration_mode, registration_challenge_required } =
    await info()
  const registrationMode = registration_mode ?? (registration_open ? "open" : "closed")
  const registrationChallengeRequired = registration_challenge_required === true
  const registrationChallenge =
    registrationChallengeRequired && registrationMode !== "closed"
      ? await issueReplacementChallenge(ipAddress)
      : null

  form.data.challengeToken = ""
  form.data.challengeResponse = ""

  return redactAuthActionPayload(
    {
      form: clearRegisterPasswords(form),
      registrationChallenge,
      registrationChallengeReloaded: registrationChallenge !== null
    },
    submittedPasswords
  )
}

export async function registerAction({ request, getClientAddress }: RequestEvent) {
  const form = await superValidate(request, valibot(registerSchema))
  const submittedPasswords = [form.data.password, form.data.confirmPassword]

  if (!form.valid) {
    return fail(
      400,
      redactAuthActionPayload({ form: clearRegisterPasswords(form) }, submittedPasswords)
    )
  }

  const ipAddress = getClientAddress()
  const { registration_open, registration_mode, registration_challenge_required } =
    await info()
  const registrationMode = registration_mode ?? (registration_open ? "open" : "closed")
  const registrationChallengeRequired = registration_challenge_required === true

  const rejectChallengeLayer = async () => {
    const registrationChallenge = registrationChallengeRequired
      ? await issueReplacementChallenge(ipAddress)
      : null
    return fail(
      400,
      redactAuthActionPayload(
        {
          form: clearRegisterPasswords(form),
          registrationFailed: true,
          registrationChallenge
        },
        submittedPasswords
      )
    )
  }

  if (registrationMode === "closed") {
    return fail(
      403,
      redactAuthActionPayload({ form: clearRegisterPasswords(form) }, submittedPasswords)
    )
  }

  const passcode = form.data.passcode?.trim()
  if (registrationMode === "passcode" && !passcode) {
    return fail(
      400,
      redactAuthActionPayload(
        {
          form: clearRegisterPasswords(form),
          message: "A registration passcode is required."
        },
        submittedPasswords
      )
    )
  }

  if (isRegistrationHoneypotTripped(form.data.leaveBlank)) {
    if (!registrationChallengeRequired) {
      return fail(
        400,
        redactAuthActionPayload(
          { form: clearRegisterPasswords(form) },
          submittedPasswords
        )
      )
    }
    return rejectChallengeLayer()
  }

  const { data } = form
  let registrationProof: string | undefined
  if (registrationChallengeRequired) {
    const challengeToken = data.challengeToken?.trim()
    const challengeResponse = data.challengeResponse?.trim()
    if (!challengeToken || !challengeResponse) {
      return rejectChallengeLayer()
    }

    try {
      const verified = await registrationChallengeVerify(
        challengeToken,
        challengeResponse,
        ipAddress
      )
      registrationProof = verified.proof_token
    } catch (error) {
      if (isInvalidRegistrationChallengeError(error)) {
        return rejectChallengeLayer()
      }
      return failForActionError(
        error,
        { form: clearRegisterPasswords(form) },
        500,
        (payload) => redactAuthActionPayload(payload, submittedPasswords)
      )
    }
  }

  try {
    const res = await userCreate({
      userType: UserType.Regular,
      name: data.username,
      email: data.email,
      locales: data.locale,
      password: data.password,
      ipAddress,
      ...(passcode ? { passcode } : {}),
      ...(registrationProof ? { registrationProof } : {})
    })

    await emailVerifyIssue({
      email: data.email,
      username: data.username,
      ipAddress
    }).catch(() => undefined)

    return redactAuthActionPayload(
      { form: clearRegisterPasswords(form), res, isRegistered: true },
      submittedPasswords
    )
  } catch (error) {
    if (
      registrationChallengeRequired &&
      (isRateLimitedError(error) || isInvalidRegistrationChallengeError(error))
    ) {
      return rejectChallengeLayer()
    }

    const registrationChallenge = registrationChallengeRequired
      ? await issueReplacementChallenge(ipAddress)
      : null
    if (isUserExistsError(error)) {
      return fail(
        400,
        redactAuthActionPayload(
          {
            form: clearRegisterPasswords(form),
            registrationChallenge,
            ...normalizeActionError(error)
          },
          submittedPasswords
        )
      )
    }

    return failForActionError(
      error,
      { form: clearRegisterPasswords(form), registrationChallenge },
      500,
      (payload) => redactAuthActionPayload(payload, submittedPasswords)
    )
  }
}

const registerSchema = pipe(
  object({
    username: pipe(string(), minLength(1)),
    email: pipe(string(), email(), minLength(1)),
    password: pipe(
      string(),
      check(accountPasswordMeetsMinimum, ACCOUNT_PASSWORD_TOO_SHORT)
    ),
    confirmPassword: pipe(string(), minLength(1)),
    passcode: optional(string()),
    challengeToken: optional(string()),
    challengeResponse: optional(string()),
    leaveBlank: optional(string()),
    locale: pipe(
      optional(array(string()), ["en"]),
      minLength(1),
      check(areSupportedUserInterfaceLocales, "Choose a supported display language.")
    )
  }),
  forward(
    partialCheck(
      [["password"], ["confirmPassword"]],
      ({ password, confirmPassword }) => password === confirmPassword
    ),
    ["confirmPassword"]
  )
)
