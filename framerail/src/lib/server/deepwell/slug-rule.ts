import type { RequestContext } from "../request-context"
import { client } from "$lib/server/deepwell"

export type SlugRuleKind = "blacklist" | "whitelist"

export interface SlugRule {
  slug_rule_id: number
  site_id: number
  kind: SlugRuleKind
  pattern: string
  note: string | null
  created_by: number
  created_at: string
  deleted_at: string | null
}

export interface SlugRuleListOutput {
  rules: SlugRule[]
}

export async function slugRuleList(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<SlugRuleListOutput> {
  return client.request("slug_rule_list", { site_id: siteId }, requestContext)
}

export async function slugRuleCreate(
  siteId: number,
  kind: SlugRuleKind,
  pattern: string,
  note: string | null,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<SlugRule> {
  return client.request(
    "slug_rule_create",
    {
      site_id: siteId,
      kind,
      pattern,
      note,
      ip_address: ipAddress
    },
    requestContext
  )
}

export async function slugRuleDelete(
  slugRuleId: number,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<SlugRule> {
  return client.request(
    "slug_rule_delete",
    { slug_rule_id: slugRuleId, ip_address: ipAddress },
    requestContext
  )
}
