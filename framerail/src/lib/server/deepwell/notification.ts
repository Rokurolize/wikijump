import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export type NotificationCategory =
  "private_message" | "site_application" | "forum" | "system"

export type NotificationKind =
  | "forum_reply"
  | "forum_mention"
  | "private_message"
  | "site_invitation"
  | "site_application"
  | "system"

export interface PendingSiteApplicationSummary {
  site_id: number
  site_name: string
  site_slug: string
  pending_count: number
  category: NotificationCategory
  message: string
}

export interface NotificationModel {
  notification_id: number
  user_id: number
  site_id: number | null
  kind: string
  title: string
  body: string
  url: string | null
  actor_user_id: number | null
  forum_thread_id: number | null
  forum_post_id: number | null
  created_at: string
  read_at: string | null
  deleted_at: string | null
}

export interface NotificationListOutput {
  notifications: NotificationModel[]
  total_count: number
  unread_count: number
}

export async function notificationList(
  input: {
    unreadOnly?: boolean
    kind?: NotificationKind
    limit?: number
    offset?: number
  } = {},
  requestContext: RequestContext = {}
): Promise<NotificationListOutput> {
  return client.request(
    "notification_list",
    {
      unread_only: input.unreadOnly ?? false,
      kind: input.kind,
      limit: input.limit,
      offset: input.offset
    },
    requestContext
  )
}

export async function notificationUnreadCount(
  requestContext: RequestContext = {}
): Promise<{ unread_count: number }> {
  return client.request("notification_unread_count", undefined, requestContext)
}

export async function notificationGet(
  notificationId: number,
  requestContext: RequestContext = {}
): Promise<NotificationModel> {
  return client.request(
    "notification_get",
    { notification_id: notificationId },
    requestContext
  )
}

export async function notificationMarkRead(
  notificationId: number,
  requestContext: RequestContext = {}
): Promise<NotificationModel> {
  return client.request(
    "notification_mark_read",
    { notification_id: notificationId },
    requestContext
  )
}

export async function notificationMarkUnread(
  notificationId: number,
  requestContext: RequestContext = {}
): Promise<NotificationModel> {
  return client.request(
    "notification_mark_unread",
    { notification_id: notificationId },
    requestContext
  )
}

export async function notificationMarkAllRead(
  requestContext: RequestContext = {}
): Promise<{ updated_count: number }> {
  return client.request("notification_mark_all_read", undefined, requestContext)
}

export async function notificationDelete(
  notificationId: number,
  requestContext: RequestContext = {}
): Promise<null> {
  return client.request(
    "notification_delete",
    { notification_id: notificationId },
    requestContext
  )
}

export async function notificationPendingApplications(
  requestContext: RequestContext = {}
): Promise<PendingSiteApplicationSummary[]> {
  return client.request("notification_pending_applications", undefined, requestContext)
}
