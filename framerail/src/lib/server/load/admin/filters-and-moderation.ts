import {
  filterCreate,
  filterDelete,
  filterRestore,
  filterUpdate,
  filterValues,
  type FilterType
} from "$lib/server/deepwell/filter"
import { moderationReviewResolve } from "$lib/server/deepwell/moderation"
import {
  slugRuleCreate,
  slugRuleDelete,
  type SlugRuleKind
} from "$lib/server/deepwell/slug-rule"
import { failForActionError } from "$lib/server/load/action-error"
import { fail } from "sveltekit-superforms"

import type { RequestEvent } from "@sveltejs/kit"

import { filterActionContext, slugRuleActionContext, submittedInteger } from "./shared"

function parseFilterForm(formData: FormData):
  | {
      ok: true
      regex: string
      description: string
      filterTypes: FilterType[]
      caseSensitive: boolean
      matchKind: "regex" | "substring"
      severity: "block" | "flag"
      publicReason: string | null
    }
  | { ok: false; response: ReturnType<typeof fail> } {
  const regexText = String(formData.get("regex") ?? "").trim()
  const description = String(formData.get("description") ?? "").trim()
  const allowedTypes = new Set(["User", "Email", "Page", "File", "Forum", "Message"])
  const filterTypes = formData
    .getAll("filterTypes")
    .map(String)
    .filter((value): value is FilterType => allowedTypes.has(value as FilterType))
  const caseSensitive = formData.get("caseSensitive") === "true"
  const matchKindValue = String(formData.get("matchKind") ?? "regex")
  const severityValue = String(formData.get("severity") ?? "block")
  const matchKind =
    matchKindValue === "substring" ? ("substring" as const) : ("regex" as const)
  const severity = severityValue === "flag" ? ("flag" as const) : ("block" as const)
  const publicReasonText = String(formData.get("publicReason") ?? "").trim()
  const publicReason = publicReasonText.length === 0 ? null : publicReasonText

  if (regexText.length === 0 || regexText.length > 4096) {
    return { ok: false, response: fail(400, { message: "invalid filter regex" }) }
  }
  if (filterTypes.length !== formData.getAll("filterTypes").length) {
    return { ok: false, response: fail(400, { message: "invalid filter type" }) }
  }
  if (
    (matchKindValue !== "regex" && matchKindValue !== "substring") ||
    (severityValue !== "block" && severityValue !== "flag")
  ) {
    return { ok: false, response: fail(400, { message: "invalid filter tier fields" }) }
  }
  if (matchKind === "substring" && severity === "block" && publicReason === null) {
    return {
      ok: false,
      response: fail(400, { message: "literal block filters require a public reason" })
    }
  }
  return {
    ok: true,
    regex: regexText,
    description,
    filterTypes,
    caseSensitive,
    matchKind,
    severity,
    publicReason
  }
}

export async function filterCreateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context) return fail(401, { message: "filter management session required" })

  const formData = await request.formData()
  const parsed = parseFilterForm(formData)
  if (!parsed.ok) return parsed.response
  const scope = String(formData.get("scope") ?? "site")
  if (scope !== "site" && scope !== "platform") {
    return fail(400, { message: "invalid filter scope" })
  }

  try {
    const filter = await filterCreate(
      scope === "platform" ? null : context.siteId,
      filterValues(
        parsed.regex,
        parsed.description,
        parsed.filterTypes,
        parsed.caseSensitive,
        parsed.matchKind,
        parsed.severity,
        parsed.publicReason
      ),
      getClientAddress(),
      context
    )
    return { filterManagement: true, filter }
  } catch (err) {
    return failForActionError(err, { filterManagement: true })
  }
}

