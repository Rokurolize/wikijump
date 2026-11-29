import { client } from "./index"

import type { RequestContext } from "../request-context"

export interface AuditLogQuery {
  scope: "all" | "platform" | "site"
  site_id?: number
  event_type?: string
  event_type_prefix?: string
  actor_user_id?: number
  user_id?: number
  page_id?: number
  file_id?: number
  role_id?: number
  member_user_id?: number
  created_after?: string
  created_after_inclusive?: boolean
  created_before?: string
  created_before_inclusive?: boolean
  cursor?: number
  limit?: number
}

export interface AuditEventView {
  event_id: number
  event_type: string
  created_at: string
  site_id: number | null
  page_id: number | null
  actor_user_id: number | null
  subject_user_id: number | null
  ip_address: string | null
  metadata: unknown
  metadata_redacted: boolean
  redacted_fields: string[]
}

export interface AuditLogListView {
  events: AuditEventView[]
  next_cursor: number | null
}

export interface AuditMonitorView {
  monitor_id: number
  site_id: number | null
  name: string
  query: AuditLogQuery
  created_by: number
  created_at: string
  updated_at: string
}

export async function auditLogList(
  query: AuditLogQuery,
  requestContext: RequestContext
): Promise<AuditLogListView> {
  return client.request("audit_log_list", { query }, requestContext)
}

export async function auditMonitorCreate(
  {
    name,
    query,
    ipAddress
  }: {
    name: string
    query: AuditLogQuery
    ipAddress: string
  },
  requestContext: RequestContext
): Promise<AuditMonitorView> {
  return client.request(
    "audit_monitor_create",
    { name, query, ip_address: ipAddress },
    requestContext
  )
}

export async function auditMonitorList(
  siteId: number,
  requestContext: RequestContext
): Promise<AuditMonitorView[]> {
  return client.request(
    "audit_monitor_list",
    { scope: "site", site_id: siteId },
    requestContext
  )
}

export async function auditMonitorDelete(
  monitorId: number,
  ipAddress: string,
  requestContext: RequestContext
): Promise<AuditMonitorView> {
  return client.request(
    "audit_monitor_delete",
    { monitor_id: monitorId, ip_address: ipAddress },
    requestContext
  )
}
