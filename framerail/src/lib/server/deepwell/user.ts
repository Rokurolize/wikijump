import { limitLocalePreferences } from "$lib/locales"
import { client } from "$lib/server/deepwell"
import { withAnonymousSessionFallback } from "$lib/server/auth/get-session"
import { startBlobUpload, uploadToPresignUrl } from "./file"

import type {
  Nullable,
  Optional,
  UserModel,
  UserType,
  WikidotUserModel
} from "$lib/types"
import type { RequestContext } from "../request-context"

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

interface UserEditParams {
  expectedUserRevision?: Optional<number>
  name?: Optional<string>
  email?: Optional<string>
  currentPassword?: Optional<string>
  emailVerified?: Optional<boolean>
  password?: Optional<string>
  locales?: Optional<string[]>
  colorScheme?: Optional<UserModel["color_scheme"]>
  fontPreference?: Optional<UserModel["font_preference"]>
  noRedirect?: Optional<boolean>
  desktopNotificationsEnabled?: Optional<boolean>
  notifyForumReplies?: Optional<boolean>
  messageEmailForwarding?: Optional<UserModel["message_email_forwarding"]>
  notificationDisplayMode?: Optional<UserModel["notification_display_mode"]>
  avatar?: Optional<File>
  removeAvatar?: boolean
  forumSignature?: Optional<Nullable<string>>
  realName?: Optional<Nullable<string>>
  pronouns?: Optional<Nullable<string>>
  birthday?: Optional<Nullable<string>>
  location?: Optional<Nullable<string>>
  biography?: Optional<Nullable<string>>
  website?: Optional<Nullable<string>>
  userPage?: Optional<Nullable<string>>
  bypassFilter?: boolean
}

const directUserEditFields = [
  ["name", "name"],
  ["email", "email"],
  ["emailVerified", "email_verified"],
  ["password", "password"],
  ["colorScheme", "color_scheme"],
  ["fontPreference", "font_preference"],
  ["noRedirect", "no_redirect"],
  ["desktopNotificationsEnabled", "desktop_notifications_enabled"],
  ["notifyForumReplies", "notify_forum_replies"],
  ["messageEmailForwarding", "message_email_forwarding"],
  ["notificationDisplayMode", "notification_display_mode"]
] as const

const nullableUserEditFields = [
  ["forumSignature", "forum_signature"],
  ["realName", "real_name"],
  ["pronouns", "pronouns"],
  ["location", "location"],
  ["biography", "biography"],
  ["website", "website"],
  ["userPage", "user_page"]
] as const

export async function userEdit(
  userId: number,
  userIpAddr: string,
  params: UserEditParams,
  requestContext: RequestContext
): Promise<UserModel> {
  const data: Record<string, unknown> = {
    bypass_filter: params.bypassFilter ?? false
  }

  for (const [paramName, rpcName] of directUserEditFields) {
    const value = params[paramName]
    if (value !== undefined) data[rpcName] = value
  }
  if (params.expectedUserRevision !== undefined) {
    data.expected_user_revision = params.expectedUserRevision
  }
  if (params.currentPassword) data.current_password = params.currentPassword
  for (const [paramName, rpcName] of nullableUserEditFields) {
    const value = params[paramName]
    if (value !== undefined) data[rpcName] = value || null
  }

  if (params.birthday !== undefined) {
    data.birthday =
      params.birthday === null || isNaN(Date.parse(params.birthday))
        ? null
        : params.birthday
  }
  if (
    Array.isArray(params.locales) &&
    params.locales.every((v) => typeof v === "string")
  ) {
    data.locales = limitLocalePreferences(params.locales)
  }
  if (params.avatar instanceof File && params.avatar.type.startsWith("image/")) {
    const presign = await startBlobUpload(
      userId,
      params.avatar.size,
      "unscoped",
      requestContext
    )
    await uploadToPresignUrl(presign.presign_url, params.avatar)
    data.avatar_uploaded_blob_id = presign.pending_blob_id
  } else if (params.removeAvatar === true) {
    data.avatar_uploaded_blob_id = null
  }

  return client.request(
    "user_edit",
    {
      user: userId,
      ip_address: userIpAddr,
      ...data
    },
    requestContext
  )
}

