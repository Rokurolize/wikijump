import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export type MessageRecipientType = "regular" | "cc" | "bcc"

export interface MessageUserView {
  user_id: number
  user_name: string | null
  user_slug: string | null
}

export interface MessageRecipientView extends MessageUserView {
  recipient_type: MessageRecipientType
}

export interface MessageSummaryView {
  record_id: string
  sender: MessageUserView
  recipients: MessageRecipientView[]
  subject: string
  created_at: string
  drafted_at: string
  flag_read: boolean
  flag_inbox: boolean
  flag_outbox: boolean
  flag_self: boolean
  flag_trash: boolean
  flag_star: boolean
  tags: string[]
  reply_to: string | null
  forwarded_from: string | null
}

export interface MessageListView {
  messages: MessageSummaryView[]
  total: number
  offset: number
  limit: number
}

export interface MutualSiteContext {
  site_id: number
  site_slug: string
  site_name: string
  sender_joined_at: string
  sender_membership_age_days: number
}

export interface FirstContactContext {
  account_created_at: string | null
  account_age_days: number | null
  mutual_sites: MutualSiteContext[]
  messages_sent_last_hour: number
}

export interface MessageView extends MessageSummaryView {
  body_html: string
  first_contact_context?: FirstContactContext | null
}

export interface MessageDraftView {
  message_draft_id: string
  created_at: string
  updated_at: string | null
  recipients: MessageRecipientView[]
  subject: string
  wikitext: string
  reply_to: string | null
  forwarded_from: string | null
}

export interface MessageDraftListView {
  drafts: MessageDraftView[]
  total: number
  offset: number
  limit: number
}

export interface MessageDraftModel {
  external_id: string
  user_id: number
  subject: string
  reply_to: string | null
  forwarded_from: string | null
}

export interface MessageRecordModel {
  external_id: string
  sender_id: number
  subject: string
}

export interface MessageListParameters {
  offset: number
  limit: number
}

export interface MessageNotificationItem {
  record_id: string
  sender: MessageUserView
  subject: string
  created_at: string
}

export interface MessageNotificationSummary {
  unread_count: number
  recent_unread: MessageNotificationItem[]
}

export async function messageInboxList(
  context: RequestContext,
  parameters: MessageListParameters
): Promise<MessageListView> {
  return client.request("message_inbox_list", parameters, context)
}

export async function messageSentList(
  context: RequestContext,
  parameters: MessageListParameters
): Promise<MessageListView> {
  return client.request("message_sent_list", parameters, context)
}

export async function messageDraftList(
  context: RequestContext,
  parameters: MessageListParameters
): Promise<MessageDraftListView> {
  return client.request("message_draft_list", parameters, context)
}

export async function messageGet(
  recordId: string,
  context: RequestContext
): Promise<MessageView> {
  return client.request("message_get", { record_id: recordId }, context)
}

export async function messageDraftGet(
  draftId: string,
  context: RequestContext
): Promise<MessageDraftView> {
  return client.request("message_draft_get", { message_draft_id: draftId }, context)
}

export async function messageMarkRead(
  recordId: string,
  context: RequestContext
): Promise<void> {
  return client.request("message_mark_read", { record_id: recordId }, context)
}

export async function messageMarkUnread(
  recordId: string,
  context: RequestContext
): Promise<void> {
  return client.request("message_mark_unread", { record_id: recordId }, context)
}

export async function messageNotificationSummary(
  context: RequestContext,
  limit?: number
): Promise<MessageNotificationSummary> {
  return client.request(
    "message_notification_summary",
    limit === undefined ? {} : { limit },
    context
  )
}

export async function messageDraftCreate(
  input: {
    userId: number
    recipients: number[]
    locale: string
    subject: string
    wikitext: string
    replyTo?: string | null
    composeKey?: string | null
  },
  context: RequestContext
): Promise<MessageDraftModel> {
  return client.request(
    "message_draft_create",
    {
      user_id: input.userId,
      recipients: input.recipients,
      carbon_copy: [],
      blind_carbon_copy: [],
      locale: input.locale,
      subject: input.subject,
      wikitext: input.wikitext,
      reply_to: input.replyTo ?? null,
      forwarded_from: null,
      compose_key: input.composeKey ?? null
    },
    context
  )
}

export async function messageDraftEdit(
  input: {
    draftId: string
    recipients: number[]
    locale: string
    subject: string
    wikitext: string
  },
  context: RequestContext
): Promise<MessageDraftModel> {
  return client.request(
    "message_draft_edit",
    {
      message_draft_id: input.draftId,
      recipients: input.recipients,
      carbon_copy: [],
      blind_carbon_copy: [],
      locale: input.locale,
      subject: input.subject,
      wikitext: input.wikitext
    },
    context
  )
}

export async function messageDraftSend(
  draftId: string,
  ipAddress: string,
  context: RequestContext,
  composeKey?: string | null
): Promise<
  MessageRecordModel & {
    content_flags?: { public_reason: string | null }[]
  }
> {
  return client.request(
    "message_draft_send",
    {
      message_draft_id: draftId,
      ip_address: ipAddress,
      compose_key: composeKey ?? null
    },
    context
  )
}

export async function messageDraftDelete(
  draftId: string,
  context: RequestContext
): Promise<void> {
  return client.request("message_draft_delete", { message_draft_id: draftId }, context)
}

export interface ResolvedMessageRecipient {
  user_id: number
  name: string
  slug: string
  resolved_via_previous_name: boolean
}

export async function messageRecipientResolve(
  username: string,
  context: RequestContext
): Promise<ResolvedMessageRecipient | null> {
  return client.request("message_recipient_resolve", { username }, context)
}
