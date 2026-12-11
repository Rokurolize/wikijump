import { authGetSession } from "$lib/server/auth/get-session"
import {
  siteForumEnabledUpdate,
  siteForumNestingUpdate,
  siteForumSignaturesEnabledUpdate
} from "$lib/server/deepwell/admin"
import {
  forumCategoryLockCreate,
  forumCategoryLockRemove,
  forumGroupLockCreate,
  forumGroupLockRemove
} from "$lib/server/deepwell/forum"
import { failForActionError, requireActionSession } from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { RequestEvent } from "@sveltejs/kit"

import { forumNestingSchema } from "./schemas"
import { loadTrustedAdminSiteId, submittedInteger, submittedText } from "./shared"

export async function forumEnabledAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    forumEnabled: data.get("forumEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's forum settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid forum availability settings." })
    }
    const res = await siteForumEnabledUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.forumEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumSignaturesEnabledAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    forumSignaturesEnabled: data.get("forumSignaturesEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's forum settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid forum signature settings." })
    }
    const res = await siteForumSignaturesEnabledUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.forumSignaturesEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumCategoryLockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumCategoryId: submittedInteger(data, "forumCategoryId"),
    reason: submittedText(data, "reason"),
    lockType: submittedText(data, "lockType") || "permission-only"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumCategoryId <= 0) {
      return fail(400, { ...form, message: "Invalid forum category." })
    }
    const res = await forumCategoryLockCreate(
      {
        siteId,
        forumCategoryId: form.forumCategoryId,
        reason: form.reason,
        lockType: form.lockType,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumCategoryUnlockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumCategoryId: submittedInteger(data, "forumCategoryId")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumCategoryId <= 0) {
      return fail(400, { ...form, message: "Invalid forum category." })
    }
    const res = await forumCategoryLockRemove(
      {
        siteId,
        forumCategoryId: form.forumCategoryId,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumGroupLockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumGroupId: submittedInteger(data, "forumGroupId"),
    reason: submittedText(data, "reason"),
    lockType: submittedText(data, "lockType") || "permission-only"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumGroupId <= 0) {
      return fail(400, { ...form, message: "Invalid forum group." })
    }
    const res = await forumGroupLockCreate(
      {
        siteId,
        forumGroupId: form.forumGroupId,
        reason: form.reason,
        lockType: form.lockType,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumGroupUnlockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumGroupId: submittedInteger(data, "forumGroupId")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumGroupId <= 0) {
      return fail(400, { ...form, message: "Invalid forum group." })
    }
    const res = await forumGroupLockRemove(
      {
        siteId,
        forumGroupId: form.forumGroupId,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumNestingAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(forumNestingSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's forum settings"
    })
  }

  try {
    const res = await siteForumNestingUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.maxNestLevel,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}