export async function userPasswordChange(
  currentPassword: string,
  newPassword: string,
  userIpAddr: string,
  requestContext: RequestContext
): Promise<{ password_changed: boolean; other_sessions_revoked: number }> {
  return client.request(
    "user_password_change",
    {
      current_password: currentPassword,
      new_password: newPassword,
      ip_address: userIpAddr
    },
    requestContext
  )
}

interface UserCreate {
  user_id: number
  slug: string
}

interface UserCreateInput {
  userType: UserType
  name: string
  email: string
  locales: string[]
  color_scheme?: UserModel["color_scheme"]
  font_preference?: UserModel["font_preference"]
  password: string
  ipAddress: string
  passcode?: string
  registrationProof?: string
  bypassFilter?: boolean
  bypassEmailVerification?: boolean
}

export async function userCreate({
  userType,
  name,
  email,
  locales,
  password,
  ipAddress,
  passcode,
  registrationProof,
  bypassFilter = false,
  bypassEmailVerification = false
}: UserCreateInput): Promise<UserCreate> {
  return client.request("user_create", {
    user_type: userType,
    name,
    email,
    locales,
    password,
    ip_address: ipAddress,
    ...(passcode !== undefined ? { passcode } : {}),
    ...(registrationProof !== undefined ? { registration_proof: registrationProof } : {}),
    bypass_filter: bypassFilter,
    bypass_email_verification: bypassEmailVerification
  })
}

interface UserSelfActivateInput {
  claimToken: string
  email: string
  locales: string[]
  password: string
  ipAddress: string
}

export interface IssuedWikidotClaimToken {
  wikidot_user_id: number
  proof_kind: "staff_issued" | "wikidot_profile_challenge"
  token: string
  challenge_nonce: string | null
  expires_at: string
}

export async function wikidotClaimChallengeStart(
  wikidotUserId: number,
  ipAddress: string
): Promise<IssuedWikidotClaimToken> {
  return client.request("wikidot_claim_challenge_start", {
    wikidot_user_id: wikidotUserId,
    proof_kind: "wikidot_profile_challenge",
    ip_address: ipAddress
  })
}

export async function wikidotClaimChallengeVerify(
  token: string,
  ipAddress: string
): Promise<"staff_issued" | "wikidot_profile_challenge"> {
  return client.request("wikidot_claim_challenge_verify", {
    token,
    ip_address: ipAddress
  })
}

export async function userSelfActivateFromWikidot({
  claimToken,
  email,
  locales,
  password,
  ipAddress
}: UserSelfActivateInput): Promise<UserModel> {
  return client.request("user_self_activate_from_wikidot", {
    claim_token: claimToken,
    email,
    locales,
    password,
    ip_address: ipAddress
  })
}

export interface UserContentWarningTagPreference {
  tag: string
  mode: "warn" | "hide"
  created_at: string
  updated_at: string
}

export async function userContentWarningTagsGet(
  requestContext: RequestContext
): Promise<UserContentWarningTagPreference[]> {
  return client.request("user_content_warning_tags_get", {}, requestContext)
}

export async function userContentWarningTagSet(
  tag: string,
  mode: "warn" | "hide",
  requestContext: RequestContext
): Promise<UserContentWarningTagPreference> {
  return client.request("user_content_warning_tag_set", { tag, mode }, requestContext)
}

export async function userContentWarningTagDelete(
  tag: string,
  requestContext: RequestContext
): Promise<boolean> {
  return client.request("user_content_warning_tag_delete", { tag }, requestContext)
}

export interface UsernameChangeRecord {
  history_id: number
  user_id: number
  previous_name: string
  previous_slug: string
  new_name: string
  new_slug: string
  changed_by: number
  changed_at: string
}

export type UsernameResolution =
  | { status: "current"; user_id: number; name: string; slug: string }
  | {
      status: "renamed"
      user_id: number
      current_name: string
      current_slug: string
      matched_previous_name: string
      matched_previous_slug: string
      changed_at: string | null
    }
  | {
      status: "deleted"
      user_id: number
      last_known_name: string
      last_known_slug: string
      deleted_at: string | null
    }
  | { status: "not_found"; queried_slug: string }

export async function userUsernameHistory(
  user: number | string,
  requestContext: RequestContext = {}
): Promise<UsernameChangeRecord[]> {
  return client.request("user_username_history", { user }, requestContext)
}

export async function userResolveUsername(
  username: string,
  requestContext: RequestContext = {}
): Promise<UsernameResolution> {
  return client.request("user_resolve_username", { username }, requestContext)
}
