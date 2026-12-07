import {
  pageHoldCreate,
  pageHoldGet,
  pageHoldGetHistory,
  pageHoldLift,
  pageLockCreate,
  pageLockHistory,
  pageLockReleaseGet,
  pageLockReleaseGrant,
  pageLockReleaseRevoke,
  pageLockRemove,
  pageLockWhitelistGet,
  pageLockWhitelistSet,
  pageSetLicense,
  pageSetRatingDisabled,
  pageSetRestrictions
} from "$lib/server/deepwell/page"
import {
  failForActionError,
  pageActionBaseSchema,
  readActionJson
} from "$lib/server/load/page/page-action-shared"
import { resolvePageActionRequestContext } from "$lib/server/load/page/page-action-context"
import { PageLockType } from "$lib/types"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"
import {
  array,
  boolean,
  nullable,
  number,
  object,
  optional,
  string,
  enum as vEnum
} from "valibot"

import type { RequestEvent } from "@sveltejs/kit"

export async function pageLockCreateAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  const form = await superValidate(request, valibot(pageLockSchema))
  if (!form.valid) {
    return fail(400, { form })
  }

  try {
    const { siteId, pageId, lockType, reason, expiresAt, overrideExisting } = form.data
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    await pageLockCreate(
      pageId,
      lockType,
      reason,
      expiresAt,
      overrideExisting,
      getClientAddress(),
      context.requestContext
    )
    return { form }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const pageLockSchema = object({
  ...pageActionBaseSchema,
  lockType: optional(vEnum(PageLockType), PageLockType.PermissionOnly),
  reason: string(),
  expiresAt: optional(string()),
  overrideExisting: optional(boolean(), false)
})

export async function pageLockRemoveAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    await pageLockRemove(pageId, getClientAddress(), context.requestContext)
    return {}
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageLockHistoryAction(event: RequestEvent) {
  const { request } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId
    })
    const res = await pageLockHistory(pageId, context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageIdActionSchema = object(pageActionBaseSchema)

export async function pageLockWhitelistGetAction(event: RequestEvent) {
  const { request } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId
    })
    const res = await pageLockWhitelistGet(pageId, context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageLockWhitelistSetAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, userIds } = await readActionJson(
      request,
      pageLockWhitelistSetSchema
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const res = await pageLockWhitelistSet(
      pageId,
      userIds,
      getClientAddress(),
      context.requestContext
    )
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageLockWhitelistSetSchema = object({
  ...pageActionBaseSchema,
  userIds: array(number())
})

export async function pageRatingDisabledSetAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, ratingDisabled } = await readActionJson(
      request,
      pageRatingDisabledSetSchema
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    await pageSetRatingDisabled(
      siteId,
      pageId,
      context.sessionUserId,
      ratingDisabled,
      getClientAddress(),
      context.requestContext
    )
    return { ratingDisabled }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageRatingDisabledSetSchema = object({
  ...pageActionBaseSchema,
  ratingDisabled: boolean()
})

export async function pageRestrictionsSetAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, sourceRestricted, historyRestricted } = await readActionJson(
      request,
      pageRestrictionsSetSchema
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    await pageSetRestrictions(
      siteId,
      pageId,
      context.sessionUserId,
      sourceRestricted,
      historyRestricted,
      getClientAddress(),
      context.requestContext
    )
    return { sourceRestricted, historyRestricted }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageRestrictionsSetSchema = object({
  ...pageActionBaseSchema,
  sourceRestricted: boolean(),
  historyRestricted: boolean()
})

export async function pageLockReleaseGetAction(event: RequestEvent) {
  const { request } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId
    })
    const res = await pageLockReleaseGet(pageId, context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageLockReleaseGrantAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, userId, expiresAt, reason } = await readActionJson(
      request,
      pageLockReleaseGrantSchema
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const res = await pageLockReleaseGrant(
      pageId,
      userId,
      expiresAt,
      reason,
      getClientAddress(),
      context.requestContext
    )
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageLockReleaseGrantSchema = object({
  ...pageActionBaseSchema,
  userId: number(),
  expiresAt: string(),
  reason: optional(string(), "")
})

export async function pageLockReleaseRevokeAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, releaseId } = await readActionJson(
      request,
      pageLockReleaseRevokeSchema
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const res = await pageLockReleaseRevoke(
      pageId,
      releaseId,
      getClientAddress(),
      context.requestContext
    )
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageLockReleaseRevokeSchema = object({
  ...pageActionBaseSchema,
  releaseId: number()
})

const pageHoldCreateSchema = object({
  ...pageActionBaseSchema,
  reason: string()
})

export async function pageHoldCreateAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, reason } = await readActionJson(request, pageHoldCreateSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const res = await pageHoldCreate(
      pageId,
      reason,
      getClientAddress(),
      context.requestContext
    )
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageHoldLiftAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const res = await pageHoldLift(pageId, getClientAddress(), context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageHoldGetAction(event: RequestEvent) {
  const { request } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId
    })
    const res = await pageHoldGet(pageId, context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageHoldGetHistoryAction(event: RequestEvent) {
  const { request } = event
  try {
    const { siteId, pageId } = await readActionJson(request, pageIdActionSchema)
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId
    })
    const res = await pageHoldGetHistory(pageId, context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageLicenseSetAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  try {
    const { siteId, pageId, license, licenseOther } = await readActionJson(
      request,
      pageLicenseSetSchema
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    await pageSetLicense(
      siteId,
      pageId,
      context.sessionUserId,
      license,
      licenseOther,
      getClientAddress(),
      context.requestContext
    )
    return { license, licenseOther }
  } catch (error) {
    return failForActionError(error)
  }
}

const pageLicenseSetSchema = object({
  ...pageActionBaseSchema,
  license: nullable(string()),
  licenseOther: nullable(string())
})
