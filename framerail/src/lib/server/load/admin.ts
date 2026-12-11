import defaults from "$lib/defaults"
import { discussionUpdateValue } from "$lib/admin-forum.js"
import { licenseUpdateValue } from "$lib/admin/admin-license"
import { navigationUpdateValues } from "$lib/admin/admin-navigation"
import { isWikidotSiteLanguage } from "$lib/admin/wikidot-site-languages"
import { isGoogleAnalyticsProfile } from "$lib/site-settings.js"

import { authGetSession } from "$lib/server/auth/get-session"
import {
  isNotAuthenticatedError,
  isPermissionDeniedError
} from "$lib/server/deepwell/public-error"
import {
  siteBanGet,
  siteBanRemove,
  siteBanSet,
  siteBanSetBatch,
  userDisplayName
} from "$lib/server/deepwell/blocks"
import {
  customDomainCreate,
  customDomainList,
  customDomainRemove,
  siteDomain
} from "$lib/server/deepwell/domain"
import {
  siteMetaTagDelete,
  siteMetaTags as fetchSiteMetaTags,
  siteMetaTagSet,
  type PageMetaTag
} from "$lib/server/deepwell/page"
import {
  getDecoratedRolePermissions,
  listSiteRoles,
  roleCreate,
  roleDelete,
  roleUpdateInfo,
  roleUpdatePermissions,
  userRoleGrant,
  userRoleRevoke,
  type DecoratedRolePermission,
  type RoleModel,
  type RolePermission
} from "$lib/server/deepwell/role"
import {
  categoryLicenseUpdate,
  categoryNavigationUpdate,
  siteAccessPolicyUpdate,
  categoryDiscussionUpdate,
  categoryAutonumberUpdate,
  categoryRatingUpdate,
  categoryTemplateUpdate,
  categoryThemeUpdate,
  siteAnalyticsUpdate,
  siteBanSearchUpdate,
  siteForumEnabledUpdate,
  siteMailtoEnabledUpdate,
  sitePageTagsSettingsUpdate,
  siteForumSignaturesEnabledUpdate,
  siteBlockCrossSiteIncludesUpdate,
  siteForumNestingUpdate,
  siteIconsUpdate,
  siteMembershipUpdate,
  siteToolbarsUpdate,
  siteUpdate
} from "$lib/server/deepwell/admin"
import {
  auditLogList,
  auditMonitorCreate,
  auditMonitorDelete,
  auditMonitorList,
  type AuditLogQuery
} from "$lib/server/deepwell/audit"
import {
  memberList,
  memberPromote,
  memberRemove,
  memberRemoveAndBan,
  membershipApplicationList,
  membershipApplicationReview
} from "$lib/server/deepwell/membership"
import { validateMemberRemoveAndBanInput } from "$lib/admin/member-management"
import {
  filterCreate,
  filterDelete,
  filterList,
  filterRestore,
  filterUpdate,
  filterValues,
  type FilterType
} from "$lib/server/deepwell/filter"
import {
  slugRuleCreate,
  slugRuleDelete,
  slugRuleList,
  type SlugRuleKind
} from "$lib/server/deepwell/slug-rule"
import {
  forumStructureGet,
  forumCategoryLockCreate,
  forumCategoryLockRemove,
  forumGroupLockCreate,
  forumGroupLockRemove
} from "$lib/server/deepwell/forum"
import {
  moderationReviewGet,
  moderationReviewList,
  moderationReviewResolve
} from "$lib/server/deepwell/moderation"
import {
  platformSettingsGet,
  platformSettingUpdate,
  registrationPasscodeIssue,
  registrationPasscodeRevoke
} from "$lib/server/deepwell/platform-settings"
import { translate } from "$lib/server/deepwell/translate"
import {
  failForActionError,
  PageActionContextMismatchError,
  requireActionSession
} from "$lib/server/load/action-error"
import { adminView, type PreloadDataAsync } from "$lib/server/deepwell/views"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { Layout } from "$lib/types"
import { error } from "@sveltejs/kit"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"
import {
  boolean,
  custom,
  literal,
  integer,
  maxValue,
  minValue,
  nullable,
  number,
  object,
  optional,
  pipe,
  string,
  maxLength,
  regex,
  enum as vEnum
} from "valibot"

import type { ThemeSetting, TranslateKeys } from "$lib/types"
import type { Cookies, RequestEvent } from "@sveltejs/kit"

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

