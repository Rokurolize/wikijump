export interface BuildPublicPreloadDataOptions {
  includeAdminFields?: boolean
}

const PUBLIC_SITE_KEYS = [
  "site_id",
  "from_wikidot",
  "slug",
  "name",
  "tagline",
  "description",
  "locale",
  "default_page",
  "top_bar_page",
  "side_bar_page",
  "layout",
  "license",
  "favicon_source",
  "ios_icon_source",
  "windows_tile_source",
  "page_tags_help_copy"
] as const

const ADMIN_SITE_KEYS = [
  "settings_revision",
  "welcome_page",
  "google_analytics_enabled",
  "google_analytics_profile",
  "show_top_toolbar",
  "show_bottom_toolbar",
  "promote_on_other_sites",
  "forum_max_nest_level",
  "allow_ad_hoc_tags"
] as const

const ADMIN_SITE_SETTINGS_KEYS = [
  "access_policy",
  "ban_search_enabled",
  "forum_enabled",
  "mailto_enabled",
  "forum_signatures_enabled",
  "block_cross_site_includes"
] as const

const MEMBERSHIP_KEYS = [
  "application_enabled",
  "password_enabled",
  "password_configured"
] as const

const PROMOTED_SITE_KEYS = ["slug", "name", "description"] as const

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value)

const pickDefinedKeys = (
  source: Record<string, unknown>,
  keys: readonly string[]
): Record<string, unknown> => {
  const picked: Record<string, unknown> = {}
  for (const key of keys) {
    if (source[key] !== undefined) picked[key] = source[key]
  }
  return picked
}

const projectSite = (site: unknown, includeAdminFields: boolean) => {
  if (!isRecord(site)) return site
  return pickDefinedKeys(
    site,
    includeAdminFields ? [...PUBLIC_SITE_KEYS, ...ADMIN_SITE_KEYS] : PUBLIC_SITE_KEYS
  )
}

const projectSiteSettings = (siteSettings: unknown, includeAdminFields: boolean) => {
  if (!isRecord(siteSettings)) return siteSettings
  const projected: Record<string, unknown> = {}

  if (isRecord(siteSettings.google_analytics)) {
    projected.google_analytics =
      siteSettings.google_analytics.enabled === true
        ? {
            enabled: true,
            profile: siteSettings.google_analytics.profile ?? null
          }
        : {
            enabled: false,
            profile: null
          }
  }

  if (isRecord(siteSettings.toolbars)) {
    projected.toolbars = pickDefinedKeys(
      siteSettings.toolbars,
      includeAdminFields ? ["top", "bottom", "promote"] : ["top", "bottom"]
    )
  }

  if (includeAdminFields) {
    Object.assign(projected, pickDefinedKeys(siteSettings, ADMIN_SITE_SETTINGS_KEYS))
    if (isRecord(siteSettings.membership)) {
      projected.membership = pickDefinedKeys(siteSettings.membership, MEMBERSHIP_KEYS)
    }
  }

  return projected
}

const projectPromotedSites = (promotedSites: unknown, siteSettings: unknown) => {
  const showBottomToolbar =
    isRecord(siteSettings) &&
    isRecord(siteSettings.toolbars) &&
    siteSettings.toolbars.bottom === true
  if (!showBottomToolbar || !Array.isArray(promotedSites)) return []
  return promotedSites.filter(isRecord).map((entry) => {
    return pickDefinedKeys(entry, PROMOTED_SITE_KEYS)
  })
}

export const buildPublicPreloadData = <Site, SiteSettings, PromotedSites, UserSession>(
  response: {
    site: Site
    site_settings: SiteSettings
    promoted_sites: PromotedSites
    site_file_domain: string
    license_name: string
    license_url: string
    license_kind: "standard" | "other" | "copyright"
    license_html: string | null
  },
  userSession: UserSession,
  locales: string[],
  options: BuildPublicPreloadDataOptions = {}
) => {
  const includeAdminFields = options.includeAdminFields === true
  return {
    site: projectSite(response.site, includeAdminFields) as Site,
    site_settings: projectSiteSettings(
      response.site_settings,
      includeAdminFields
    ) as SiteSettings,
    promoted_sites: projectPromotedSites(
      response.promoted_sites,
      response.site_settings
    ) as PromotedSites,
    site_file_domain: response.site_file_domain,
    license_name: response.license_name,
    license_url: response.license_url,
    license_kind: response.license_kind,
    license_html: response.license_kind === "other" ? response.license_html : null,
    user_session: userSession,
    locales
  }
}
