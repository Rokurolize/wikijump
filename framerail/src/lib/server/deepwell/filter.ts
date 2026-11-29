import type { RequestContext } from "../request-context"
import { client } from "$lib/server/deepwell"

export type FilterType = "User" | "Email" | "Page" | "File" | "Forum" | "Message"
export type FilterMatchKind = "regex" | "substring"
export type FilterSeverity = "block" | "flag"

export interface FilterRule {
  filter_id: number
  regex: string
  description: string | null
  site_id: number | null
  affects_user: boolean
  affects_email: boolean
  affects_page: boolean
  affects_file: boolean
  affects_forum: boolean
  affects_message: boolean
  match_kind: FilterMatchKind
  severity: FilterSeverity
  public_reason: string | null
  created_at: string
  updated_at: string | null
  deleted_at: string | null
}

export interface FilterListOutput {
  filters: FilterRule[]
  next_cursor: number | null
}

export async function filterList(
  siteId: number | null | undefined,
  filterType?: FilterType,
  deleted?: boolean,
  cursor?: number,
  limit = 100,
  requestContext: RequestContext = {}
): Promise<FilterListOutput> {
  return client.request(
    "filter_list",
    {
      site_id: siteId ?? null,
      filter_type: filterType ?? null,
      deleted: deleted ?? null,
      cursor: cursor ?? null,
      limit
    },
    requestContext
  )
}

export interface FilterRuleValues {
  affects_user: boolean
  affects_email: boolean
  affects_page: boolean
  affects_file: boolean
  affects_forum: boolean
  affects_message: boolean
  match_kind: FilterMatchKind
  severity: FilterSeverity
  public_reason: string | null
  case_sensitive: boolean
  regex: string
  description: string
}

export function filterValues(
  regex: string,
  description: string,
  filterTypes: FilterType[],
  caseSensitive: boolean,
  matchKind: FilterMatchKind,
  severity: FilterSeverity,
  publicReason: string | null
): FilterRuleValues {
  return {
    affects_user: filterTypes.includes("User"),
    affects_email: filterTypes.includes("Email"),
    affects_page: filterTypes.includes("Page"),
    affects_file: filterTypes.includes("File"),
    affects_forum: filterTypes.includes("Forum"),
    affects_message: filterTypes.includes("Message"),
    match_kind: matchKind,
    severity,
    public_reason: publicReason,
    case_sensitive: caseSensitive,
    regex,
    description
  }
}

export async function filterCreate(
  siteId: number | null,
  values: FilterRuleValues,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<FilterRule> {
  return client.request(
    "filter_create",
    {
      site_id: siteId,
      ...values,
      ip_address: ipAddress
    },
    requestContext
  )
}

export async function filterUpdate(
  filterId: number,
  values: FilterRuleValues,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<FilterRule> {
  return client.request(
    "filter_update",
    {
      filter_id: filterId,
      ...values,
      ip_address: ipAddress
    },
    requestContext
  )
}

export async function filterDelete(
  filterId: number,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<FilterRule> {
  return client.request(
    "filter_delete",
    { filter_id: filterId, ip_address: ipAddress },
    requestContext
  )
}

export async function filterRestore(
  filterId: number,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<FilterRule> {
  return client.request(
    "filter_restore",
    { filter_id: filterId, ip_address: ipAddress },
    requestContext
  )
}