export async function filterUpdateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context) return fail(401, { message: "filter management session required" })

  const formData = await request.formData()
  const parsed = parseFilterForm(formData)
  if (!parsed.ok) return parsed.response
  const filterId = Math.trunc(Number(formData.get("filterId")))
  if (!Number.isFinite(filterId) || filterId <= 0) {
    return fail(400, { message: "invalid filterId" })
  }

  try {
    const filter = await filterUpdate(
      filterId,
      filterValues(
        parsed.regex,
        parsed.description,
        parsed.filterTypes,
        parsed.caseSensitive,
        parsed.matchKind,
        parsed.severity,
        parsed.publicReason
      ),
      getClientAddress(),
      context
    )
    return { filterManagement: true, filter }
  } catch (err) {
    return failForActionError(err, { filterManagement: true })
  }
}

export async function filterDeleteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context) return fail(401, { message: "filter management session required" })

  const formData = await request.formData()
  const filterId = Math.trunc(Number(formData.get("filterId")))
  if (!Number.isFinite(filterId) || filterId <= 0) {
    return fail(400, { message: "invalid filterId" })
  }

  try {
    const filter = await filterDelete(filterId, getClientAddress(), context)
    return { filterManagement: true, filter }
  } catch (err) {
    return failForActionError(err, { filterManagement: true })
  }
}

export async function filterRestoreAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context) return fail(401, { message: "filter management session required" })

  const formData = await request.formData()
  const filterId = Math.trunc(Number(formData.get("filterId")))
  if (!Number.isFinite(filterId) || filterId <= 0) {
    return fail(400, { message: "invalid filterId" })
  }

  try {
    const filter = await filterRestore(filterId, getClientAddress(), context)
    return { filterManagement: true, filter }
  } catch (err) {
    return failForActionError(err, { filterManagement: true })
  }
}

export async function slugRuleCreateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = slugRuleActionContext(request, cookies)
  if (!context) return fail(401, { message: "slug rule management session required" })

  const formData = await request.formData()
  const pattern = String(formData.get("pattern") ?? "").trim()
  const kindValue = String(formData.get("kind") ?? "blacklist")
  const noteText = String(formData.get("note") ?? "").trim()
  const note = noteText.length === 0 ? null : noteText
  if (pattern.length === 0 || pattern.length > 4096) {
    return fail(400, { message: "invalid slug rule pattern" })
  }
  if (kindValue !== "blacklist" && kindValue !== "whitelist") {
    return fail(400, { message: "invalid slug rule kind" })
  }
  const kind = kindValue as SlugRuleKind

  try {
    const rule = await slugRuleCreate(
      context.siteId,
      kind,
      pattern,
      note,
      getClientAddress(),
      context
    )
    return { slugRuleManagement: true, rule }
  } catch (err) {
    return failForActionError(err, { slugRuleManagement: true })
  }
}

export async function slugRuleDeleteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = slugRuleActionContext(request, cookies)
  if (!context) return fail(401, { message: "slug rule management session required" })

  const formData = await request.formData()
  const slugRuleId = Math.trunc(Number(formData.get("slugRuleId")))
  if (!Number.isFinite(slugRuleId) || slugRuleId <= 0) {
    return fail(400, { message: "invalid slugRuleId" })
  }

  try {
    const rule = await slugRuleDelete(slugRuleId, getClientAddress(), context)
    return { slugRuleManagement: true, rule }
  } catch (err) {
    return failForActionError(err, { slugRuleManagement: true })
  }
}

export async function moderationReviewResolveAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context) return fail(401, { message: "moderation review session required" })
  const formData = await request.formData()
  const reviewItemId = submittedInteger(formData, "reviewItemId")
  const outcome = String(formData.get("outcome") ?? "")
  const noteText = String(formData.get("resolutionNote") ?? "").trim()
  if (
    reviewItemId <= 0 ||
    !["action_taken", "no_action", "invalid_spam"].includes(outcome)
  ) {
    return fail(400, { message: "invalid moderation review resolution" })
  }
  try {
    const item = await moderationReviewResolve(
      reviewItemId,
      outcome,
      noteText.length === 0 ? null : noteText,
      getClientAddress(),
      context
    )
    return { moderationReview: true, item }
  } catch (err) {
    return failForActionError(err, { moderationReview: true })
  }
}
