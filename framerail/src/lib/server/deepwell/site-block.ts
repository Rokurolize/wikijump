import { client } from "$lib/server/deepwell"

import type { TranslateKeys } from "$lib/types"
import type { RequestContext } from "../request-context"

export interface SiteBlockSite {
  site_id: number
  name: string
  slug: string
}

export interface SiteBlock {
  relation_id: number
  created_at: string
  site: SiteBlockSite
}

export interface SiteBlockListView {
  blocks: SiteBlock[]
}

export async function siteBlockCreate(
  site: string,
  requestContext: RequestContext
): Promise<SiteBlock> {
  return client.request("site_block_create", { site }, requestContext)
}

export async function siteBlockRemove(
  relationId: number,
  requestContext: RequestContext
): Promise<boolean> {
  return client.request("site_block_remove", { relation_id: relationId }, requestContext)
}

export async function siteBlockList(
  requestContext: RequestContext
): Promise<SiteBlockListView> {
  return client.request("site_block_list", {}, requestContext)
}

export function siteBlockKeys(): TranslateKeys {
  return {
    "site-blocks.heading": {},
    "site-blocks.description": {},
    "site-blocks.site-label": {},
    "site-blocks.site-help": {},
    "site-blocks.block": {},
    "site-blocks.unblock": {},
    "site-blocks.empty": {},
    "site-blocks.blocked": {},
    "site-blocks.unblocked": {},
    "site-blocks.error": {},
    "site-blocks.error-site": {},
    "site-blocks.error-member": {}
  }
}
