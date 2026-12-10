import type { RequestContext } from "../request-context"
import { client } from "$lib/server/deepwell"

export interface ReportCreateOutput {
  report_id: number
  created: boolean
}

export async function reportCreate(
  objectType: "user" | "message",
  objectId: string,
  reason: string,
  body: string | null,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<ReportCreateOutput> {
  return client.request(
    "report_create",
    {
      object_type: objectType,
      object_id: objectId,
      reason,
      body,
      ip_address: ipAddress
    },
    requestContext
  )
}

export interface UserReportFlagOutput {
  flagged: boolean
}

export interface UserReportFlagRetractOutput {
  retracted: boolean
}

export async function reportUserFlagGet(
  targetUserId: number,
  requestContext: RequestContext = {}
): Promise<UserReportFlagOutput> {
  return client.request(
    "report_user_flag_get",
    { target_user_id: targetUserId },
    requestContext
  )
}

export async function reportUserFlagRetract(
  targetUserId: number,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<UserReportFlagRetractOutput> {
  return client.request(
    "report_user_flag_retract",
    { target_user_id: targetUserId, ip_address: ipAddress },
    requestContext
  )
}

export interface MessageReportFlagOutput {
  flagged: boolean
}

export interface MessageReportFlagRetractOutput {
  retracted: boolean
}

export async function reportMessageFlagGet(
  recordId: string,
  requestContext: RequestContext = {}
): Promise<MessageReportFlagOutput> {
  return client.request(
    "report_message_flag_get",
    { record_id: recordId },
    requestContext
  )
}

export async function reportMessageFlagRetract(
  recordId: string,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<MessageReportFlagRetractOutput> {
  return client.request(
    "report_message_flag_retract",
    { record_id: recordId, ip_address: ipAddress },
    requestContext
  )
}
