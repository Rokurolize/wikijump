import { client } from "$lib/server/deepwell"
import { Layout } from "$lib/types"

import type {
  AccessPolicy,
  Nullable,
  Optional,
  PageCategoryModel,
  PageRatingPermission,
  PageRatingType,
  PageRatingVisibility,
  SiteModel,
  ThemeSetting
} from "$lib/types"

type SiteUpdateRequestContext = {
  sessionToken: string
  siteId: number
}

interface CategoryNavigationUpdateInput {
  siteId: number
  categoryId: number
  expectedSettingsRevision: number
  userId: number
  userIpAddr: string
  topBarPage: Nullable<string>
  sideBarPage: Nullable<string>
}

export async function categoryNavigationUpdate(
  {
    siteId,
    categoryId,
    expectedSettingsRevision,
    userId,
    userIpAddr,
    topBarPage,
    sideBarPage
  }: CategoryNavigationUpdateInput,
  requestContext: SiteUpdateRequestContext
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      top_bar_page: topBarPage,
      side_bar_page: sideBarPage,
      ip_address: userIpAddr
    },
    requestContext
  )
}

interface CategoryLicenseUpdateInput {
  siteId: number
  categoryId: number
  expectedSettingsRevision: number
  userId: number
  userIpAddr: string
  license: Nullable<string>
  licenseOther: Nullable<string>
}

export async function categoryLicenseUpdate(
  {
    siteId,
    categoryId,
    expectedSettingsRevision,
    userId,
    userIpAddr,
    license,
    licenseOther
  }: CategoryLicenseUpdateInput,
  requestContext: SiteUpdateRequestContext
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      license,
      license_other: licenseOther,
      ip_address: userIpAddr
    },
    requestContext
  )
}

interface CategoryTemplateUpdateInput {
  siteId: number
  categoryId: number
  expectedSettingsRevision: number
  userId: number
  userIpAddr: string
  templatePageId: Nullable<number>
}

export async function categoryTemplateUpdate(
  {
    siteId,
    categoryId,
    expectedSettingsRevision,
    userId,
    userIpAddr,
    templatePageId
  }: CategoryTemplateUpdateInput,
  requestContext: SiteUpdateRequestContext
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      template_page_id: templatePageId,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function categoryRatingUpdate(
  siteId: number,
  categoryId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: Nullable<boolean>,
  permission: Nullable<PageRatingPermission>,
  visibility: Nullable<PageRatingVisibility>,
  ratingType: Nullable<PageRatingType>,
  requestContext: SiteUpdateRequestContext,
  hideDurationSeconds?: Nullable<number>
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      rating_enabled: enabled,
      rating_permission: permission,
      rating_visibility: visibility,
      rating_type: ratingType,
      ...(hideDurationSeconds !== undefined
        ? { rating_hide_duration_seconds: hideDurationSeconds }
        : {}),
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function categoryDiscussionUpdate(
  siteId: number,
  categoryId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: Nullable<boolean>,
  requestContext: SiteUpdateRequestContext
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      per_page_discussion: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteForumNestingUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  maxNestLevel: number,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      forum_max_nest_level: maxNestLevel,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteIconsUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  icons: {
    faviconSource: Nullable<string>
    iosIconSource: Nullable<string>
    windowsTileSource: Nullable<string>
  },
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      favicon_source: icons.faviconSource,
      ios_icon_source: icons.iosIconSource,
      windows_tile_source: icons.windowsTileSource,
      ip_address: userIpAddr
    },
    requestContext
  )
}

interface SiteUpdateInput {
  siteId: number
  userId: number
  userIpAddr: string
  name: Optional<string>
  slug: Optional<string>
  tagline: Optional<string>
  description: Optional<string>
  defaultPage: Optional<string>
  welcomePage: Optional<string>
  locale: Optional<string>
  layout: Optional<Nullable<Layout>>
  expectedSettingsRevision: number
}

export async function siteUpdate(
  {
    siteId,
    userId,
    userIpAddr,
    name,
    slug,
    tagline,
    description,
    defaultPage,
    welcomePage,
    locale,
    layout,
    expectedSettingsRevision
  }: SiteUpdateInput,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      name,
      slug,
      tagline,
      description,
      default_page: defaultPage,
      welcome_page: welcomePage,
      locale,
      layout:
        layout !== undefined
          ? (Layout[layout?.toUpperCase() as keyof typeof Layout] ?? null)
          : undefined,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteAccessPolicyUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  accessPolicy: AccessPolicy,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      access_policy: accessPolicy,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteAnalyticsUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  profile: string,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      google_analytics: { enabled, profile },
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteEducationalUpgrade(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  organization: string,
  purpose: string,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      educational_upgrade: { organization, purpose },
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteToolbarsUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  top: boolean,
  bottom: boolean,
  promote: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      toolbars: { top, bottom, promote },
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteMembershipUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  applicationEnabled: boolean,
  passwordEnabled: boolean,
  password: string | null,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      membership: {
        application_enabled: applicationEnabled,
        password_enabled: passwordEnabled,
        password
      },
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteBanSearchUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      ban_search_enabled: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteForumEnabledUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      forum_enabled: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteMailtoEnabledUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      mailto_enabled: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function sitePageTagsSettingsUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  allowAdHocTags: boolean,
  pageTagsHelpCopy: string | null,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      allow_ad_hoc_tags: allowAdHocTags,
      page_tags_help_copy: pageTagsHelpCopy,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteForumSignaturesEnabledUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      forum_signatures_enabled: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function siteBlockCrossSiteIncludesUpdate(
  siteId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<SiteModel> {
  return client.request(
    "site_update",
    {
      site: siteId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      block_cross_site_includes: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function categoryThemeUpdate(
  siteId: number,
  categoryId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  theme: ThemeSetting,
  requestContext: SiteUpdateRequestContext
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      theme,
      ip_address: userIpAddr
    },
    requestContext
  )
}

export async function categoryAutonumberUpdate(
  siteId: number,
  categoryId: number,
  expectedSettingsRevision: number,
  userId: number,
  userIpAddr: string,
  enabled: boolean,
  requestContext: SiteUpdateRequestContext
): Promise<PageCategoryModel> {
  return client.request(
    "category_update",
    {
      site: siteId,
      category: categoryId,
      expected_settings_revision: expectedSettingsRevision,
      user_id: userId,
      autonumber_enabled: enabled,
      ip_address: userIpAddr
    },
    requestContext
  )
}
