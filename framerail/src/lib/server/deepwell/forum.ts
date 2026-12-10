import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"
import type { WikidotForumFeedKind, WikidotForumFeedOutput } from "../forum-feed"

export interface WikidotForumModuleOutput {
  status: string
  body: string
  thread_id?: number
  js_include: string[]
}

export type StaffPostReplyStatus = "open" | "protected" | "closed"

export interface ForumPostCreateInput {
  siteId: number
  threadId: number
  parentPostId: number | null
  title: string
  source: string
  guestName?: string
  guestEmailMd5?: string
  isStaffPost?: boolean
  staffReplyStatus?: StaffPostReplyStatus
}

export interface CollapsibleRecommendation {
  word_count: number
  word_limit: number | null
  has_collapsible: boolean
  recommend_collapsible: boolean
}

export interface SetPinnedAuthorPostOutput {
  forum_thread_id: number
  pinned_author_post_id: number | null
}

export interface ForumPostCreateOutput {
  forum_post_id: number
  collapsible_recommendation?: CollapsibleRecommendation
}

export interface ForumPostSourceOutput {
  forum_post_id: number
  revision_id: number
  title: string
  content: string | null
}

export interface ForumThreadBacklinkEntry {
  page_id: number
  slug: string
  title: string
}

export interface GetForumThreadBacklinksOutput {
  forum_thread_id: number
  pages: ForumThreadBacklinkEntry[]
}

export async function forumThreadBacklinks(
  siteId: number,
  forumThreadId: number,
  requestContext: RequestContext = {}
): Promise<GetForumThreadBacklinksOutput> {
  return client.request(
    "forum_thread_backlinks",
    {
      site_id: siteId,
      forum_thread_id: forumThreadId
    },
    requestContext
  )
}

export async function forumPostSourceGet(
  siteId: number,
  forumPostId: number,
  requestContext: RequestContext = {}
): Promise<ForumPostSourceOutput | null> {
  return client.request(
    "forum_post_source_get",
    {
      site_id: siteId,
      forum_post_id: forumPostId
    },
    requestContext
  )
}

export async function forumPostCreate(
  input: ForumPostCreateInput,
  requestContext: RequestContext = {}
): Promise<ForumPostCreateOutput> {
  return client.request(
    "forum_post_create",
    {
      site_id: input.siteId,
      forum_thread_id: input.threadId,
      parent_post_id: input.parentPostId,
      title: input.title,
      wikitext: input.source,
      guest_name: input.guestName,
      guest_email_md5: input.guestEmailMd5,
      is_staff_post: input.isStaffPost ?? false,
      staff_reply_status: input.staffReplyStatus ?? "open"
    },
    requestContext
  )
}

export async function forumPostSetStaffStatus(
  input: {
    siteId: number
    forumPostId: number
    isStaffPost: boolean
    staffReplyStatus?: StaffPostReplyStatus
  },
  requestContext: RequestContext = {}
): Promise<{
  forum_post_id: number
  is_staff_post: boolean
  staff_reply_status: StaffPostReplyStatus
}> {
  return client.request(
    "forum_post_set_staff_status",
    {
      site_id: input.siteId,
      forum_post_id: input.forumPostId,
      is_staff_post: input.isStaffPost,
      staff_reply_status: input.staffReplyStatus ?? "open"
    },
    requestContext
  )
}

export async function wikidotForumModule(
  siteId: number,
  moduleName: string,
  parameters: Record<string, string>,
  requestContext: RequestContext = {}
): Promise<WikidotForumModuleOutput> {
  return client.request(
    "wikidot_forum_module",
    {
      site_id: siteId,
      module_name: moduleName,
      parameters
    },
    requestContext
  )
}

export interface WikidotForumFeedScope {
  categoryId?: number
  threadId?: number
}

export async function wikidotForumFeed(
  siteId: number,
  kind: WikidotForumFeedKind,
  requestContext: RequestContext = {},
  scope: WikidotForumFeedScope = {}
): Promise<WikidotForumFeedOutput | null> {
  return client.request(
    "wikidot_forum_feed",
    {
      site_id: siteId,
      kind,
      category_id: scope.categoryId,
      thread_id: scope.threadId
    },
    requestContext
  )
}

export interface ForumTierLockModel {
  forum_category_lock_id?: number
  forum_group_lock_id?: number
  reason: string
  lock_type: string
  expires_at?: string | null
}

export interface ForumCategoryWithLock {
  forum_category_id: number
  forum_group_id: number
  name: string
  description: string
  sort_index: number
  active_lock: ForumTierLockModel | null
}

export interface ForumGroupWithLocks {
  forum_group_id: number
  name: string
  description: string
  sort_index: number
  visible: boolean
  active_lock: ForumTierLockModel | null
  categories: ForumCategoryWithLock[]
}

