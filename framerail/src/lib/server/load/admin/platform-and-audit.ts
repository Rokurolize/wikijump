import {
  auditMonitorCreate,
  auditMonitorDelete,
  type AuditLogQuery
} from "$lib/server/deepwell/audit"
import {
  platformSettingUpdate,
  registrationPasscodeIssue,
  registrationPasscodeRevoke
} from "$lib/server/deepwell/platform-settings"
import { failForActionError } from "$lib/server/load/action-error"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { fail } from "sveltekit-superforms"

import type { RequestEvent } from "@sveltejs/kit"

import { loadTrustedAdminSiteId, submittedInteger, submittedText } from "./shared"

export async function platformSettingUpdateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "platform staff session required" })
  }

  const formData = await request.formData()
  const mode = String(formData.get("allowRegistrationMode") ?? "default")
  const allowRegistration = mode === "open" ? true : mode === "closed" ? false : null

  const challengeMode = String(
    formData.get("registrationChallengeRequiredMode") ?? "default"
  )
  const registrationChallengeRequired =
    challengeMode === "required" ? true : challengeMode === "disabled" ? false : null

  const dbImportMode = formData.get("allowWikidotDbImportMode")
  const allowWikidotDbImport =
    dbImportMode === null
      ? undefined
      : String(dbImportMode) === "allowed"
        ? true
        : String(dbImportMode) === "denied"
          ? false
          : null

  const liveImportMode = formData.get("allowWikidotLiveImportMode")
  const allowWikidotLiveImport =
    liveImportMode === null
      ? undefined
      : String(liveImportMode) === "allowed"
        ? true
        : String(liveImportMode) === "denied"
          ? false
          : null

  const rawCutoff = formData.get("wikidotLiveImportCutoff")
  const wikidotLiveImportCutoff =
    rawCutoff === null
      ? undefined
      : String(rawCutoff).trim() === ""
        ? null
        : String(rawCutoff).trim()

  try {
    const settings = await platformSettingUpdate(
      {
        allowRegistration,
        registrationChallengeRequired,
        allowWikidotDbImport,
        allowWikidotLiveImport,
        wikidotLiveImportCutoff,
        ipAddress: getClientAddress()
      },
      {
        sessionToken,
        siteId
      }
    )
    return { settings }
  } catch (err) {
    return failForActionError(err, {})
  }
}

export async function registrationPasscodeIssueAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "platform staff session required" })
  }

  const formData = await request.formData()
  const label = String(formData.get("label") ?? "").trim() || undefined
  const expiresRaw = Number(formData.get("expiresInSeconds") ?? 86400)
  const expiresInSeconds =
    Number.isFinite(expiresRaw) && expiresRaw > 0 ? Math.trunc(expiresRaw) : 86400
  const maxUsesStr = String(formData.get("maxUses") ?? "").trim()
  let maxUses: number | null = null
  if (maxUsesStr.length > 0) {
    const parsedMaxUses = Number(maxUsesStr)
    if (!Number.isSafeInteger(parsedMaxUses) || parsedMaxUses <= 0) {
      return fail(400, { message: "invalid maxUses" })
    }
    maxUses = parsedMaxUses
  }
  const passcode = String(formData.get("passcode") ?? "").trim() || undefined

  try {
    const issuedPasscode = await registrationPasscodeIssue(
      {
        label,
        expiresInSeconds,
        maxUses,
        passcode,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { issuedPasscode }
  } catch (err) {
    return failForActionError(err, {})
  }
}

export async function registrationPasscodeRevokeAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "platform staff session required" })
  }

  const formData = await request.formData()
  const passcodeId = Math.trunc(Number(formData.get("passcodeId")))
  if (!Number.isFinite(passcodeId) || passcodeId <= 0) {
    return fail(400, { message: "invalid passcodeId" })
  }

  try {
    await registrationPasscodeRevoke(passcodeId, getClientAddress(), {
      sessionToken,
      siteId
    })
    return { revokedPasscodeId: passcodeId }
  } catch (err) {
    return failForActionError(err, {})
  }
}

export async function auditMonitorCreateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "site administrator session required" })
  }

  const formData = await request.formData()
  const form = {
    siteId: submittedInteger(formData, "siteId"),
    name: submittedText(formData, "name"),
    eventType: submittedText(formData, "eventType"),
    eventTypePrefix: submittedText(formData, "eventTypePrefix")
  }
  if (!form.name) {
    return fail(400, { ...form, message: "monitor name is required" })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const query: AuditLogQuery = {
      scope: "site",
      "site_id": siteId,
      ...(form.eventType ? { "event_type": form.eventType } : {}),
      ...(form.eventTypePrefix ? { "event_type_prefix": form.eventTypePrefix } : {}),
      limit: 25
    }
    const monitor = await auditMonitorCreate(
      { name: form.name, query, ipAddress: getClientAddress() },
      { sessionToken, siteId }
    )
    return { ...form, monitor }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function auditMonitorDeleteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "site administrator session required" })
  }

  const formData = await request.formData()
  const form = {
    siteId: submittedInteger(formData, "siteId"),
    monitorId: submittedInteger(formData, "monitorId")
  }
  if (form.monitorId <= 0) {
    return fail(400, { ...form, message: "invalid monitorId" })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    await auditMonitorDelete(form.monitorId, getClientAddress(), {
      sessionToken,
      siteId
    })
    return { ...form, deletedMonitorId: form.monitorId }
  } catch (error) {
    return failForActionError(error, form)
  }
}