export async function accessPolicyAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(accessPolicySchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit access policy"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteAccessPolicyUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.accessPolicy,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function domainCreateAction({ request, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(domainSchema))
  if (!form.valid) return fail(400, { form })

  if (form.data.domain.trim().length === 0) {
    return fail(400, { form, message: "A domain name is required." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit custom domains"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    requireActionSession(await authGetSession(sessionToken))
    await customDomainCreate(
      siteId,
      form.data.domain.trim().toLowerCase(),
      form.data.wwwRedirect,
      { sessionToken, siteId }
    )
    return { form, res: true }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function domainRemoveAction({ request, cookies }: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    domain: submittedText(data, "domain")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit custom domains"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const context = { sessionToken, siteId }
    const domains = await customDomainList(siteId, context)
    if (!domains.some((entry) => entry.domain === form.domain)) {
      throw new PageActionContextMismatchError("Permission denied.")
    }
    await customDomainRemove(form.domain, context)
    return { ...form, res: true }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function roleCreateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(roleSchema))
  if (!form.valid) return fail(400, { form })
  if (form.data.name.trim().length === 0 || form.data.parentRoleId <= 0) {
    return fail(400, { form, message: "A name and parent role are required." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to manage roles"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    await requireSiteRole(siteId, form.data.parentRoleId, context)
    const res = await roleCreate(
      {
        siteId,
        name: form.data.name.trim(),
        description: form.data.description.trim(),
        parentRoleId: form.data.parentRoleId,
        creatingUserId: session.user_id,
        ipAddress: getClientAddress()
      },
      context
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function roleDeleteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    roleId: submittedInteger(data, "roleId"),
    reparentChildren: data.get("reparentChildren") === "true"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage roles"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    const role = await requireSiteRole(siteId, form.roleId, context)
    if (role.is_virtual) {
      throw new PageActionContextMismatchError("Permission denied.")
    }
    const res = await roleDelete(
      {
        siteId,
        roleId: form.roleId,
        deletingUserId: session.user_id,
        reparentChildren: form.reparentChildren,
        ipAddress: getClientAddress()
      },
      context
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function pageTagsSettingsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const rawHelpCopy = data.get("pageTagsHelpCopy")
  const trimmedHelpCopy =
    typeof rawHelpCopy === "string" && rawHelpCopy.trim().length > 0
      ? rawHelpCopy.trim()
      : null
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    allowAdHocTags: data.get("allowAdHocTags") === "on",
    pageTagsHelpCopy: trimmedHelpCopy
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's tag settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid page tag settings." })
    }
    const res = await sitePageTagsSettingsUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.allowAdHocTags,
      form.pageTagsHelpCopy,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function roleUpdateInfoAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    roleId: submittedInteger(data, "roleId"),
    expectedRoleRevision: submittedRevision(data, "expectedRoleRevision"),
    name: submittedText(data, "name"),
    description: submittedText(data, "description")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage roles"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    const role = await requireSiteRole(siteId, form.roleId, context)
    if (role.is_virtual) {
      throw new PageActionContextMismatchError("Permission denied.")
    }
    if (
      form.expectedRoleRevision < 0 ||
      form.name.length === 0 ||
      form.name.length > 100 ||
      form.description.length > 500
    ) {
      return fail(400, { ...form, message: "Invalid role details." })
    }
    const res = await roleUpdateInfo(
      {
        siteId,
        roleId: form.roleId,
        expectedRoleRevision: form.expectedRoleRevision,
        name: form.name,
        description: form.description,
        updatingUserId: session.user_id,
        ipAddress: getClientAddress()
      },
      context
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function rolePermissionsUpdateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const cascadeRaw = data.get("cascadeRemovals")
  const form = {
    siteId: submittedInteger(data, "siteId"),
    roleId: submittedInteger(data, "roleId"),
    expectedRoleRevision: submittedRevision(data, "expectedRoleRevision"),
    permissions: data.get("permissions"),
    cascadeRemovals:
      cascadeRaw === null ? true : cascadeRaw === "true" || cascadeRaw === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "user does not have permission to manage roles" })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    await requireSiteRole(siteId, form.roleId, context)
    if (form.expectedRoleRevision < 0) {
      return fail(400, {
        siteId,
        roleId: form.roleId,
        message: "Missing role revision."
      })
    }
    let permissions: RolePermission[]
    try {
      permissions = parseRolePermissions(form.permissions)
    } catch {
      return fail(400, { siteId, roleId: form.roleId, message: "Invalid permissions." })
    }
    await roleUpdatePermissions(
      {
        siteId,
        roleId: form.roleId,
        expectedRoleRevision: form.expectedRoleRevision,
        permissions,
        cascadeRemovals: form.cascadeRemovals,
        updatingUserId: session.user_id,
        ipAddress: getClientAddress()
      },
      context
    )
    return { siteId, roleId: form.roleId, res: true }
  } catch (error) {
    return failForActionError(error, { siteId: form.siteId, roleId: form.roleId })
  }
}

export async function blockLookupAction({ request, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(blockLookupSchema))
  if (!form.valid) return fail(400, { form })
  if (form.data.userId <= 0) {
    return fail(400, { form, message: "A user ID is required." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to view site blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const context = { sessionToken, siteId }
    const [user, ban] = await Promise.all([
      userDisplayName(form.data.userId, context),
      siteBanGet(siteId, form.data.userId, context)
    ])
    return { form, user, ban }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function banSearchSettingsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    banSearchEnabled: data.get("banSearchEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid ban search settings." })
    }
    const res = await siteBanSearchUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.banSearchEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function crossSiteIncludesSettingsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    blockCrossSiteIncludes: data.get("blockCrossSiteIncludes") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage site settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid cross-site include settings." })
    }
    const res = await siteBlockCrossSiteIncludesUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.blockCrossSiteIncludes,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function blockSetAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    userId: submittedInteger(data, "userId"),
    reason: submittedText(data, "reason"),
    privateReason: submittedText(data, "privateReason"),
    bannedUntil: submittedText(data, "bannedUntil")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (
      form.userId <= 0 ||
      form.reason.length === 0 ||
      form.reason.length > 200 ||
      form.privateReason.length > 200
    ) {
      return fail(400, { ...form, message: "Invalid block details." })
    }
    if (form.bannedUntil !== "" && !/^\d{4}-\d{2}-\d{2}$/.test(form.bannedUntil)) {
      return fail(400, { ...form, message: "Invalid expiration date." })
    }
    await siteBanSet(
      {
        siteId,
        userId: form.userId,
        publicReason: form.reason,
        privateReason: form.privateReason,
        bannedUntil: form.bannedUntil === "" ? null : form.bannedUntil,
        createdBy: session.user_id,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res: true }
  } catch (error) {
    return failForActionError(error, form)
  }
}

const SITE_BAN_BATCH_MAX_TARGETS = 100

function parseBatchUserIds(value: string): number[] | null {
  const tokens = value.split(/[\s,]+/u).filter((token) => token.length > 0)
  if (tokens.length === 0 || tokens.length > SITE_BAN_BATCH_MAX_TARGETS) return null
  const userIds: number[] = []
  const seen = new Set<number>()
  for (const token of tokens) {
    if (!/^-?\d+$/u.test(token)) return null
    const userId = Number(token)
    if (!Number.isSafeInteger(userId) || seen.has(userId)) return null
    seen.add(userId)
    userIds.push(userId)
  }
  return userIds
}

export async function blockBatchAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    userIdsText: submittedText(data, "userIdsText"),
    reason: submittedText(data, "reason"),
    privateReason: submittedText(data, "privateReason"),
    bannedUntil: submittedText(data, "bannedUntil")
  }
  const batchForm = () => ({
    blockBatch: { ...form, results: null }
  })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...batchForm(),
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const userIds = parseBatchUserIds(form.userIdsText)
    if (
      userIds === null ||
      form.reason.length === 0 ||
      form.reason.length > 200 ||
      form.privateReason.length > 200
    ) {
      return fail(400, {
        ...batchForm(),
        message: "Enter 1 to 100 unique numeric user IDs and a block reason."
      })
    }
    if (form.bannedUntil !== "" && !/^\d{4}-\d{2}-\d{2}$/.test(form.bannedUntil)) {
      return fail(400, { ...batchForm(), message: "Invalid expiration date." })
    }
    const res = await siteBanSetBatch(
      {
        siteId,
        userIds,
        publicReason: form.reason,
        privateReason: form.privateReason,
        bannedUntil: form.bannedUntil === "" ? null : form.bannedUntil,
        createdBy: session.user_id,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return {
      blockBatch: {
        ...form,
        siteId,
        results: res.results
      },
      res: true
    }
  } catch (error) {
    return failForActionError(error, batchForm())
  }
}

export async function blockRemoveAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    userId: submittedInteger(data, "userId"),
    reason: submittedText(data, "reason")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage blocks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.userId <= 0 || form.reason.length === 0 || form.reason.length > 200) {
      return fail(400, { ...form, message: "Invalid block details." })
    }
    const res = await siteBanRemove(
      {
        siteId,
        userId: form.userId,
        reason: form.reason,
        removedBy: session.user_id,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumEnabledAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    forumEnabled: data.get("forumEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's forum settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid forum availability settings." })
    }
    const res = await siteForumEnabledUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.forumEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function mailtoEnabledAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    mailtoEnabled: data.get("mailtoEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid email link settings." })
    }
    const res = await siteMailtoEnabledUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.mailtoEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumSignaturesEnabledAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    forumSignaturesEnabled: data.get("forumSignaturesEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's forum settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid forum signature settings." })
    }
    const res = await siteForumSignaturesEnabledUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.forumSignaturesEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumCategoryLockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumCategoryId: submittedInteger(data, "forumCategoryId"),
    reason: submittedText(data, "reason"),
    lockType: submittedText(data, "lockType") || "permission-only"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumCategoryId <= 0) {
      return fail(400, { ...form, message: "Invalid forum category." })
    }
    const res = await forumCategoryLockCreate(
      {
        siteId,
        forumCategoryId: form.forumCategoryId,
        reason: form.reason,
        lockType: form.lockType,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumCategoryUnlockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumCategoryId: submittedInteger(data, "forumCategoryId")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumCategoryId <= 0) {
      return fail(400, { ...form, message: "Invalid forum category." })
    }
    const res = await forumCategoryLockRemove(
      {
        siteId,
        forumCategoryId: form.forumCategoryId,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumGroupLockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumGroupId: submittedInteger(data, "forumGroupId"),
    reason: submittedText(data, "reason"),
    lockType: submittedText(data, "lockType") || "permission-only"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumGroupId <= 0) {
      return fail(400, { ...form, message: "Invalid forum group." })
    }
    const res = await forumGroupLockCreate(
      {
        siteId,
        forumGroupId: form.forumGroupId,
        reason: form.reason,
        lockType: form.lockType,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function forumGroupUnlockAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    forumGroupId: submittedInteger(data, "forumGroupId")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage forum locks"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    if (form.forumGroupId <= 0) {
      return fail(400, { ...form, message: "Invalid forum group." })
    }
    const res = await forumGroupLockRemove(
      {
        siteId,
        forumGroupId: form.forumGroupId,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

function submittedText(data: FormData, name: string): string {
  const value = data.get(name)
  return typeof value === "string" ? value.trim() : ""
}

function submittedInteger(data: FormData, name: string): number {
  const value = Number(data.get(name))
  return Number.isSafeInteger(value) ? value : -1
}

function submittedUserId(data: FormData): number {
  const value = Number(data.get("userId"))
  return Number.isSafeInteger(value) && value > 0 ? value : 0
}

function submittedIntegerList(data: FormData, name: string): number[] {
  return [
    ...new Set(
      data
        .getAll(name)
        .map((value) => Number(value))
        .filter((value) => Number.isSafeInteger(value) && value > 0)
    )
  ]
}

const MEMBER_LIST_PAGE_SIZE = 25

function requestedMembersOffset(request: Request): number {
  const raw = new URL(request.url).searchParams.get("membersOffset")
  if (raw === null) return 0
  const offset = Number(raw)
  return Number.isSafeInteger(offset) && offset > 0 ? offset : 0
}

function requestedMembersSearch(request: Request): string {
  return new URL(request.url).searchParams.get("membersSearch")?.trim() ?? ""
}

function requestedAuditQuery(request: Request, siteId: number): AuditLogQuery {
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

function submittedRevision(data: FormData, name: string): number {
  const value = data.get(name)
  if (typeof value !== "string" || value.trim() === "") return -1
  const revision = Number(value)
  return Number.isSafeInteger(revision) ? revision : -1
}

async function requireSiteRole(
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

function parseRolePermissions(value: FormDataEntryValue | null): RolePermission[] {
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

export async function siteIconsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(siteIconsSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's icons"
    })
  }

  try {
    const res = await siteIconsUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      {
        faviconSource: emptyToNull(form.data.faviconSource),
        iosIconSource: emptyToNull(form.data.iosIconSource),
        windowsTileSource: emptyToNull(form.data.windowsTileSource)
      },
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}

function emptyToNull(value: string): string | null {
  const trimmed = value.trim()
  return trimmed.length > 0 ? trimmed : null
}

export async function forumNestingAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(forumNestingSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's forum settings"
    })
  }

  try {
    const res = await siteForumNestingUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.maxNestLevel,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}

export async function discussionAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(discussionSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's discussion settings"
    })
  }

  try {
    const res = await categoryDiscussionUpdate(
      siteId,
      form.data.categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      discussionUpdateValue(form.data),
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}

export async function templateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(templateSchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's page templates"
    })
  }

  const { siteId, categoryId, templatePageId } = form.data
  try {
    const trustedSiteId = loadTrustedAdminSiteId(request, siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryTemplateUpdate(
      {
        siteId: trustedSiteId,
        categoryId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        templatePageId
      },
      { sessionToken, siteId: trustedSiteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function licenseAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(licenseSchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's license"
    })
  }

  const { siteId, categoryId } = form.data
  const { license, licenseOther } = licenseUpdateValue(form.data)
  try {
    const trustedSiteId = loadTrustedAdminSiteId(request, siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryLicenseUpdate(
      {
        siteId: trustedSiteId,
        categoryId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        license,
        licenseOther
      },
      { sessionToken, siteId: trustedSiteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function ratingAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(ratingSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's rating settings"
    })
  }

  const { categoryId, inherit, enabled, permission, visibility, ratingType } = form.data
  try {
    const res = await categoryRatingUpdate(
      siteId,
      categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      inherit ? null : enabled,
      inherit ? null : permission,
      inherit ? null : visibility,
      inherit ? null : ratingType,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}

export async function navigationAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(navigationSchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's navigation"
    })
  }

  const { siteId, categoryId } = form.data
  const { topBarPage, sideBarPage } = navigationUpdateValues(form.data)
  try {
    const trustedSiteId = loadTrustedAdminSiteId(request, siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryNavigationUpdate(
      {
        siteId: trustedSiteId,
        categoryId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        topBarPage,
        sideBarPage
      },
      { sessionToken, siteId: trustedSiteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function analyticsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(analyticsSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit analytics" })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteAnalyticsUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.enabled,
      form.data.profile,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function toolbarAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(toolbarSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit toolbars" })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteToolbarsUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.top,
      form.data.bottom,
      form.data.promote,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function memberRolesAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: submittedUserId(data),
    roleIds: submittedIntegerList(data, "roleIds")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage members"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    if (form.userId === 0) {
      return fail(400, { ...form, message: "Invalid member." })
    }
    const [roles, roster] = await Promise.all([
      listSiteRoles(siteId, context),
      memberList(siteId, 0, 1, context, form.userId)
    ])
    const member = roster.members.find((entry) => entry.user_id === form.userId)
    if (!member) {
      return fail(400, { ...form, message: "Membership not found." })
    }
    const assignableRoles = roles.filter((role) => !role.is_virtual)
    const assignableRoleIds = new Set(assignableRoles.map((role) => role.role_id))
    if (form.roleIds.some((roleId) => !assignableRoleIds.has(roleId))) {
      throw new PageActionContextMismatchError("Permission denied.")
    }

    const desiredRoleIds = new Set(form.roleIds)
    const currentRoleIds = new Set(member.roles.map((role) => role.role_id))
    for (const role of assignableRoles) {
      const desired = desiredRoleIds.has(role.role_id)
      const current = currentRoleIds.has(role.role_id)
      if (desired && !current) {
        await userRoleGrant(
          {
            siteId,
            userId: form.userId,
            roleId: role.role_id,
            assigningUserId: session.user_id,
            ipAddress: getClientAddress()
          },
          context
        )
      } else if (!desired && current) {
        await userRoleRevoke(
          {
            siteId,
            userId: form.userId,
            roleId: role.role_id,
            revokingUserId: session.user_id,
            ipAddress: getClientAddress()
          },
          context
        )
      }
    }
    return { ...form, res: true }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function memberRemoveAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: submittedUserId(data),
    reason: submittedText(data, "reason")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage members"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.userId === 0 || form.reason.length === 0 || form.reason.length > 200) {
      return fail(400, { ...form, message: "Invalid member removal details." })
    }
    const res = await memberRemove(
      {
        siteId,
        userId: form.userId,
        removedBy: session.user_id,
        reason: form.reason,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function memberRemoveAndBanAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: submittedUserId(data),
    publicReason: submittedText(data, "publicReason"),
    privateReason: submittedText(data, "privateReason")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to ban members"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const validationError = validateMemberRemoveAndBanInput({
      userId: form.userId,
      publicReason: form.publicReason,
      privateReason: form.privateReason
    })
    if (validationError !== null) {
      return fail(400, { ...form, message: validationError })
    }
    const res = await memberRemoveAndBan(
      {
        siteId,
        userId: form.userId,
        createdBy: session.user_id,
        publicReason: form.publicReason.trim(),
        privateReason: form.privateReason.trim(),
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function membershipAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(membershipSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit membership"
    })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteMembershipUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.applicationEnabled,
      form.data.passwordEnabled,
      form.data.password.trim() === "" ? null : form.data.password,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function memberPromoteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const userIdRaw = submittedUserId(data)
  const memberQuery = String(data.get("memberQuery") ?? "").trim()
  const roleName = String(data.get("roleName") ?? "").trim()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: userIdRaw,
    memberQuery,
    roleName
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage members"
    })
  }
  if (userIdRaw === 0 && memberQuery.length === 0) {
    return fail(400, {
      ...form,
      message: "Enter a member username, slug, or user ID to promote."
    })
  }
  if (roleName.length === 0) {
    return fail(400, { ...form, message: "Select a role to grant." })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    const result = await memberPromote(
      {
        siteId,
        userId: userIdRaw > 0 ? userIdRaw : undefined,
        memberQuery: memberQuery.length > 0 ? memberQuery : undefined,
        roleName,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    const targetLabel = result.user_name ?? `user #${result.user_id}`
    return {
      memberManagement: true,
      message: result.already_held
        ? `${targetLabel} already has the ${result.role_name} role.`
        : `Granted ${result.role_name} to ${targetLabel}.`
    }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function membershipReviewAction({
  request,
  cookies,
  getClientAddress
}: RequestEvent) {
  const form = await superValidate(request, valibot(membershipReviewSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to review membership applications"
    })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    requireActionSession(await authGetSession(sessionToken))
    const res = await membershipApplicationReview(
      siteId,
      form.data.userId,
      form.data.decision,
      form.data.reply,
      getClientAddress(),
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function themeAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(themeSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit themes" })
  }
  const theme: ThemeSetting =
    form.data.themeType === "built_in"
      ? { type: "built_in", id: form.data.builtinId }
      : form.data.themeType === "external"
        ? { type: "external", url: form.data.externalUrl }
        : form.data.themeType === "custom"
          ? { type: "custom", css: form.data.customCss }
          : { type: "inherit" }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryThemeUpdate(
      siteId,
      form.data.categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      theme,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function autonumberAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(autonumberSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit autonumbering"
    })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryAutonumberUpdate(
      siteId,
      form.data.categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.enabled,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function layoutAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(layoutSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit layout" })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteUpdate(
      {
        siteId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        name: undefined,
        slug: undefined,
        tagline: undefined,
        description: undefined,
        defaultPage: undefined,
        welcomePage: undefined,
        locale: undefined,
        layout: form.data.layout
      },
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function adminAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(adminSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const ipAddress = getClientAddress()

  try {
    if (form.data.action === "edit") {
      if (!sessionToken) {
        return fail(401, {
          form,
          message: "user does not have permission to edit this site"
        })
      }
      const session = requireActionSession(await authGetSession(sessionToken))

      const {
        name,
        slug,
        tagline,
        description,
        defaultPage,
        welcomePage,
        locale,
        siteId,
        expectedSettingsRevision
      } = form.data
      const trustedSiteId = loadTrustedAdminSiteId(request, siteId)

      const res = await siteUpdate(
        {
          siteId: trustedSiteId,
          expectedSettingsRevision,
          userId: session.user_id,
          userIpAddr: ipAddress,
          name,
          slug,
          tagline,
          description,
          defaultPage,
          welcomePage,
          locale,
          layout: undefined
        },
        { sessionToken, siteId: trustedSiteId }
      )

      return { form, res }
    }

    return { form, res: null }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

function loadTrustedAdminSiteId(request: Request, submittedSiteId: number): number {
  const { siteId } = loadSiteInfo(request.headers)
  if (submittedSiteId !== siteId) {
    throw new PageActionContextMismatchError("Permission denied.")
  }
  return siteId
}

const adminSchema = object({
  name: string(),
  slug: string(),
  tagline: string(),
  description: string(),
  defaultPage: string(),
  welcomePage: string(),
  locale: pipe(string(), custom(isWikidotSiteLanguage, "Unsupported site language")),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  siteId: number(),
  action: optional(nullable(literal("edit")))
})

const accessPolicySchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  accessPolicy: vEnum({
    OPEN: "open",
    CLOSED: "closed",
    PRIVATE: "private"
  })
})

const layoutSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  layout: nullable(vEnum(Layout))
})

const analyticsSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  enabled: boolean(),
  profile: pipe(
    string(),
    custom(
      (value) => value === "" || isGoogleAnalyticsProfile(value),
      "Wrong analytics key"
    )
  )
})

const toolbarSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  top: boolean(),
  bottom: boolean(),
  promote: boolean()
})

const membershipSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  applicationEnabled: boolean(),
  passwordEnabled: boolean(),
  password: pipe(string(), maxLength(50))
})

const membershipReviewSchema = object({
  siteId: number(),
  userId: number(),
  decision: vEnum({ ACCEPT: "accept", DECLINE: "decline" }),
  reply: pipe(string(), maxLength(200))
})

const themeSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  themeType: vEnum({
    INHERIT: "inherit",
    BUILT_IN: "built_in",
    EXTERNAL: "external",
    CUSTOM: "custom"
  }),
  builtinId: pipe(number(), integer(), minValue(1)),
  externalUrl: string(),
  customCss: pipe(string(), maxLength(65_535))
})

const autonumberSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  enabled: boolean()
})

const navigationSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  inherit: boolean(),
  topBarPage: string(),
  sideBarPage: string()
})

const licenseSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  inherit: boolean(),
  license: string(),
  licenseOther: pipe(string(), maxLength(300))
})

const templateSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  templatePageId: nullable(number())
})

const ratingSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  inherit: boolean(),
  enabled: boolean(),
  permission: vEnum({ REGISTERED: "registered", MEMBERS: "members" }),
  visibility: vEnum({ VISIBLE: "visible", ANONYMOUS: "anonymous" }),
  ratingType: vEnum({ PLUS: "plus", PLUS_MINUS: "plus_minus", STARS: "stars" })
})

const siteIconsSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  faviconSource: optional(string(), ""),
  iosIconSource: optional(string(), ""),
  windowsTileSource: optional(string(), "")
})

const forumNestingSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  maxNestLevel: pipe(number(), integer(), minValue(0), maxValue(10))
})

const discussionSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  state: vEnum({ DEFAULT: "default", ENABLE: "enable", DISABLE: "disable" })
})

const domainSchema = object({
  siteId: number(),
  domain: pipe(string(), maxLength(253), regex(/^[A-Za-z0-9.-]*$/)),
  wwwRedirect: boolean()
})

const roleSchema = object({
  siteId: number(),
  name: pipe(string(), maxLength(100)),
  description: pipe(string(), maxLength(500)),
  parentRoleId: number()
})

