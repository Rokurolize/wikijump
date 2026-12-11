import type { JsonValue, Nullable } from "./common"

export interface SessionModel {
  session_token: string
  user_id: number
  created_at: string
  expires_at: string
  ip_address: string
  user_agent: string
  restricted: boolean
}

export interface UserModel {
  user_id: number
  user_type: UserType
  created_at: string
  updated_at: Nullable<string>
  revision: number
  deleted_at: Nullable<string>
  is_platform_banned?: boolean
  platform_banned_at?: Nullable<string>
  platform_ban_reason?: Nullable<string>
  from_wikidot: boolean
  name: string
  slug: string
  name_changes_left: number
  last_name_change_added_at: string
  last_renamed_at: Nullable<string>
  email: string
  email_verified_at: Nullable<string>
  email_validation_info: Nullable<JsonValue>
  email_validation_at: Nullable<string>
  password: string
  multi_factor_secret: Nullable<string>
  multi_factor_recovery_codes: Nullable<string[]>
  locales: string[]
  color_scheme: "system" | "light" | "dark"
  font_preference: "default" | "open-dyslexic"
  no_redirect?: boolean
  desktop_notifications_enabled?: boolean
  notify_forum_replies?: boolean
  message_email_forwarding?: "disabled" | "all" | "direct_only"
  notification_display_mode?: "standard" | "subtle" | "badge-only" | "muted"
  avatar_s3_hash: Nullable<number[]>
  forum_signature: Nullable<string>
  real_name: Nullable<string>
  pronouns: Nullable<string>
  birthday: Nullable<string>
  location: Nullable<string>
  biography: Nullable<string>
  website: Nullable<string>
  user_page: Nullable<string>
  analytics_opt_out?: boolean
  data_processing_consent_at?: Nullable<string>
  privacy_policy_version?: Nullable<string>
}

export interface WikidotUserModel {
  user_id: number
  user_type: "wikidot"
  created_at: string
  fetched_at: string
  is_deleted: boolean
  name: Nullable<string>
  slug: Nullable<string>
  avatar_s3_hash: Nullable<number[]>
  real_name: Nullable<string>
  gender: Nullable<string>
  birthday: Nullable<string>
  location: Nullable<string>
  biography: Nullable<string>
  website: Nullable<string>
  karma: number
  is_pro: boolean
}

export interface UserInfo {
  "user-id": number
  "user-slug": string
  "user-name": string
  "user-karma": number
  "user-avatar-data": string
  "user-profile-url": string
}

export enum UserType {
  Regular = "regular",
  System = "system",
  Site = "site",
  Bot = "bot"
}
