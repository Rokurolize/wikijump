import type { PageStylesheetLink } from "$lib/generated-page-styles"

import type { PageModel, PageOptions, PageRevisionModel, ThemeSetting } from "$lib/types"
import type {
  PageMetaTagView,
  PreloadData,
  WikidotPageSnapshotView
} from "$lib/server/deepwell/views"
import type { RequestContext } from "$lib/server/request-context"
import type { buildWikidotRequestInfo } from "$lib/server/wikidot-request-info"
import type { Locales } from "./types"

declare global {
  declare namespace App {
    interface PageData extends PreloadData {
      page?: PageModel
      options?: PageOptions
      wikitext?: string
      internationalization?: Partial<Locales>
      compiled_body_html?: string
      compiled_body_styles?: string[]
      compiled_top_bar_html?: string | null
      compiled_side_bar_html?: string | null
      page_revision?: PageRevisionModel
      view?:
        | "found"
        | "missing"
        | "permissions"
        | "user_found"
        | "user_missing"
        | "site_found"
        | "admin_permissions"
      wikidot_snapshot?: WikidotPageSnapshotView | null
      theme?: ThemeSetting
      theme_previewer_no_ui?: boolean
      theme_previewer_blank?: boolean
      theme_previewer_url?: string | null
      compiled_stylesheet_links?: PageStylesheetLink[]
      manage_site_takeover?: boolean
      site_file_presence?: string[]
      meta_tags?: PageMetaTagView[]
      forumCategoryTitle?: string
      forumThreadTitle?: string
    }

    interface Error extends Partial<PageData> {
      status: number
      message?: string
      html?: string
    }
    interface Locals {
      requestContext: RequestContext
      siteLocale?: string
      wikidotDocument?: boolean
      wikidotRequestInfo?: ReturnType<typeof buildWikidotRequestInfo>
      anonymousArticleResponseCacheMetadata?: {
        siteId: number
        siteSlug: string
        requestHost: string
        requestLocales: string[]
        backendLocales: string[]
        deepwellArticlePageCacheKey: string
        publicContentFence: string
        permissionFence: string
      }
    }
  }
}
