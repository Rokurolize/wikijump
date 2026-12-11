import type { Cookies } from "@sveltejs/kit"
import type { AuditLogQuery } from "$lib/server/deepwell/audit"
import {
  listSiteRoles,
  type RoleModel,
  type RolePermission
} from "$lib/server/deepwell/role"
import { PageActionContextMismatchError } from "$lib/server/load/action-error"
import { loadSiteInfo } from "$lib/server/load/site-info"

export function submittedText(data: FormData, name: string): string {
  const value = data.get(name)
  return typeof value === "string" ? value.trim() : ""
}

export function submittedInteger(data: FormData, name: string): number {
  const value = data.get(name)
  if (typeof value !== "string" || value.trim() === "") return -1
  const parsed = Number(value)
  return Number.isSafeInteger(parsed) ? parsed : -1
}

export function submittedUserId(data: FormData): number {
  const value = Number(data.get("userId"))
  return Number.isSafeInteger(value) && value > 0 ? value : 0
}

export function submittedIntegerList(data: FormData, name: string): number[] {
  return [
    ...new Set(
      data
        .getAll(name)
        .map((value) => Number(value))
        .filter((value) => Number.isSafeInteger(value) && value > 0)
    )
  ]
}

export const MEMBER_LIST_PAGE_SIZE = 25

export function requestedMembersOffset(request: Request): number {
  const raw = new URL(request.url).searchParams.get("membersOffset")
  if (raw === null) return 0
  const offset = Number(raw)
  return Number.isSafeInteger(offset) && offset > 0 ? offset : 0
}

export function requestedMembersSearch(request: Request): string {
  return new URL(request.url).searchParams.get("membersSearch")?.trim() ?? ""
}

export function requestedAuditQuery(request: Request, siteId: number): AuditLogQuery {
  const search = new URL(request.url).searchParams
  const eventType = search.get("auditEventType")?.trim()
  const eventTypePrefix = search.get("auditEventTypePrefix")?.trim()
  const cursorRaw = Number(search.get("auditCursor"))
  const cursor = Number.isSafeInteger(cursorRaw) && cursorRaw > 0 ? cursorRaw : undefined
  return {
    scope: "site",
    "site_id": siteId,
    ...(eventType ? { "event_type": eventType } : {}),
    ...(eventTypePrefix ? { "event_type_prefix": eventTypePrefix } : {}),
    ...(cursor ? { cursor } : {}),
    limit: 25
  }
}

export function submittedRevision(data: FormData, name: string): number {
  const value = data.get(name)
  if (typeof value !== "string" || value.trim() === "") return -1
  const revision = Number(value)
  return Number.isSafeInteger(revision) ? revision : -1
}

export async function requireSiteRole(
  siteId: number,
  roleId: number,
  context: { sessionToken: string; siteId: number }
): Promise<RoleModel> {
  const roles = await listSiteRoles(siteId, context)
  const role = roles.find((entry) => entry.role_id === roleId)
  if (!role) {
    throw new PageActionContextMismatchError("Permission denied.")
  }
  return role
}

export function parseRolePermissions(value: FormDataEntryValue | null): RolePermission[] {
  if (typeof value !== "string") {
    throw new Error("Invalid permissions.")
  }
  const parsed: unknown = JSON.parse(value)
  if (!Array.isArray(parsed)) {
    throw new Error("Invalid permissions.")
  }
  return parsed.map((entry) => {
    if (!entry || typeof entry !== "object") {
      throw new Error("Invalid permissions.")
    }
    const permission = entry as Record<string, unknown>
    if (
      typeof permission.resource_type !== "string" ||
      typeof permission.action !== "string" ||
      (permission.resource_category !== null &&
        typeof permission.resource_category !== "string" &&
        typeof permission.resource_category !== "number")
    ) {
      throw new Error("Invalid permissions.")
    }
    return {
      resource_type: permission.resource_type,
      resource_category: permission.resource_category as string | number | null,
      action: permission.action
    }
  })
}

export function emptyToNull(value: string): string | null {
  const trimmed = value.trim()
  return trimmed.length > 0 ? trimmed : null
}

export function loadTrustedAdminSiteId(
  request: Request,
  submittedSiteId: number
): number {
  const { siteId } = loadSiteInfo(request.headers)
  if (submittedSiteId !== siteId) {
    throw new PageActionContextMismatchError("Permission denied.")
  }
  return siteId
}

export function filterActionContext(request: Request, cookies: Cookies) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return null
  return { sessionToken, siteId }
}

export function slugRuleActionContext(request: Request, cookies: Cookies) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return null
  return { sessionToken, siteId }
}