const blockLookupSchema = object({
  siteId: number(),
  userId: number()
})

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

function filterActionContext(request: Request, cookies: Cookies) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return null
  return { sessionToken, siteId }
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

function slugRuleActionContext(request: Request, cookies: Cookies) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return null
  return { sessionToken, siteId }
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

export async function platformSettingUpdateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "platform staff session required" })
  }

  const formData = await request.formData()
  const mode = String(formData.get("allowRegistrationMode") ?? "default")
  const allowRegistration = mode === "open" ? true : mode === "closed" ? false : null

  const challengeMode = String(
    formData.get("registrationChallengeRequiredMode") ?? "default"
  )
  const registrationChallengeRequired =
    challengeMode === "required" ? true : challengeMode === "disabled" ? false : null

  const dbImportMode = formData.get("allowWikidotDbImportMode")
  const allowWikidotDbImport =
    dbImportMode === null
      ? undefined
      : String(dbImportMode) === "allowed"
        ? true
        : String(dbImportMode) === "denied"
          ? false
          : null

  const liveImportMode = formData.get("allowWikidotLiveImportMode")
  const allowWikidotLiveImport =
    liveImportMode === null
      ? undefined
      : String(liveImportMode) === "allowed"
        ? true
        : String(liveImportMode) === "denied"
          ? false
          : null

  const rawCutoff = formData.get("wikidotLiveImportCutoff")
  const wikidotLiveImportCutoff =
    rawCutoff === null
      ? undefined
      : String(rawCutoff).trim() === ""
        ? null
        : String(rawCutoff).trim()

  try {
    const settings = await platformSettingUpdate(
      {
        allowRegistration,
        registrationChallengeRequired,
        allowWikidotDbImport,
        allowWikidotLiveImport,
        wikidotLiveImportCutoff,
        ipAddress: getClientAddress()
      },
      {
        sessionToken,
        siteId
      }
    )
    return { settings }
  } catch (err) {
    return failForActionError(err, {})
  }
}

