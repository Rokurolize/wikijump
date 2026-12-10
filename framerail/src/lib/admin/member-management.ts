import type { SiteMemberView } from "$lib/server/deepwell/membership"
import type { RoleModel } from "$lib/server/deepwell/role"

export type MemberRoleFilter = "all" | "unassigned" | string

const QUICK_PROMOTION_ROLE_NAMES = new Set(["moderator", "admin", "staff"])

export function availableQuickPromotionRoles(
  member: Pick<SiteMemberView, "roles">,
  assignableRoles: Pick<RoleModel, "role_id" | "name">[]
): Pick<RoleModel, "role_id" | "name">[] {
  const heldRoleIds = new Set(member.roles.map((role) => role.role_id))
  return assignableRoles.filter(
    (role) =>
      QUICK_PROMOTION_ROLE_NAMES.has(role.name.toLowerCase()) &&
      !heldRoleIds.has(role.role_id)
  )
}

export function formatAuditEventSummary(eventType: string): string | null {
  switch (eventType) {
    case "site_member.join":
      return "A new member joined your site"
    case "site_member.leave":
      return "A member left your site"
    case "site_member.remove":
      return "A member was removed from your site"
    default:
      return null
  }
}

export interface MemberRoleCountSummary {
  roleId: number
  name: string
  count: number
}

export function filterMembersByRole(
  members: SiteMemberView[],
  filter: MemberRoleFilter
): SiteMemberView[] {
  if (filter === "all" || filter === "") return members
  if (filter === "unassigned") {
    return members.filter((member) => member.roles.length === 0)
  }
  const roleId = Number(filter)
  if (!Number.isSafeInteger(roleId)) return members
  return members.filter((member) => member.roles.some((role) => role.role_id === roleId))
}

export function summarizeMemberRoles(
  members: SiteMemberView[],
  assignableRoles: Pick<RoleModel, "role_id" | "name">[]
): {
  roleCounts: MemberRoleCountSummary[]
  unassignedCount: number
} {
  const counts = new Map<number, number>()
  let unassignedCount = 0

  for (const member of members) {
    if (member.roles.length === 0) {
      unassignedCount += 1
      continue
    }
    for (const role of member.roles) {
      counts.set(role.role_id, (counts.get(role.role_id) ?? 0) + 1)
    }
  }

  return {
    roleCounts: assignableRoles.map((role) => ({
      roleId: role.role_id,
      name: role.name,
      count: counts.get(role.role_id) ?? 0
    })),
    unassignedCount
  }
}

export interface MemberRemoveAndBanInput {
  userId: number
  publicReason: string
  privateReason: string
}

export function validateMemberRemoveAndBanInput(
  input: MemberRemoveAndBanInput
): string | null {
  if (!Number.isSafeInteger(input.userId) || input.userId === 0) {
    return "Invalid member target."
  }
  const trimmedPublic = input.publicReason.trim()
  if (trimmedPublic.length === 0 || trimmedPublic.length > 200) {
    return "Ban reason is required and must be 200 characters or fewer."
  }
  if (input.privateReason.trim().length > 500) {
    return "Private ban note must be 500 characters or fewer."
  }
  return null
}