export async function forumStructureGet(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<ForumGroupWithLocks[]> {
  return client.request("forum_structure_get", { site_id: siteId }, requestContext)
}

export async function forumCategoryLockCreate(
  input: {
    siteId: number
    forumCategoryId: number
    reason: string
    lockType: string
    ipAddress: string
  },
  requestContext: RequestContext = {}
): Promise<ForumTierLockModel> {
  return client.request(
    "forum_category_lock_create",
    {
      forum_category_id: input.forumCategoryId,
      reason: input.reason,
      lock_type: input.lockType,
      from_wikidot: false,
      ip_address: input.ipAddress
    },
    requestContext
  )
}

export async function forumCategoryLockRemove(
  input: { siteId: number; forumCategoryId: number; ipAddress: string },
  requestContext: RequestContext = {}
): Promise<ForumTierLockModel | null> {
  return client.request(
    "forum_category_lock_remove",
    {
      forum_category_id: input.forumCategoryId,
      ip_address: input.ipAddress
    },
    requestContext
  )
}

export async function forumGroupLockCreate(
  input: {
    siteId: number
    forumGroupId: number
    reason: string
    lockType: string
    ipAddress: string
  },
  requestContext: RequestContext = {}
): Promise<ForumTierLockModel> {
  return client.request(
    "forum_group_lock_create",
    {
      forum_group_id: input.forumGroupId,
      reason: input.reason,
      lock_type: input.lockType,
      from_wikidot: false,
      ip_address: input.ipAddress
    },
    requestContext
  )
}

export async function forumGroupLockRemove(
  input: { siteId: number; forumGroupId: number; ipAddress: string },
  requestContext: RequestContext = {}
): Promise<ForumTierLockModel | null> {
  return client.request(
    "forum_group_lock_remove",
    {
      forum_group_id: input.forumGroupId,
      ip_address: input.ipAddress
    },
    requestContext
  )
}

export type NecropostStatus = "none" | "warn" | "warn_override" | "blocked"

export interface NecropostCheckOutput {
  status: NecropostStatus
  threshold_days: number | null
  days_since_last_post: number | null
  last_post_at: string | null
}

export async function forumThreadNecropostCheck(
  siteId: number,
  forumThreadId: number,
  requestContext: RequestContext = {}
): Promise<NecropostCheckOutput> {
  return client.request(
    "forum_thread_necropost_check",
    {
      site_id: siteId,
      forum_thread_id: forumThreadId
    },
    requestContext
  )
}

export async function forumPostDelete(
  siteId: number,
  forumPostId: number,
  requestContext: RequestContext = {}
): Promise<{ forum_post_id: number; deleted_at: string | null }> {
  return client.request(
    "forum_post_delete",
    {
      site_id: siteId,
      forum_post_id: forumPostId
    },
    requestContext
  )
}

export type ForumThreadOrder =
  | "updated_at_desc"
  | "updated_at_asc"
  | "created_at_desc"
  | "created_at_asc"
  | "title_asc"
  | "title_desc"
  | "post_count_desc"
  | "post_count_asc"
  | "sticky_updated_at_desc"

export interface ForumThreadSummary {
  forum_thread_id: number
  forum_category_id: number
  forum_group_id: number
  site_id: number
  category_name: string
  group_name: string
  page_id: number | null
  created_by: number
  created_at: string
  updated_at: string | null
  title: string
  description: string
  sticky: boolean
  post_count: number
}

export interface ListSiteForumThreadsOutput {
  threads: ForumThreadSummary[]
  total_count: number
}

export async function forumPostSetPinnedAuthor(
  input: {
    siteId: number
    forumThreadId: number
    forumPostId: number | null
    ipAddress: string
  },
  requestContext: RequestContext = {}
): Promise<SetPinnedAuthorPostOutput> {
  return client.request(
    "forum_post_set_pinned_author",
    {
      site_id: input.siteId,
      forum_thread_id: input.forumThreadId,
      forum_post_id: input.forumPostId,
      ip_address: input.ipAddress
    },
    requestContext
  )
}

export async function forumPostCheckCollapsible(
  siteId: number,
  wikitext: string,
  requestContext: RequestContext = {}
): Promise<CollapsibleRecommendation> {
  return client.request(
    "forum_post_check_collapsible",
    {
      site_id: siteId,
      wikitext
    },
    requestContext
  )
}

export async function forumThreadList(
  input: {
    siteId: number
    categoryIds?: number[]
    excludeCategoryIds?: number[]
    createdBy?: number
    sticky?: boolean
    hasPage?: boolean
    order?: ForumThreadOrder
    limit?: number
    offset?: number
    includeHiddenGroups?: boolean
  },
  requestContext: RequestContext = {}
): Promise<ListSiteForumThreadsOutput> {
  return client.request(
    "forum_thread_list",
    {
      site_id: input.siteId,
      category_ids: input.categoryIds,
      exclude_category_ids: input.excludeCategoryIds,
      created_by: input.createdBy,
      sticky: input.sticky,
      has_page: input.hasPage,
      order: input.order,
      limit: input.limit,
      offset: input.offset,
      include_hidden_groups: input.includeHiddenGroups
    },
    requestContext
  )
}
