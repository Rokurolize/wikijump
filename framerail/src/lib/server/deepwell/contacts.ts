import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export interface ContactUserView {
  user_id: number
  name: string
  slug: string
}

export interface ContactView {
  relation_id: number
  created_at: string
  user: ContactUserView
}

export interface ContactRequestView {
  relation_id: number
  created_at: string
  user: ContactUserView
}

export interface ContactListView {
  contacts: ContactView[]
  incoming_requests: ContactRequestView[]
  outgoing_requests: ContactRequestView[]
}

export async function contactList(
  requestContext: RequestContext
): Promise<ContactListView> {
  return client.request("contact_list", {}, requestContext)
}

export async function contactRequestSend(
  userId: number,
  requestContext: RequestContext
): Promise<ContactRequestView> {
  return client.request("contact_request_send", { user_id: userId }, requestContext)
}

export async function contactRequestAccept(
  relationId: number,
  requestContext: RequestContext
): Promise<ContactView> {
  return client.request(
    "contact_request_accept",
    { relation_id: relationId },
    requestContext
  )
}

export async function contactRequestDecline(
  relationId: number,
  requestContext: RequestContext
): Promise<boolean> {
  return client.request(
    "contact_request_decline",
    { relation_id: relationId },
    requestContext
  )
}

export async function contactRequestCancel(
  relationId: number,
  requestContext: RequestContext
): Promise<boolean> {
  return client.request(
    "contact_request_cancel",
    { relation_id: relationId },
    requestContext
  )
}

export async function contactRemove(
  relationId: number,
  requestContext: RequestContext
): Promise<boolean> {
  return client.request("contact_remove", { relation_id: relationId }, requestContext)
}
