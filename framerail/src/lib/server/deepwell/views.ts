import type { PageStylesheetLink } from "$lib/generated-page-styles"

import { client } from "$lib/server/deepwell"
import { withAnonymousSessionFallback } from "$lib/server/auth/get-session"

import type { PageLockStatus } from "$lib/wikidot/page-lock-status"

import type {
  Nullable,
  Optional,
  PageAttribution,
  PageCategoryModel,
  PageModel,
  PageOptions,
  PageRevisionModel,
  SessionModel,
  SiteModel,
  SiteSettings,
  ThemeSetting,
  UserModel
} from "$lib/types"

export interface Viewer {
  site: SiteModel
  site_settings: SiteSettings
  promoted_sites: PromotedSiteView[]
  site_file_domain: string
  license_name: string
  license_url: string
  license_kind: "standard" | "other" | "copyright"
  license_html: Nullable<string>
  user_session: Nullable<UserSession>
}

export interface PromotedSiteView {
  slug: string
  name: string
  description: string
}

export interface WikidotPageSnapshotView {
  source_site: string
  source_revision_count: number
  source_updated_at: string
  imported_rating: Nullable<number>
  comments: Nullable<number>
}

export interface ContentWarningPageMatches {
  warned_tags: string[]
  hidden_tags: string[]
}

export interface WikidotPageBreadcrumbView {
  slug: string
  title: string
}

export async function preloadView(
  siteId: number,
  locales: string[],
  sessionToken: Optional<string>
): Promise<Viewer> {
  return client.request("preload_view", {
    site_id: siteId,
    locales,
    session_token: sessionToken
  })
}

export interface ClientUserSession {
  user: Partial<UserModel>
}

export interface PreloadData {
  site: Viewer["site"]
  site_settings: Viewer["site_settings"]
  promoted_sites: Viewer["promoted_sites"]
  site_file_domain: Viewer["site_file_domain"]
  license_name: Viewer["license_name"]
  license_url: Viewer["license_url"]
  license_kind: Viewer["license_kind"]
  license_html: Viewer["license_html"]
  user_session: Nullable<ClientUserSession>
  locales: string[]
  native_footer_destinations?: Record<string, string | undefined>
}

export type PreloadDataAsync = () => Promise<PreloadData>

export interface PageRoute {
  slug: Optional<string>
  extra: Optional<string>
}
interface PageViewDataBase {
  options: PageOptions
  redirect_page: Nullable<string>
  redirect_kind?: Nullable<"wikidot_module" | "random_helper">
  compiled_body_html: string
  compiled_body_styles: string[]
  compiled_top_bar_html: Optional<string>
  compiled_side_bar_html: Optional<string>
  theme: ThemeSetting
}

export interface PageMetaTagView {
  name: string
  content: string
  all_pages: boolean
}

export type LegacyBrowserAction =
  | { type: "edit" }
  | { type: "history" }
  | { type: "source" }
  | { type: "print" }
  | { type: "set-tags"; index: number; fingerprint: string }

export type RateBrowserAction =
  | { type: "rate"; index: number; fingerprint: string; value: -1 | 1 | 2 | 3 | 4 | 5 }
  | { type: "rate-cancel"; index: number; fingerprint: string }

export interface RateBrowserActionRegistry {
  site_id: number
  page_id: number
  revision_id: number
  current_value: Nullable<number>
  actions: RateBrowserAction[]
}

export type MembershipBrowserAction =
  | {
      type: "join"
      page_id: number
      revision_id: number
      index: number
      fingerprint: string
    }
  | {
      type: "application"
      page_id: number
      revision_id: number
      index: number
      fingerprint: string
    }
  | {
      type: "password"
      page_id: number
      revision_id: number
      index: number
      fingerprint: string
    }

export interface PageAuthorRoleEntry {
  user_id: number
  username: Nullable<string>
  slug: Nullable<string>
  attribution_type: string
  attribution_date: string
}

export interface PageCreatorInfo {
  user_id: number
  username: Nullable<string>
  slug: Nullable<string>
  created_at: string
}

export interface PageAuthorshipView {
  current_authors: PageAuthorRoleEntry[]
  publication_date: Nullable<string>
  other_roles: PageAuthorRoleEntry[]
  creator: Nullable<PageCreatorInfo>
  has_explicit_attributions: boolean
}

export type UnmeasuredMediaKind = "video" | "audio" | "embed" | "interactive_iframe"

export interface PageReadingTime {
  estimated_seconds: number
  estimated_minutes: number
  word_count: number
  cjk_char_count: number
  offset_count: number
  has_unmeasured_media: boolean
  unmeasured_media_count: number
  unmeasured_media_types: UnmeasuredMediaKind[]
}

interface PageViewFound {
  type: "found"
  data: PageViewDataBase & {
    wikitext?: string
    page: PageModel
    page_revision: PageRevisionModel
    wikidot_snapshot: Nullable<WikidotPageSnapshotView>
    wikidot_breadcrumbs: WikidotPageBreadcrumbView[]
    attributions: PageAttribution[]
    authorship?: Nullable<PageAuthorshipView>
    page_reading_time?: Nullable<PageReadingTime>
    page_rating: PageRatingSettings
    page_discussion: PageDiscussionSettings
    data_form: Nullable<DataFormEditor>
    legacy_actions: LegacyBrowserAction[]
    rate_actions: Nullable<RateBrowserActionRegistry>
    membership_actions: MembershipBrowserAction[]
    content_warning_matches?: ContentWarningPageMatches
    reading_time?: ArticleLengthEstimate | null
    component_deprecations?: ComponentDeprecationNotice[]
    content_gate?: ContentGateEvaluation | null
    has_inline_title_block?: boolean
    page_lock_status?: PageLockStatus | null
    can_view_source?: boolean
    can_view_history?: boolean
    theme_previewer_no_ui?: boolean
    theme_previewer_blank?: boolean
    theme_previewer_url?: string | null
    compiled_stylesheet_links?: PageStylesheetLink[]
    manage_site_takeover?: boolean
    meta_tags: PageMetaTagView[]
  }
}

