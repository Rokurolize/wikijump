import { client } from "$lib/server/deepwell"
import { NEW_SITE_DEFAULT_LICENSE } from "$lib/server/load/page/page-newsite-validation"
import { canonicalSitemapOrigin } from "$lib/server/sitemap"

import type { RequestContext } from "$lib/server/request-context"

export interface NewSiteCreateInput {
  slug: string
  name: string
  tagline: string
  locale: string
  access_policy: string
}

export interface NewSiteCreateOutcome {
  site_id: number
  site_user_id: number
  slug: string
}

export interface SiteCostRates {
  storage_usd_per_gib_month?: number
  bandwidth_usd_per_gib?: number
  base_monthly_usd?: number
}

export interface SiteStorageBreakdown {
  active_file_count: number
  active_file_bytes: number
  total_file_revision_count: number
  total_file_revision_bytes: number
  active_page_count: number
  page_revision_count: number
  page_text_bytes: number
  total_storage_bytes: number
  total_storage_gib: number
}

export interface SiteCostEstimate {
  site_id: number
  site_slug: string
  storage: SiteStorageBreakdown
  monthly_bandwidth_bytes: number
  monthly_bandwidth_gib: number
  bandwidth_is_estimated: boolean
  rates: Required<SiteCostRates>
  estimated_storage_monthly_usd: number
  estimated_bandwidth_monthly_usd: number
  estimated_total_monthly_usd: number
  estimated_annual_usd: number
  platform_storage_share: number
}

export async function siteOrigin(
  siteId: number,
  context: RequestContext = {}
): Promise<string> {
  const authority: string = await client.request("site_domain", [siteId], context)
  return canonicalSitemapOrigin(authority)
}

export async function siteCreate(
  input: NewSiteCreateInput,
  ipAddress: string,
  context: RequestContext = {}
): Promise<NewSiteCreateOutcome> {
  return client.request(
    "site_create",
    {
      slug: input.slug,
      name: input.name,
      tagline: input.tagline,
      description: "",
      default_page: null,
      layout: null,
      license: NEW_SITE_DEFAULT_LICENSE,
      locale: input.locale,
      ip_address: ipAddress,
      access_policy: input.access_policy
    },
    context
  )
}

export async function siteCostEstimate(
  site: number | string,
  options: {
    monthlyBandwidthBytes?: number
    rates?: SiteCostRates
  } = {},
  context: RequestContext = {}
): Promise<SiteCostEstimate> {
  return client.request(
    "site_cost_estimate",
    {
      site,
      ...(options.monthlyBandwidthBytes !== undefined
        ? { monthly_bandwidth_bytes: options.monthlyBandwidthBytes }
        : {}),
      ...(options.rates !== undefined ? { rates: options.rates } : {})
    },
    context
  )
}
