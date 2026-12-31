import defaults from "$lib/defaults"
import { auditLogList, auditMonitorList } from "$lib/server/deepwell/audit"
import { customDomainList, siteDomain } from "$lib/server/deepwell/domain"
import { filterList } from "$lib/server/deepwell/filter"
import { forumStructureGet } from "$lib/server/deepwell/forum"
import { memberList, membershipApplicationList } from "$lib/server/deepwell/membership"
import {
  moderationReviewGet,
  moderationReviewList
} from "$lib/server/deepwell/moderation"
import {
  siteMetaTags as fetchSiteMetaTags,
  type PageMetaTag
} from "$lib/server/deepwell/page"
import { platformSettingsGet } from "$lib/server/deepwell/platform-settings"
import {
  isNotAuthenticatedError,
  isPermissionDeniedError
} from "$lib/server/deepwell/public-error"
import {
  getDecoratedRolePermissions,
  listSiteRoles,
  type DecoratedRolePermission
} from "$lib/server/deepwell/role"
import { slugRuleList } from "$lib/server/deepwell/slug-rule"
import { translate } from "$lib/server/deepwell/translate"
import { adminView, type PreloadDataAsync } from "$lib/server/deepwell/views"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { error } from "@sveltejs/kit"
import { superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { TranslateKeys } from "$lib/types"
import type { Cookies } from "@sveltejs/kit"

import {
  accessPolicySchema,
  adminSchema,
  analyticsSchema,
  autonumberSchema,
  blockLookupSchema,
  discussionSchema,
  domainSchema,
  forumNestingSchema,
  layoutSchema,
  licenseSchema,
  membershipSchema,
  navigationSchema,
  ratingSchema,
  roleSchema,
  siteIconsSchema,
  templateSchema,
  themeSchema,
  toolbarSchema
} from "./schemas"
import {
  MEMBER_LIST_PAGE_SIZE,
  requestedAuditQuery,
  requestedMembersOffset,
  requestedMembersSearch
} from "./shared"
import { loadAdminSection } from "$lib/admin/admin-section-loader"
import {
  adminSectionUses,
  adminTranslationKeys,
  projectAdminViewData,
  requestedAdminSection
} from "$lib/admin/admin-sections"

const adminAdapter = valibot(adminSchema)
const accessPolicyAdapter = valibot(accessPolicySchema)
const navigationAdapter = valibot(navigationSchema)
const licenseAdapter = valibot(licenseSchema)
const templateAdapter = valibot(templateSchema)
const ratingAdapter = valibot(ratingSchema)
const siteIconsAdapter = valibot(siteIconsSchema)
const forumNestingAdapter = valibot(forumNestingSchema)
const discussionAdapter = valibot(discussionSchema)
const analyticsAdapter = valibot(analyticsSchema)
const toolbarAdapter = valibot(toolbarSchema)
const membershipAdapter = valibot(membershipSchema)
const themeAdapter = valibot(themeSchema)
const autonumberAdapter = valibot(autonumberSchema)
const layoutAdapter = valibot(layoutSchema)
const domainAdapter = valibot(domainSchema)
const roleAdapter = valibot(roleSchema)
const blockLookupAdapter = valibot(blockLookupSchema)

const ADMIN_TRANSLATE_KEYS: TranslateKeys = {
  "admin-members.heading": {},
  "admin-members.empty": {},
  "admin-members.user": {},
  "admin-members.joined": {},
  "admin-members.join-state": {},
  "admin-members.roles": {},
  "admin-members.staff-designation": {},
  "admin-members.actions": {},
  "admin-members.join-state-created-site": {},
  "admin-members.join-state-self-joined": {},
  "admin-members.join-state-password": {},
  "admin-members.join-state-accepted": {},
  "admin-members.join-state-invitation": {},
  "admin-members.join-state-imported": {},
  "admin-members.save-roles": {},
  "admin-members.remove-member": {},
  "admin-members.remove-reason": {},
  "admin-members.no-assignable-roles": {},
  "admin-members.role-expires": {},
  "admin-members.showing": {},
  "admin-members.previous": {},
  "admin-members.next": {},
  "admin-members.deleted-user": {},
  "admin-members.search-label": {},
  "admin-members.search-help": {},
  "admin-members.search-submit": {},
  "admin-members.search-clear": {},
  "admin-members.empty-search": {},
  "admin-blocks.batch-heading": {},
  "admin-blocks.batch-description": {},
  "admin-blocks.user-ids": {},
  "admin-blocks.user-ids-help": {},
  "admin-blocks.reason": {},
  "admin-blocks.private-reason": {},
  "admin-blocks.ban-search-heading": {},
  "admin-blocks.ban-search-description": {},
  "admin-blocks.ban-search-enabled": {},
  "admin-blocks.expires": {},
  "admin-blocks.submit": {},
  "admin-blocks.results-heading": {},
  "admin-blocks.user": {},
  "admin-blocks.outcome": {},
  "admin-blocks.outcome-banned": {},
  "admin-blocks.outcome-already-banned": {},
  "admin-blocks.outcome-not-found": {},
  "admin-blocks.outcome-not-permitted": {},
  "admin-blocks.outcome-invalid": {},
  "admin-forum.enabled-heading": {},
  "admin-forum.enabled-description": {},
  "admin-forum.enabled-toggle": {},
  "admin-forum.enabled-submit": {},
  "admin-forum.disabled-notice": {},
  "admin-forum.tier-locks-heading": {},
  "admin-forum.tier-locks-description": {},
  "admin-forum.tier-lock": {},
  "admin-forum.tier-unlock": {},
  "admin-forum.tier-locked": {},
  "admin-forum.tier-reason": {},
  "admin-forum.tier-reason-placeholder": {},
  "admin-forum.tier-no-forums": {},
  "admin-mailto.enabled-heading": {},
  "admin-mailto.enabled-description": {},
  "admin-mailto.enabled-toggle": {},
  "admin-mailto.enabled-submit": {},
  "admin-forum.signatures-enabled-heading": {},
  "admin-forum.signatures-enabled-description": {},
  "admin-forum.signatures-enabled-toggle": {},
  "admin-forum.signatures-enabled-submit": {},
  "admin-forum.signatures-disabled-notice": {},
  "admin-access-policy.cross-site-includes-heading": {},
  "admin-access-policy.cross-site-includes-description": {},
  "admin-access-policy.cross-site-includes-label": {},
  "admin-access-policy.cross-site-includes-save": {},
  "admin-filters.heading": {},
  "admin-filters.description": {},
  "admin-filters.scope": {},
  "admin-filters.scope-site": {},
  "admin-filters.scope-platform": {},
  "admin-filters.create": {},
  "admin-filters.regex": {},
  "admin-filters.description-label": {},
  "admin-filters.types": {},
  "admin-filters.case-sensitive": {},
  "admin-filters.actions": {},
  "admin-filters.update": {},
  "admin-filters.delete": {},
  "admin-filters.restore": {},
  "admin-filters.active": {},
  "admin-filters.deleted": {},
  "admin-filters.empty": {},
  "admin-filters.id": {},
  "admin-filters.user": {},
  "admin-filters.email": {},
  "admin-filters.page": {},
  "admin-filters.file": {},
  "admin-filters.forum": {},
  "admin-filters.message": {},
  "admin-filters.match-kind": {},
  "admin-filters.match-kind-regex": {},
  "admin-filters.match-kind-substring": {},
  "admin-filters.severity": {},
  "admin-filters.severity-block": {},
  "admin-filters.severity-flag": {},
  "admin-filters.public-reason": {},
  "admin-slug-rules.heading": {},
  "admin-slug-rules.description": {},
  "admin-slug-rules.pattern": {},
  "admin-slug-rules.kind": {},
  "admin-slug-rules.kind-blacklist": {},
  "admin-slug-rules.kind-whitelist": {},
  "admin-slug-rules.note": {},
  "admin-slug-rules.create": {},
  "admin-slug-rules.delete": {},
  "admin-slug-rules.empty": {},
  "admin-slug-rules.id": {},
  "admin-slug-rules.actions": {},
  "admin-review.heading": {},
  "admin-review.description": {},
  "admin-review.empty": {},
  "admin-review.item": {},
  "admin-review.type": {},
  "admin-review.reporter": {},
  "admin-review.reason": {},
  "admin-review.report-body": {},
  "admin-review.object": {},
  "admin-review.field": {},
  "admin-review.submitted-value": {},
  "admin-review.occurrences": {},
  "admin-review.public-reason": {},
  "admin-review.outcome": {},
  "admin-review.outcome-action-taken": {},
  "admin-review.outcome-no-action": {},
  "admin-review.outcome-invalid-spam": {},
  "admin-review.note": {},
  "admin-review.resolve": {},
  "admin-review.vandalism-score": {},
  "admin-review.score-value": {},
  "admin-review.threshold": {},
  "admin-review.model-version": {},
  "admin-review.heuristic-version": {},
  "admin-review.factors": {},
  "admin-settings-transfer.heading": {},
  "admin-settings-transfer.description": {},
  "admin-settings-transfer.export-heading": {},
  "admin-settings-transfer.export-description": {},
  "admin-settings-transfer.export-download": {},
  "admin-settings-transfer.import-heading": {},
  "admin-settings-transfer.import-description": {},
  "admin-settings-transfer.import-file": {},
  "admin-settings-transfer.import-categories": {},
  "admin-settings-transfer.import-confirm": {},
  "admin-settings-transfer.import-confirm-detail": {},
  "admin-settings-transfer.import-submit": {},
  "admin-settings-transfer.importing": {},
  "admin-settings-transfer.import-success": {},
  "admin-settings-transfer.import-failed": {},
  "admin-settings-transfer.download-snapshot": {},
  "admin-settings-transfer.category-general": {},
  "admin-settings-transfer.category-page-categories": {},
  "admin-settings-transfer.category-bans": {},
  "admin-settings-transfer.category-roles": {},
  "admin-settings-transfer.category-forum-structure": {},
  "admin-settings-transfer.category-membership": {},
  "admin-settings-transfer.category-not-in-file": {},
  "admin-settings-transfer.error-no-categories": {},
  "admin-settings-transfer.error-import-failed": {},
  "admin-audit.heading": {},
  "admin-audit.empty": {},
  "admin-audit.event": {},
  "admin-audit.time": {},
  "admin-audit.actor": {},
  "admin-audit.subject": {},
  "admin-audit.site": {},
  "admin-audit.page": {},
  "admin-audit.ip-address": {},
  "admin-audit.metadata": {},
  "admin-audit.redacted": {},
  "admin-audit.filter-event-type": {},
  "admin-audit.apply-filter": {},
  "admin-audit.clear-filter": {},
  "admin-audit.next": {},
  "admin-audit.monitors-heading": {},
  "admin-audit.monitor-name": {},
  "admin-audit.monitor-event-type": {},
  "admin-audit.monitor-event-prefix": {},
  "admin-audit.monitor-save": {},
  "admin-audit.monitor-delete": {},
  "admin-audit.monitor-apply": {},
  "admin-audit.monitors-empty": {}
}

export async function loadAdminPage(
  request: Request,
  cookies: Cookies,
  preloadData: PreloadDataAsync
) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  const section = requestedAdminSection(request)
  const loadsSite = adminSectionUses(section, "site")
  const loadsMembers = adminSectionUses(section, "members")
  const loadsForum = adminSectionUses(section, "forum")
  const loadsModeration = adminSectionUses(section, "moderation")
  const loadsAudit = adminSectionUses(section, "audit")
  const loadsPlatform = adminSectionUses(section, "platform")
  const loadsDomains = adminSectionUses(section, "domains")
  const loadsRoles = adminSectionUses(section, "roles")
  const loadsBlocks = adminSectionUses(section, "blocks")
  const membersOffset = loadsMembers ? requestedMembersOffset(request) : 0
  const membersSearch = loadsMembers ? requestedMembersSearch(request) : ""
  const auditQuery = loadsAudit ? requestedAuditQuery(request, siteId) : undefined
  const [, parentData] = await Promise.all([loadAdminSection(section), preloadData()])
  const locales = parentData.locales

  const response = await adminView(siteId, locales, sessionToken)

  const baseTranslateKeys: TranslateKeys = {
    ...defaults.translateKeys,
    "footer-license-unless": {
      license: parentData.license_name,
      "license_url": parentData.license_url
    }
  }

  if (response.type !== "site_found") {
    const internationalization = await translate(
      locales,
      adminTranslationKeys(
        {
          ...baseTranslateKeys,
          "admin-unauthorized": {},
          "error-api.GENERIC": {}
        },
        section
      ),
      undefined,
      `admin-${section}`
    )
    // The error body is serialized verbatim into this route's
    // __data.json response, so it carries only what the admin error
    // page renders. The admin forms below are built from site settings
    // and must never be part of an unauthorized response.
    error(401, {
      view: response.type,
      html: response.data.html,
      internationalization
    } as App.Error)
  }

  const adminContext = sessionToken ? { sessionToken, siteId } : null
  const isPlatformStaff = response.data.is_platform_staff && Boolean(adminContext)
  const loadAuthorizedAdminData = async <T>(
    operation: () => Promise<T>
  ): Promise<T | null> => {
    try {
      return await operation()
    } catch (error) {
      if (isPermissionDeniedError(error) || isNotAuthenticatedError(error)) return null
      throw error
    }
  }
  const loadReviewItems = async () => {
    if (!loadsModeration || !adminContext) return null
    try {
      const list = await moderationReviewList(
        isPlatformStaff ? undefined : siteId,
        "open",
        adminContext
      )
      return await Promise.all(
        list.items.map((item) => moderationReviewGet(item.review_item_id, adminContext))
      )
    } catch (error) {
      if (isPermissionDeniedError(error) || isNotAuthenticatedError(error)) return null
      throw error
    }
  }
  const loadRoleState = async () => {
    if (!adminContext || !(loadsRoles || loadsMembers)) {
      const roleForm = loadsRoles
        ? await superValidate(
            { siteId, name: "", description: "", parentRoleId: 0 },
            roleAdapter
          )
        : (undefined as never)
      return {
        roles: [],
        rolePermissions: [] as DecoratedRolePermission[][],
        roleForm
      }
    }
    const roles = await listSiteRoles(siteId, adminContext)
    const [rolePermissions, roleForm] = await Promise.all([
      Promise.all(
        roles.map((role) =>
          getDecoratedRolePermissions(siteId, role.role_id, adminContext)
        )
      ),
      loadsRoles
        ? superValidate(
            {
              siteId,
              name: "",
              description: "",
              parentRoleId: roles[0]?.role_id ?? 0
            },
            roleAdapter
          )
        : Promise.resolve(undefined as never)
    ])
    return { roles, rolePermissions, roleForm }
  }

  const [
    internationalization,
    membershipApplications,
    siteAuthority,
    customDomains,
    roleState,
    siteMembers,
    auditEvents,
    auditMonitors,
    forumStructure,
    platformSettings,
    siteFilters,
    platformFilters,
    moderationReviews,
    slugRules,
    siteMetaTags,
    adminForm,
    accessPolicyForm,
    navigationForm,
    licenseForm,
    templateForm,
    ratingForm,
    siteIconsForm,
    forumNestingForm,
    discussionForm,
    analyticsForm,
    toolbarForm,
    membershipForm,
    themeForm,
    autonumberForm,
    layoutForm,
    domainForm,
    blockLookupForm
  ] = await Promise.all([
    translate(
      locales,
      adminTranslationKeys(
        {
          ...baseTranslateKeys,
          ...ADMIN_TRANSLATE_KEYS
        },
        section
      ),
      undefined,
      `admin-${section}`
    ),
    (loadsSite || loadsMembers) && sessionToken
      ? membershipApplicationList(siteId, { sessionToken, siteId })
      : Promise.resolve([]),
    adminContext && loadsDomains ? siteDomain(siteId, adminContext) : Promise.resolve(""),
    adminContext && loadsDomains
      ? customDomainList(siteId, adminContext)
      : Promise.resolve([]),
    loadRoleState(),
    adminContext && loadsMembers
      ? loadAuthorizedAdminData(() =>
          memberList(
            siteId,
            membersOffset,
            MEMBER_LIST_PAGE_SIZE,
            adminContext,
            null,
            membersSearch || null
          )
        )
      : Promise.resolve(null),
    adminContext && loadsAudit && auditQuery
      ? loadAuthorizedAdminData(() => auditLogList(auditQuery, adminContext))
      : Promise.resolve(null),
    adminContext && loadsAudit
      ? loadAuthorizedAdminData(() => auditMonitorList(siteId, adminContext))
      : Promise.resolve(null),
    adminContext && loadsForum
      ? loadAuthorizedAdminData(() => forumStructureGet(siteId, adminContext))
      : Promise.resolve(null),
    loadsPlatform && isPlatformStaff && adminContext
      ? platformSettingsGet(adminContext)
      : Promise.resolve(null),
    adminContext && loadsModeration
      ? loadAuthorizedAdminData(() =>
          filterList(siteId, undefined, undefined, undefined, 100, adminContext)
        )
      : Promise.resolve(null),
    adminContext && loadsModeration && isPlatformStaff
      ? loadAuthorizedAdminData(() =>
          filterList(null, undefined, undefined, undefined, 100, adminContext)
        )
      : Promise.resolve(null),
    loadReviewItems(),
    adminContext && loadsModeration
      ? loadAuthorizedAdminData(() => slugRuleList(siteId, adminContext))
      : Promise.resolve(null),
    loadsSite
      ? fetchSiteMetaTags(siteId, { sessionToken, siteId }).catch((): PageMetaTag[] => [
          {
            name: "viewport",
            content: "width=device-width, initial-scale=1.0",
            all_pages: true
          }
        ])
      : Promise.resolve([] as PageMetaTag[]),
    loadsSite
      ? superValidate(
          {
            name: parentData.site.name,
            slug: parentData.site.slug,
            tagline: parentData.site.tagline,
            description: parentData.site.description,
            defaultPage: parentData.site.default_page,
            welcomePage: parentData.site.welcome_page,
            locale: parentData.site.locale,
            expectedSettingsRevision: parentData.site.settings_revision,
            siteId: parentData.site.site_id
          },
          adminAdapter
        )
      : Promise.resolve(undefined as never),
    loadsSite || loadsForum
      ? superValidate(
          {
            siteId,
            expectedSettingsRevision: parentData.site.settings_revision,
            accessPolicy: parentData.site_settings.access_policy ?? "open"
          },
          accessPolicyAdapter
        )
      : Promise.resolve(undefined as never),
    loadsSite ? superValidate(navigationAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(licenseAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(templateAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(ratingAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(siteIconsAdapter) : Promise.resolve(undefined as never),
    loadsSite || loadsForum
      ? superValidate(forumNestingAdapter)
      : Promise.resolve(undefined as never),
    loadsSite || loadsForum
      ? superValidate(discussionAdapter)
      : Promise.resolve(undefined as never),
    loadsSite ? superValidate(analyticsAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(toolbarAdapter) : Promise.resolve(undefined as never),
    loadsSite || loadsMembers
      ? superValidate(
          {
            siteId,
            expectedSettingsRevision: parentData.site.settings_revision,
            applicationEnabled: parentData.site_settings.membership.application_enabled,
            passwordEnabled: parentData.site_settings.membership.password_enabled,
            password: ""
          },
          membershipAdapter
        )
      : Promise.resolve(undefined as never),
    loadsSite ? superValidate(themeAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(autonumberAdapter) : Promise.resolve(undefined as never),
    loadsSite ? superValidate(layoutAdapter) : Promise.resolve(undefined as never),
    loadsDomains
      ? superValidate({ siteId, domain: "", wwwRedirect: false }, domainAdapter)
      : Promise.resolve(undefined as never),
    loadsBlocks
      ? superValidate({ siteId, userId: 0 }, blockLookupAdapter)
      : Promise.resolve(undefined as never)
  ])

  const viewData = {
    view: response.type,
    adminSection: section,
    html: undefined,
    internationalization,
    adminForm,
    accessPolicyForm,
    navigationForm,
    licenseForm,
    templateForm,
    ratingForm,
    siteIconsForm,
    forumNestingForm,
    discussionForm,
    analyticsForm,
    toolbarForm,
    membershipForm,
    membershipApplications,
    themeForm,
    autonumberForm,
    layoutForm,
    domainForm,
    roleForm: roleState.roleForm,
    blockLookupForm,
    siteAuthority,
    customDomains,
    roles: roleState.roles,
    rolePermissions: roleState.rolePermissions,
    siteMembers,
    membersSearch,
    auditEvents,
    auditMonitors,
    auditQuery,
    categories: response.data.categories,
    pageTemplates: response.data.page_templates,
    forumStructure: forumStructure ?? [],
    isPlatformStaff,
    platformSettings,
    siteFilters,
    siteMetaTags,
    platformFilters,
    moderationReviews,
    slugRules
  }

  return projectAdminViewData(viewData, section) as typeof viewData
}