export async function registrationPasscodeIssueAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "platform staff session required" })
  }

  const formData = await request.formData()
  const label = String(formData.get("label") ?? "").trim() || undefined
  const expiresRaw = Number(formData.get("expiresInSeconds") ?? 86400)
  const expiresInSeconds =
    Number.isFinite(expiresRaw) && expiresRaw > 0 ? Math.trunc(expiresRaw) : 86400
  const maxUsesStr = String(formData.get("maxUses") ?? "").trim()
  const maxUses = maxUsesStr ? Math.trunc(Number(maxUsesStr)) : null
  const passcode = String(formData.get("passcode") ?? "").trim() || undefined

  try {
    const issuedPasscode = await registrationPasscodeIssue(
      {
        label,
        expiresInSeconds,
        maxUses,
        passcode,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { issuedPasscode }
  } catch (err) {
    return failForActionError(err, {})
  }
}

export async function registrationPasscodeRevokeAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "platform staff session required" })
  }

  const formData = await request.formData()
  const passcodeId = Math.trunc(Number(formData.get("passcodeId")))
  if (!Number.isFinite(passcodeId) || passcodeId <= 0) {
    return fail(400, { message: "invalid passcodeId" })
  }

  try {
    await registrationPasscodeRevoke(passcodeId, getClientAddress(), {
      sessionToken,
      siteId
    })
    return { revokedPasscodeId: passcodeId }
  } catch (err) {
    return failForActionError(err, {})
  }
}

