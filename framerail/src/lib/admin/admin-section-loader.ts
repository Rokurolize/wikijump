import type { AdminSection } from "$lib/admin/admin-sections"

export type AdminSectionModule = {
  default: typeof import("../../routes/(native)/[x+2d]/admin/AdminAllSections.svelte").default
}

const sectionLoaders: Record<AdminSection, () => Promise<AdminSectionModule>> = {
  all: () => import("../../routes/(native)/[x+2d]/admin/AdminAllSections.svelte"),
  site: () => import("../../routes/(native)/[x+2d]/admin/AdminSiteSection.svelte"),
  members: () => import("../../routes/(native)/[x+2d]/admin/AdminMembersSection.svelte"),
  forum: () => import("../../routes/(native)/[x+2d]/admin/AdminForumSection.svelte"),
  moderation: () =>
    import("../../routes/(native)/[x+2d]/admin/AdminModerationSection.svelte"),
  audit: () => import("../../routes/(native)/[x+2d]/admin/AdminAuditSection.svelte"),
  transfer: () =>
    import("../../routes/(native)/[x+2d]/admin/AdminTransferSection.svelte"),
  platform: () =>
    import("../../routes/(native)/[x+2d]/admin/AdminPlatformSection.svelte"),
  domains: () => import("../../routes/(native)/[x+2d]/admin/AdminDomainsSection.svelte"),
  roles: () => import("../../routes/(native)/[x+2d]/admin/AdminRolesSection.svelte"),
  blocks: () => import("../../routes/(native)/[x+2d]/admin/AdminBlocksSection.svelte")
}

const resolved = new Map<AdminSection, AdminSectionModule["default"]>()

export const loadAdminSection = async (section: AdminSection) => {
  const existing = resolved.get(section)
  if (existing) return existing
  const component = (await sectionLoaders[section]()).default
  resolved.set(section, component)
  return component
}

export const resolvedAdminSection = (section: AdminSection) => resolved.get(section)
