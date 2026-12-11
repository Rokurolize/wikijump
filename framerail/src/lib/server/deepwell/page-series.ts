import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export interface PageSeriesSummary {
  page_series_id: number
  site_id: number
  slug: string
  title: string
  description: string
  created_by_user_id: number
  created_at: string
  updated_at: string | null
}

export interface PageSeriesEntryView {
  page_series_entry_id: number
  page_id: number
  slug: string
  position: number
  label: string | null
}

export interface PageSeriesDetail extends PageSeriesSummary {
  entries: PageSeriesEntryView[]
}

export interface PageSeriesNavItem {
  page_id: number
  slug: string
  position: number
  label: string | null
}

export interface PageSeriesNavigation {
  page_series_id: number
  series_slug: string
  series_title: string
  position: number
  total: number
  previous: PageSeriesNavItem | null
  next: PageSeriesNavItem | null
}

export async function pageSeriesCreate(
  input: {
    siteId: number
    slug: string
    title: string
    description?: string
    createdByUserId: number
  },
  requestContext: RequestContext = {}
): Promise<PageSeriesSummary> {
  return client.request(
    "page_series_create",
    {
      site_id: input.siteId,
      slug: input.slug,
      title: input.title,
      description: input.description ?? "",
      created_by_user_id: input.createdByUserId
    },
    requestContext
  )
}

export async function pageSeriesGet(
  siteId: number,
  slug: string,
  requestContext: RequestContext = {}
): Promise<PageSeriesDetail> {
  return client.request("page_series_get", { site_id: siteId, slug }, requestContext)
}

export async function pageSeriesList(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<PageSeriesSummary[]> {
  return client.request("page_series_list", { site_id: siteId }, requestContext)
}

export async function pageSeriesAppendPage(
  input: {
    siteId: number
    pageSeriesId: number
    pageId: number
    label?: string | null
    userId: number
  },
  requestContext: RequestContext = {}
): Promise<PageSeriesDetail> {
  return client.request(
    "page_series_append_page",
    {
      site_id: input.siteId,
      page_series_id: input.pageSeriesId,
      page_id: input.pageId,
      label: input.label ?? null,
      user_id: input.userId
    },
    requestContext
  )
}

export async function pageSeriesReorder(
  siteId: number,
  pageSeriesId: number,
  orderedPageIds: number[],
  requestContext: RequestContext = {}
): Promise<PageSeriesDetail> {
  return client.request(
    "page_series_reorder",
    {
      site_id: siteId,
      page_series_id: pageSeriesId,
      ordered_page_ids: orderedPageIds
    },
    requestContext
  )
}

export async function pageSeriesRemovePage(
  siteId: number,
  pageSeriesId: number,
  pageId: number,
  requestContext: RequestContext = {}
): Promise<PageSeriesDetail> {
  return client.request(
    "page_series_remove_page",
    { site_id: siteId, page_series_id: pageSeriesId, page_id: pageId },
    requestContext
  )
}

export async function pageSeriesNavigation(
  siteId: number,
  pageId: number,
  requestContext: RequestContext = {}
): Promise<PageSeriesNavigation[]> {
  return client.request(
    "page_series_navigation",
    { site_id: siteId, page_id: pageId },
    requestContext
  )
}

export async function pageSeriesDelete(
  siteId: number,
  pageSeriesId: number,
  requestContext: RequestContext = {}
): Promise<boolean> {
  return client.request(
    "page_series_delete",
    { site_id: siteId, page_series_id: pageSeriesId },
    requestContext
  )
}