export async function auditMonitorCreateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "site administrator session required" })
  }

  const formData = await request.formData()
  const form = {
    siteId: submittedInteger(formData, "siteId"),
    name: submittedText(formData, "name"),
    eventType: submittedText(formData, "eventType"),
    eventTypePrefix: submittedText(formData, "eventTypePrefix")
  }
  if (!form.name) {
    return fail(400, { ...form, message: "monitor name is required" })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const query: AuditLogQuery = {
      scope: "site",
      "site_id": siteId,
      ...(form.eventType ? { "event_type": form.eventType } : {}),
      ...(form.eventTypePrefix ? { "event_type_prefix": form.eventTypePrefix } : {}),
      limit: 25
    }
    const monitor = await auditMonitorCreate(
      { name: form.name, query, ipAddress: getClientAddress() },
      { sessionToken, siteId }
    )
    return { ...form, monitor }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function auditMonitorDeleteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "site administrator session required" })
  }

  const formData = await request.formData()
  const form = {
    siteId: submittedInteger(formData, "siteId"),
    monitorId: submittedInteger(formData, "monitorId")
  }
  if (form.monitorId <= 0) {
    return fail(400, { ...form, message: "invalid monitorId" })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    await auditMonitorDelete(form.monitorId, getClientAddress(), {
      sessionToken,
      siteId
    })
    return { ...form, deletedMonitorId: form.monitorId }
  } catch (error) {
    return failForActionError(error, form)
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
  const reviewItemId = Number(formData.get("reviewItemId"))
  const outcome = String(formData.get("outcome") ?? "")
  const noteText = String(formData.get("resolutionNote") ?? "").trim()
  if (
    !Number.isInteger(reviewItemId) ||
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

export async function siteMetaTagSetAction({ request, cookies }: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context?.siteId) {
    return fail(401, { message: "admin session required" })
  }
  const formData = await request.formData()
  const name = String(formData.get("name") ?? "").trim()
  const content = String(formData.get("content") ?? "").trim()
  if (!name || !content) {
    return fail(400, { message: "meta tag name and content are required" })
  }
  try {
    await siteMetaTagSet(context.siteId, name, content, context)
    return { metaTagUpdated: true }
  } catch (err) {
    return failForActionError(err, { metaTagUpdated: false })
  }
}

export async function siteMetaTagDeleteAction({ request, cookies }: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context?.siteId) {
    return fail(401, { message: "admin session required" })
  }
  const formData = await request.formData()
  const name = String(formData.get("name") ?? "").trim()
  if (!name) {
    return fail(400, { message: "meta tag name is required" })
  }
  try {
    await siteMetaTagDelete(context.siteId, name, context)
    return { metaTagDeleted: true }
  } catch (err) {
    return failForActionError(err, { metaTagDeleted: false })
  }
}
