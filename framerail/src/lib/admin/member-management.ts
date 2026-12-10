import type { SiteMemberView } from "$lib/server/deepwell/membership"
import type { RoleModel } from "$lib/server/deepwell/role"

export type MemberRoleFilter = "all" | "unassigned" | string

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
