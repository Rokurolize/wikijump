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
  membershipReviewSchema,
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

export async function loadAdminPage(
  request: Request,
  cookies: Cookies,
  preloadData: PreloadDataAsync
) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  const membersOffset = requestedMembersOffset(request)
  const membersSearch = requestedMembersSearch(request)
  const auditQuery = requestedAuditQuery(request, siteId)

  const parentData = await preloadData()
  const locales = parentData.locales

  const response = await adminView(siteId, locales, sessionToken)

  let translateKeys: TranslateKeys = {
    ...defaults.translateKeys,
    "footer-license-unless": {
      license: parentData.license_name,
      "license_url": parentData.license_url
    },
    "admin-unauthorized": {},
    "error-api.GENERIC": {}
  }

  const errorStatusByResponseType: Record<
    Awaited<ReturnType<typeof adminView>>["type"],
    number | null
  > = {
    site_found: null,
    admin_permissions: 401
  }
  const errorStatus = errorStatusByResponseType[response.type]

  if (errorStatus === null) {
    translateKeys = {
      ...translateKeys,

      "edit": {},
      "save": {},
      "cancel": {},

      "site-info.name": {},
      "site-info.slug": {},
      "site-info.tagline": {},
      "site-info.description": {},
      "site-info.default-page": {},
      "site-info.locale": {},
      "site-info.layout": {},
      "wiki-page-layout.default": {},
      "wiki-page-layout.wikidot": {},
      "wiki-page-layout.wikijump": {},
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
      "admin-settings-transfer": {},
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
  }

  const internationalization = await translate(locales, translateKeys)

  if (errorStatus !== null) {
    // The error body is serialized verbatim into this route's
    // __data.json response, so it carries only what the admin error
    // page renders. The admin forms below are built from site settings
    // and must never be part of an unauthorized response.
    error(errorStatus, {
      view: response.type,
      html: response.type === "admin_permissions" ? response.data.html : undefined,
      internationalization
    } as App.Error)
  }

  const adminForm = await superValidate(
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
    valibot(adminSchema)
  )
  const accessPolicyForm = await superValidate(
    {
      siteId,
      expectedSettingsRevision: parentData.site.settings_revision,
      accessPolicy: parentData.site_settings.access_policy ?? "open"
    },
    valibot(accessPolicySchema)
  )
  const navigationForm = await superValidate(request, valibot(navigationSchema))
  const licenseForm = await superValidate(request, valibot(licenseSchema))
  const templateForm = await superValidate(request, valibot(templateSchema))
  const ratingForm = await superValidate(request, valibot(ratingSchema))
  const siteIconsForm = await superValidate(request, valibot(siteIconsSchema))
  const forumNestingForm = await superValidate(request, valibot(forumNestingSchema))
  const discussionForm = await superValidate(request, valibot(discussionSchema))
  const analyticsForm = await superValidate(request, valibot(analyticsSchema))
  const toolbarForm = await superValidate(request, valibot(toolbarSchema))
  const membershipForm = await superValidate(
    {
      siteId,
      expectedSettingsRevision: parentData.site.settings_revision,
      applicationEnabled: parentData.site_settings.membership.application_enabled,
      passwordEnabled: parentData.site_settings.membership.password_enabled,
      password: ""
    },
    valibot(membershipSchema)
  )
  const membershipReviewForm = await superValidate(
    request,
    valibot(membershipReviewSchema)
  )
  const themeForm = await superValidate(request, valibot(themeSchema))
  const autonumberForm = await superValidate(request, valibot(autonumberSchema))
  const layoutForm = await superValidate(request, valibot(layoutSchema))
  const membershipApplications =
    response.type === "site_found" && sessionToken
      ? await membershipApplicationList(siteId, { sessionToken, siteId })
      : []

  const adminContext = sessionToken ? { sessionToken, siteId } : null
  const loadAuthorizedAdminData = async <T>(
    operation: () => Promise<T>
  ): Promise<T | null> => {
    if (!adminContext) return null
    try {
      return await operation()
    } catch (error) {
      if (isPermissionDeniedError(error) || isNotAuthenticatedError(error)) return null
      throw error
    }
  }
  const loadSiteMembers = async () => {
    if (!adminContext) return null
    return loadAuthorizedAdminData(() =>
      memberList(
        siteId,
        membersOffset,
        MEMBER_LIST_PAGE_SIZE,
        adminContext,
        null,
        membersSearch || null
      )
    )
  }
  const [
    siteAuthority,
    customDomains,
    roles,
    siteMembers,
    auditEvents,
    auditMonitors,
    forumStructure
  ] = adminContext
    ? await Promise.all([
        siteDomain(siteId, adminContext),
        customDomainList(siteId, adminContext),
        listSiteRoles(siteId, adminContext),
        loadSiteMembers(),
        loadAuthorizedAdminData(() => auditLogList(auditQuery, adminContext)),
        loadAuthorizedAdminData(() => auditMonitorList(siteId, adminContext)),
        loadAuthorizedAdminData(() => forumStructureGet(siteId, adminContext))
      ])
    : ["", [], [], null, null, null, null]
  const rolePermissions: DecoratedRolePermission[][] = adminContext
    ? await Promise.all(
        roles.map((role) =>
          getDecoratedRolePermissions(siteId, role.role_id, adminContext)
        )
      )
    : []

  const domainForm = await superValidate(
    { siteId, domain: "", wwwRedirect: false },
    valibot(domainSchema)
  )
  const roleForm = await superValidate(
    { siteId, name: "", description: "", parentRoleId: roles[0]?.role_id ?? 0 },
    valibot(roleSchema)
  )
  const blockLookupForm = await superValidate(
    { siteId, userId: 0 },
    valibot(blockLookupSchema)
  )

  const isPlatformStaff =
    response.type === "site_found" &&
    response.data.is_platform_staff &&
    Boolean(adminContext)
  const platformSettings =
    isPlatformStaff && adminContext ? await platformSettingsGet(adminContext) : null

  const loadFilters = async () => {
    if (!adminContext) return null
    try {
      return await filterList(siteId, undefined, undefined, undefined, 100, adminContext)
    } catch (error) {
      if (isPermissionDeniedError(error) || isNotAuthenticatedError(error)) return null
      throw error
    }
  }
  const loadPlatformFilters = async () => {
    if (!adminContext || !isPlatformStaff) return null
    try {
      return await filterList(null, undefined, undefined, undefined, 100, adminContext)
    } catch (error) {
      if (isPermissionDeniedError(error) || isNotAuthenticatedError(error)) return null
      throw error
    }
  }
  const loadReviewItems = async () => {
    if (!adminContext) return null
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
  const loadSlugRules = async () => {
    if (!adminContext) return null
    try {
      return await slugRuleList(siteId, adminContext)
    } catch (error) {
      if (isPermissionDeniedError(error) || isNotAuthenticatedError(error)) return null
      throw error
    }
  }
  const [siteFilters, platformFilters, moderationReviews, slugRules] = await Promise.all([
    loadFilters(),
    loadPlatformFilters(),
    loadReviewItems(),
    loadSlugRules()
  ])

  const viewData = {
    view: response.type,
    html: response.type === "admin_permissions" ? response.data.html : undefined,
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
    membershipReviewForm,
    membershipApplications,
    themeForm,
    autonumberForm,
    layoutForm,
    domainForm,
    roleForm,
    blockLookupForm,
    siteAuthority,
    customDomains,
    roles,
    rolePermissions,
    siteMembers,
    membersSearch,
    auditEvents,
    auditMonitors,
    auditQuery,
    categories: response.type === "site_found" ? response.data.categories : [],
    pageTemplates: response.type === "site_found" ? response.data.page_templates : [],
    forumStructure: forumStructure ?? [],
    isPlatformStaff,
    platformSettings,
    siteFilters,
    siteMetaTags:
      response.type === "site_found"
        ? await fetchSiteMetaTags(siteId, { sessionToken, siteId }).catch(
            (): PageMetaTag[] => [
              {
                name: "viewport",
                content: "width=device-width, initial-scale=1.0",
                all_pages: true
              }
            ]
          )
        : ([] as PageMetaTag[]),
    platformFilters,
    moderationReviews,
    slugRules
  }

  return { ...parentData, ...viewData }
}
