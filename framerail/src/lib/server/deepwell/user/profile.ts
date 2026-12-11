import { limitLocalePreferences } from "$lib/locales"
import { client } from "$lib/server/deepwell"
import { startBlobUpload, uploadToPresignUrl } from "../file"

import type { Nullable, Optional, UserModel } from "$lib/types"
import type { RequestContext } from "../../request-context"

export interface UserEditParams {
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
