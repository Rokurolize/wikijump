import type {
  DecoratedRolePermission,
  RoleModel,
  RolePermission
} from "$lib/server/deepwell/role"

export interface RolePermissionGroup {
  resourceType: string
  entries: DecoratedRolePermission[]
  activeCount: number
}

export function permissionKey(permission: RolePermission): string {
  return `${permission.resource_type}:${String(permission.resource_category ?? "*")}:${permission.action}`
}

export function initialSelectedRolePermissions(
  rolePermissions: DecoratedRolePermission[][]
): RolePermission[][] {
  return rolePermissions.map((permissions) =>
    permissions.filter((entry) => entry.active).map((entry) => entry.permission)
  )
}

export function groupRolePermissions(
  permissions: DecoratedRolePermission[]
): RolePermissionGroup[] {
  const byResource = new Map<string, DecoratedRolePermission[]>()
  for (const entry of permissions) {
    const resourceType = entry.permission.resource_type
    const bucket = byResource.get(resourceType)
    if (bucket) {
      bucket.push(entry)
    } else {
      byResource.set(resourceType, [entry])
    }
  }

  return [...byResource.entries()]
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([resourceType, entries]) => ({
      resourceType,
      entries,
      activeCount: entries.filter((entry) => entry.active).length
    }))
}

export function resolveParentRoleName(
  role: Pick<RoleModel, "parent_role_id">,
  roles: Pick<RoleModel, "role_id" | "name">[]
): string | null {
  if (role.parent_role_id === null) return null
  return (
    roles.find((candidate) => candidate.role_id === role.parent_role_id)?.name ?? null
  )
}

export function formatPermissionCategory(category: string | number | null): string {
  if (category === null || category === "") return "*"
  return String(category)
}
