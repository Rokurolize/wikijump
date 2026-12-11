import { authGetSession } from "$lib/server/auth/get-session"
import { siteBanSearchUpdate } from "$lib/server/deepwell/admin"
import {
  siteBanGet,
  siteBanRemove,
  siteBanSet,
  siteBanSetBatch,
  userDisplayName
} from "$lib/server/deepwell/blocks"
import { failForActionError, requireActionSession } from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { RequestEvent } from "@sveltejs/kit"

import { blockLookupSchema } from "./schemas"
import { loadTrustedAdminSiteId, submittedInteger, submittedText } from "./shared"

export async function blockLookupAction({ request, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(blockLookupSchema))
  if (!form.valid) return fail(400, { form })
  if (form.data.userId <= 0) {
    return fail(400, { form, message: "A user ID is required." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to view site blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const context = { sessionToken, siteId }
    const [user, ban] = await Promise.all([
      userDisplayName(form.data.userId, context),
      siteBanGet(siteId, form.data.userId, context)
    ])
    return { form, user, ban }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function banSearchSettingsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    banSearchEnabled: data.get("banSearchEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid ban search settings." })
    }
    const res = await siteBanSearchUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.banSearchEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function blockSetAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    userId: submittedInteger(data, "userId"),
    reason: submittedText(data, "reason"),
    privateReason: submittedText(data, "privateReason"),
    bannedUntil: submittedText(data, "bannedUntil")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (
      form.userId <= 0 ||
      form.reason.length === 0 ||
      form.reason.length > 200 ||
      form.privateReason.length > 200
    ) {
      return fail(400, { ...form, message: "Invalid block details." })
    }
    if (form.bannedUntil !== "" && !/^\d{4}-\d{2}-\d{2}$/.test(form.bannedUntil)) {
      return fail(400, { ...form, message: "Invalid expiration date." })
    }
    await siteBanSet(
      {
        siteId,
        userId: form.userId,
        publicReason: form.reason,
        privateReason: form.privateReason,
        bannedUntil: form.bannedUntil === "" ? null : form.bannedUntil,
        createdBy: session.user_id,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res: true }
  } catch (error) {
    return failForActionError(error, form)
  }
}

const SITE_BAN_BATCH_MAX_TARGETS = 100

function parseBatchUserIds(value: string): number[] | null {
  const tokens = value.split(/[\s,]+/u).filter((token) => token.length > 0)
  if (tokens.length === 0 || tokens.length > SITE_BAN_BATCH_MAX_TARGETS) return null
  const userIds: number[] = []
  const seen = new Set<number>()
  for (const token of tokens) {
    if (!/^-?\d+$/u.test(token)) return null
    const userId = Number(token)
    if (!Number.isSafeInteger(userId) || seen.has(userId)) return null
    seen.add(userId)
    userIds.push(userId)
  }
  return userIds
}

export async function blockBatchAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    userIdsText: submittedText(data, "userIdsText"),
    reason: submittedText(data, "reason"),
    privateReason: submittedText(data, "privateReason"),
    bannedUntil: submittedText(data, "bannedUntil")
  }
  const batchForm = () => ({
    blockBatch: { ...form, results: null }
  })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...batchForm(),
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const userIds = parseBatchUserIds(form.userIdsText)
    if (
      userIds === null ||
      form.reason.length === 0 ||
      form.reason.length > 200 ||
      form.privateReason.length > 200
    ) {
      return fail(400, {
        ...batchForm(),
        message: "Enter 1 to 100 unique numeric user IDs and a block reason."
      })
    }
    if (form.bannedUntil !== "" && !/^\d{4}-\d{2}-\d{2}$/.test(form.bannedUntil)) {
      return fail(400, { ...batchForm(), message: "Invalid expiration date." })
    }
    const res = await siteBanSetBatch(
      {
        siteId,
        userIds,
        publicReason: form.reason,
        privateReason: form.privateReason,
        bannedUntil: form.bannedUntil === "" ? null : form.bannedUntil,
        createdBy: session.user_id,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return {
      blockBatch: {
        ...form,
        siteId,
        results: res.results
      },
      res: true
    }
  } catch (error) {
    return failForActionError(error, batchForm())
  }
}

export async function blockRemoveAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    userId: submittedInteger(data, "userId"),
    reason: submittedText(data, "reason")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.userId <= 0 || form.reason.length === 0 || form.reason.length > 200) {
      return fail(400, { ...form, message: "Invalid block details." })
    }
    const res = await siteBanRemove(
      {
        siteId,
        userId: form.userId,
        reason: form.reason,
        removedBy: session.user_id,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}
