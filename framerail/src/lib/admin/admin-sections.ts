import type { TranslateKeys } from "$lib/types"

export const ADMIN_SECTIONS = [
  "all",
  "site",
  "members",
  "forum",
  "moderation",
  "audit",
  "transfer",
  "platform",
  "domains",
  "roles",
  "blocks"
] as const

export type AdminSection = (typeof ADMIN_SECTIONS)[number]

const SECTION_ALIASES: Record<string, AdminSection> = {
  settings: "site",
  general: "site",
  member: "members",
  filters: "moderation",
  reviews: "moderation",
  domain: "domains",
  permissions: "roles"
}

const SECTION_GROUPS: Record<Exclude<AdminSection, "all">, readonly AdminSection[]> = {
  site: ["site"],
  members: ["members"],
  forum: ["forum"],
  moderation: ["moderation"],
  audit: ["audit"],
  transfer: ["transfer"],
  platform: ["platform"],
  domains: ["domains"],
  roles: ["roles"],
  blocks: ["blocks"]
}

const SECTION_TRANSLATION_PREFIXES: Record<AdminSection, readonly string[]> = {
  all: [],
  site: ["site-info.", "wiki-page-layout.", "admin-access-policy.", "admin-mailto."],
  members: ["admin-members."],
  forum: ["admin-forum."],
  moderation: ["admin-filters.", "admin-slug-rules.", "admin-review."],
  audit: ["admin-audit."],
  transfer: ["admin-settings-transfer."],
  platform: [],
  domains: [],
  roles: [],
  blocks: ["admin-blocks."]
}

export const ADMIN_SECTION_FIELDS: Record<AdminSection, readonly string[]> = {
  all: [],
  site: [
    "adminForm",
    "accessPolicyForm",
    "navigationForm",
    "licenseForm",
    "templateForm",
    "ratingForm",
    "siteIconsForm",
    "forumNestingForm",
    "discussionForm",
    "analyticsForm",
    "toolbarForm",
    "membershipForm",
    "membershipReviewForm",
    "membershipApplications",
    "themeForm",
    "autonumberForm",
    "layoutForm",
    "categories",
    "pageTemplates",
    "siteMetaTags"
  ],
  members: [
    "membershipForm",
    "membershipReviewForm",
    "membershipApplications",
    "roles",
    "rolePermissions",
    "siteMembers",
    "membersSearch"
  ],
  forum: [
    "accessPolicyForm",
    "forumNestingForm",
    "discussionForm",
    "forumStructure",
    "categories"
  ],
  moderation: ["siteFilters", "platformFilters", "moderationReviews", "slugRules"],
  audit: ["auditEvents", "auditMonitors", "auditQuery"],
  transfer: [],
  platform: ["isPlatformStaff", "platformSettings"],
  domains: ["domainForm", "siteAuthority", "customDomains"],
  roles: ["roleForm", "roles", "rolePermissions"],
  blocks: ["blockLookupForm"]
}

export function parseAdminSection(value: string | null | undefined): AdminSection | null {
  if (!value) return null
  const normalized = value.trim().toLowerCase()
  if ((ADMIN_SECTIONS as readonly string[]).includes(normalized)) {
    return normalized as AdminSection
  }
  return SECTION_ALIASES[normalized] ?? null
}

export function requestedAdminSection(request: Request): AdminSection {
  return parseAdminSection(new URL(request.url).searchParams.get("section")) ?? "all"
}

export function adminSectionUses(
  section: AdminSection,
  group: Exclude<AdminSection, "all">
): boolean {
  return section === "all" || SECTION_GROUPS[group].includes(section)
}

export function adminTranslationKeys(
  keys: TranslateKeys,
  section: AdminSection
): TranslateKeys {
  if (section === "all") return keys
  const prefixes = SECTION_TRANSLATION_PREFIXES[section]
  const selected: TranslateKeys = {}
  for (const [key, value] of Object.entries(keys)) {
    if (
      key === "footer-license-unless" ||
      key === "admin-unauthorized" ||
      key === "error-api.GENERIC" ||
      key === "edit" ||
      key === "save" ||
      key === "cancel" ||
      prefixes.some((prefix) => key.startsWith(prefix))
    ) {
      selected[key as keyof TranslateKeys] = value
    }
  }
  return selected
}

export function projectAdminViewData<T extends Record<string, unknown>>(
  data: T,
  section: AdminSection
): Partial<T> {
  if (section === "all") return data
  const projected: Record<string, unknown> = {}
  for (const key of [
    "view",
    "adminSection",
    "html",
    "internationalization",
    ...ADMIN_SECTION_FIELDS[section]
  ]) {
    if (key in data && data[key] !== undefined) projected[key] = data[key]
  }
  return projected as Partial<T>
}