export interface PageRatingSettings {
  enabled: boolean
  permission: "registered" | "members"
  visibility: "visible" | "anonymous"
  rating_type: "plus" | "plus_minus" | "stars"
}
export interface PageDiscussionSettings {
  enabled: boolean
}
export interface ArticleLengthEstimate {
  word_count: number
  cjk_char_count: number
  estimated_reading_minutes: number
}
export interface ComponentDeprecationNotice {
  component_page_id: number
  component_slug: string
  action: "remove" | "replace" | "update" | "other"
  replacement_slug?: string | null
  message?: string | null
  deadline_at?: string | null
  banner_text: string
}
export type ContentGateDecision =
  | "allow"
  | "confirm_gate"
  | "hide"
  | "deny_authentication"
  | "deny_membership"
  | "deny_age"
export interface TriggeredContentGate {
  content_gate_id: number
  tag: string
  label: string
  warning_message: string
  min_age: Nullable<number>
  require_membership: boolean
  require_authenticated: boolean
}
export interface ContentGateEvaluation {
  decision: ContentGateDecision
  gates: TriggeredContentGate[]
  required_min_age: Nullable<number>
}
export interface DataFormValueDefinition {
  value: string
  label: string
}
export interface DataFormFieldDefinition {
  name: string
  label: string
  hint: string
  field_type: Nullable<string>
  values: DataFormValueDefinition[]
  default_value: Nullable<string>
  configured_value: Nullable<string>
  options: Record<string, unknown>
  width: number
  height: number
  match_pattern: Nullable<string>
  match_error: Nullable<string>
  before: string
  after: string
  join: boolean
  pagepath_category: Nullable<string>
  pagepath_max_level: Nullable<number>
}
export interface DataFormPagepathNode {
  fullname: string
  name: string
  parent: Nullable<string>
}
export interface DataFormDefinition {
  fields: DataFormFieldDefinition[]
  default_layout: boolean
}
export interface DataFormEditor {
  definition: DataFormDefinition
  values: Record<string, string>
  pagepaths: Record<string, DataFormPagepathNode[]>
}
interface PageViewMissing {
  type: "missing"
  data: PageViewDataBase & {
    wikitext: string
    new_page_wikitext: Nullable<string>
    page_templates: PageTemplateSummary[]
    selected_template_page_id: Nullable<number>
    data_form: Nullable<DataFormEditor>
    can_create: boolean
    missing_template: boolean
  }
}
interface PageViewPermissions {
  type: "permissions"
  data: PageViewDataBase & {
    banned: boolean
  }
}

export type PageView = PageViewFound | PageViewMissing | PageViewPermissions

export async function pageView(
  siteId: number,
  locales: string[],
  route: Nullable<PageRoute>,
  sessionToken: Optional<string>
): Promise<PageView> {
  return withAnonymousSessionFallback(sessionToken, (token) =>
    client.request("page_view", {
      site_id: siteId,
      locales,
      session_token: token,
      route
    })
  )
}

export type ArticleView = Viewer & {
  page: PageView
  article_page_cache_key: Optional<string>
  public_content_cache_fence: Optional<string>
  anonymous_permission_cache_fence: Optional<string>
}

export async function articleView(
  siteId: number,
  locales: string[],
  route: Nullable<PageRoute>,
  sessionToken: Optional<string>
): Promise<ArticleView> {
  return withAnonymousSessionFallback(sessionToken, (token) =>
    client.request("article_view", {
      site_id: siteId,
      locales,
      session_token: token,
      route
    })
  )
}

export interface ArticleViewCacheMetadata {
  article_page_cache_key: Optional<string>
  public_content_cache_fence: Optional<string>
  anonymous_permission_cache_fence: Optional<string>
}

export async function articleViewCacheMetadata(
  siteId: number,
  locales: string[],
  route: Nullable<PageRoute>
): Promise<ArticleViewCacheMetadata> {
  return client.request("article_view_cache_metadata", {
    site_id: siteId,
    locales,
    session_token: null,
    route
  })
}

interface AdminViewSiteFound {
  type: "site_found"
  data: {
    categories: PageCategoryModel[]
    page_templates: PageTemplateSummary[]
    is_master_admin: boolean
    is_platform_staff: boolean
  }
}

export interface PageTemplateSummary {
  page_id: number
  slug: string
  title: string
  wikitext: string
}
interface AdminViewAdminPermissions {
  type: "admin_permissions"
  data: {
    html: string
  }
}

interface UserSession {
  session: SessionModel
  user: UserModel
}

export async function adminView(
  siteId: number,
  locales: string[],
  sessionToken: Optional<string>
): Promise<AdminViewSiteFound | AdminViewAdminPermissions> {
  return withAnonymousSessionFallback(sessionToken, (token) =>
    client.request("admin_view", {
      site_id: siteId,
      locales,
      session_token: token
    })
  )
}
