import { client } from "$lib/server/deepwell"
import type { RequestContext } from "../request-context"

export type PageTranslationKind = "translation" | "adaptation" | "mirror"

export interface PageTranslationMetadata {
  kind?: PageTranslationKind
  language?: string | null
  source_revision_number?: number | null
  note?: string | null
}

export interface PageTranslationEntry {
  page_id: number
  site_id: number
  site_slug: string
  site_name: string
  site_locale: string
  language: string
  page_slug: string
  page_title: string
  url: string
  is_original: boolean
  metadata?: PageTranslationMetadata | null
}

export interface PageTranslationGroup {
  queried_page_id: number
  original: PageTranslationEntry | null
  translations: PageTranslationEntry[]
}

export async function pageTranslationGet(
  input: { siteId: number; pageSlug?: string; pageId?: number },
  requestContext: RequestContext
): Promise<PageTranslationGroup> {
  const page = input.pageId !== undefined ? input.pageId : input.pageSlug
  return (await client.request(
    "page_translation_get",
    { site_id: input.siteId, page },
    requestContext
  )) as PageTranslationGroup
}

export async function pageTranslationSet(
  input: {
    siteId: number
    page: number | string
    originalSiteId: number
    originalPage: number | string
    updatedBy: number
    metadata?: PageTranslationMetadata
  },
  requestContext: RequestContext
): Promise<PageTranslationGroup> {
  return (await client.request(
    "page_translation_set",
    {
      site_id: input.siteId,
      page: input.page,
      original_site_id: input.originalSiteId,
      original_page: input.originalPage,
      updated_by: input.updatedBy,
      metadata: input.metadata ?? {}
    },
    requestContext
  )) as PageTranslationGroup
}

export async function pageTranslationRemove(
  input: { siteId: number; page: number | string; removedBy: number },
  requestContext: RequestContext
): Promise<boolean> {
  return (await client.request(
    "page_translation_remove",
    {
      site_id: input.siteId,
      page: input.page,
      removed_by: input.removedBy
    },
    requestContext
  )) as boolean
}
