import { client } from "$lib/server/deepwell"
import { withAnonymousSessionFallback } from "$lib/server/auth/get-session"

import type {
  Nullable,
  Optional,
  UserModel,
  UserType,
  WikidotUserModel
} from "$lib/types"
import type { RequestContext } from "../../request-context"

export type UserViewUser = UserModel | WikidotUserModel

export interface UserSiteMembershipView {
  site_id: number
  site_slug: string
  site_name: string
  accepted: { cause: string; user_id?: number }
  joined_at: string
}

export interface UserSiteBanView {
  site_id: number
  site_slug: string
  site_name: string
  banned_at: string
  banned_until: Nullable<string>
  duration_days: Nullable<number>
  public_reason: string
}

export interface UserViewFound {
  type: "user_found"
  data: {
    user: UserViewUser
    sites?: UserSiteMembershipView[]
    site_bans?: UserSiteBanView[]
    staff_positions?: string[]
    karma_enabled?: boolean
  }
}

export interface UserViewMissing {
  type: "user_missing"
  data?: never
}

export type UserViewResult = UserViewFound | UserViewMissing

export interface UserGetOutput {
  user_id: number
  user_type: UserType | "wikidot"
  name: Nullable<string>
  slug: Nullable<string>
  deleted_at?: Nullable<string>
  is_deleted?: boolean
  is_platform_banned?: boolean
  platform_banned_at?: Nullable<string>
  platform_ban_reason?: Nullable<string>
  karma?: number
  locales?: string[]
  color_scheme?: UserModel["color_scheme"]
  font_preference?: UserModel["font_preference"]
  no_redirect?: UserModel["no_redirect"]
  desktop_notifications_enabled?: UserModel["desktop_notifications_enabled"]
  notify_forum_replies?: UserModel["notify_forum_replies"]
  message_email_forwarding?: UserModel["message_email_forwarding"]
  notification_display_mode?: UserModel["notification_display_mode"]
}

export async function userGet(
  userId: number | string,
  requestContext: RequestContext = {}
): Promise<Nullable<UserGetOutput>> {
  return client.request("user_get", { user: userId }, requestContext)
}

export async function userView(
  siteId: number,
  locales: string[],
  sessionToken: Optional<string>,
  username?: string
): Promise<UserViewResult> {
  return withAnonymousSessionFallback(sessionToken, (token) =>
    client.request("user_view", {
      site_id: siteId,
      session_token: token,
      locales,
      user: username
    })
  )
}
