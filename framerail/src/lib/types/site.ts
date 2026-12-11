import type { Layout, License, Nullable } from "./common"

export interface SiteModel {
  site_id: number
  created_at: string
  updated_at: Nullable<string>
  deleted_at: Nullable<string>
  from_wikidot: boolean
  slug: string
  name: string
  tagline: string
  description: string
  locale: string
  default_page: string
  top_bar_page: Nullable<string>
  side_bar_page: Nullable<string>
  preferred_domain: Nullable<string>
  layout: Nullable<Layout>
  license: License
  forum_max_nest_level: number
  favicon_source: Nullable<string>
  ios_icon_source: Nullable<string>
  windows_tile_source: Nullable<string>
  settings_revision: number
  welcome_page: string
  google_analytics_enabled: boolean
  google_analytics_profile: Nullable<string>
  show_top_toolbar: boolean
  show_bottom_toolbar: boolean
  promote_on_other_sites: boolean
  educational: boolean
  allow_ad_hoc_tags?: boolean
  page_tags_help_copy?: Nullable<string>
}

export interface SiteSettings {
  revision: number
  access_policy?: AccessPolicy
  welcome_page: string
  google_analytics: {
    enabled: boolean
    profile: Nullable<string>
  }
  toolbars: {
    top: boolean
    bottom: boolean
    promote: boolean
  }
  membership: {
    application_enabled: boolean
    password_enabled: boolean
    password_configured: boolean
    application_passcode_configured?: boolean
    application_decline_message?: Nullable<string>
    minimum_age?: Nullable<number>
    application_cooldown_days?: Nullable<number>
    application_instructions?: Nullable<string>
    required_read_page?: Nullable<string>
  }
  ban_search_enabled: boolean
  forum_enabled: boolean
  mailto_enabled: boolean
  forum_signatures_enabled: boolean
  forum_allow_self_delete?: boolean
  forum_necropost_threshold_days?: Nullable<number>
  forum_necropost_block?: boolean
  forum_collapsible_word_limit?: Nullable<number>
  block_cross_site_includes: boolean
  allow_ad_hoc_tags?: boolean
  page_tags_help_copy?: Nullable<string>
}

export type ThemeSetting =
  | { type: "inherit" }
  | { type: "built_in"; id: number }
  | { type: "external"; url: string }
  | { type: "custom"; css: string }

export type AccessPolicy = "open" | "closed" | "private"
export type PageRatingPermission = "registered" | "members"
export type PageRatingVisibility = "visible" | "anonymous"
export type PageRatingType = "plus" | "plus_minus" | "stars"
