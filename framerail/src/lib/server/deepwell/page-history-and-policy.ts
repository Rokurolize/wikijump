import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"
import type { PagePullRequestDetail } from "./page-pull-request"

export type PageVisibilityPolicy =
  "default" | "members-only" | "author-or-staff" | "staff-only" | "unlisted"

export interface PageRevisionBlameLine {
  line_number: number
  text: string
  revision_id: number
  revision_number: number
  user_id: number
  created_at: string
  comments: string
}

export interface PageRevisionBlameOutput {
  site_id: number
  page_id: number
  revision_id: number
  revision_number: number
  lines: PageRevisionBlameLine[]
}

export interface UserPageHistoryEntry {
  page_id: number
  site_id: number
  slug: string
  title: string
  created_at: string
  deleted_at: string | null
  is_deleted: boolean
  link_valid: boolean
}

export interface UserPageHistoryOutput {
  user_id: number
  total_count: number
  entries: UserPageHistoryEntry[]
}

export interface PageDraftDetail {
  page_draft_id: number
  site_id: number
  page_id: number | null
  user_id: number
  slug: string
  title: string
  author_note: string
  is_suggestion: boolean
  created_at: string
  updated_at: string | null
  expires_at: string | null
  is_expired: boolean
}

export async function pageRevisionBlame(
  siteId: number,
  pageId: number,
  revisionNumber?: number,
  requestContext: RequestContext = {}
): Promise<PageRevisionBlameOutput | null> {
  return client.request(
    "page_revision_blame",
    {
      site_id: siteId,
      page_id: pageId,
      revision_number: revisionNumber
    },
    requestContext
  )
}

export async function pageCheckEmptyPolicy(
  input: {
    siteId: number
    pageId?: number | null
    userId: number
    wikitext: string
    confirmEmpty?: boolean
  },
  requestContext: RequestContext = {}
): Promise<boolean> {
  return client.request(
    "page_check_empty_policy",
    {
      site_id: input.siteId,
      page_id: input.pageId ?? null,
      user_id: input.userId,
      wikitext: input.wikitext,
      confirm_empty: input.confirmEmpty ?? false
    },
    requestContext
  )
}

export async function userPageHistory(
  input: {
    userId: number
    siteId?: number
    includeDeleted?: boolean
    limit?: number
    offset?: number
  },
  requestContext: RequestContext = {}
): Promise<UserPageHistoryOutput> {
  return client.request(
    "user_page_history",
    {
      user_id: input.userId,
      site_id: input.siteId,
      include_deleted: input.includeDeleted ?? true,
      limit: input.limit,
      offset: input.offset
    },
    requestContext
  )
}

export async function pageDraftListUser(
  siteId: number,
  userId: number,
  includeExpired = false,
  requestContext: RequestContext = {}
): Promise<PageDraftDetail[]> {
  return client.request(
    "page_draft_list_user",
    { site_id: siteId, user_id: userId, include_expired: includeExpired },
    requestContext
  )
}

export async function pageDraftDiscard(
  input: {
    siteId: number
    userId: number
    pageId: number | null
    slug: string
    confirmDiscard?: boolean
  },
  requestContext: RequestContext = {}
): Promise<boolean> {
  return client.request(
    "page_draft_discard",
    {
      site_id: input.siteId,
      user_id: input.userId,
      page_id: input.pageId,
      slug: input.slug,
      confirm_discard: input.confirmDiscard ?? false
    },
    requestContext
  )
}

export async function pageDraftConvertToPullRequest(
  input: {
    siteId: number
    userId: number
    pageId: number
    slug: string
    title: string
    description?: string
    discussionThreadId?: number | null
    removeDraft?: boolean
  },
  requestContext: RequestContext = {}
): Promise<PagePullRequestDetail> {
  return client.request(
    "page_draft_convert_to_pull_request",
    {
      site_id: input.siteId,
      user_id: input.userId,
      page_id: input.pageId,
      slug: input.slug,
      title: input.title,
      description: input.description ?? "",
      discussion_thread_id: input.discussionThreadId ?? null,
      remove_draft: input.removeDraft ?? true
    },
    requestContext
  )
}

export async function pageSetVisibilityPolicy(
  input: {
    siteId: number
    pageId: number
    visibilityPolicy: PageVisibilityPolicy
    userId: number
    ipAddress: string
  },
  requestContext: RequestContext = {}
): Promise<PageVisibilityPolicy> {
  return client.request(
    "page_set_visibility_policy",
    {
      site_id: input.siteId,
      page_id: input.pageId,
      visibility_policy: input.visibilityPolicy,
      user_id: input.userId,
      ip_address: input.ipAddress
    },
    requestContext
  )
}
