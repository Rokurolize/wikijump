import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export type PagePullRequestStatus = "open" | "merged" | "rejected" | "closed"

export interface PageRevisionDiffLine {
  kind: "added" | "removed" | "unchanged"
  text: string
}

export interface PagePullRequestSummary {
  page_pull_request_id: number
  site_id: number
  page_id: number
  author_user_id: number
  base_revision_id: number
  title: string
  description: string
  status: PagePullRequestStatus
  reviewer_user_id: number | null
  review_note: string | null
  merged_revision_id: number | null
  discussion_thread_id: number | null
  created_at: string
  updated_at: string | null
  resolved_at: string | null
}

export interface PagePullRequestDetail extends PagePullRequestSummary {
  proposed_title: string
  proposed_wikitext: string
  proposed_comments: string
  diff: PageRevisionDiffLine[]
}

export async function pagePullRequestCreate(
  input: {
    siteId: number
    pageId: number
    authorUserId: number
    title: string
    description?: string
    proposedTitle: string
    proposedWikitext: string
    proposedComments?: string
    discussionThreadId?: number | null
  },
  requestContext: RequestContext = {}
): Promise<PagePullRequestDetail> {
  return client.request(
    "page_pull_request_create",
    {
      site_id: input.siteId,
      page_id: input.pageId,
      author_user_id: input.authorUserId,
      title: input.title,
      description: input.description ?? "",
      proposed_title: input.proposedTitle,
      proposed_wikitext: input.proposedWikitext,
      proposed_comments: input.proposedComments ?? "",
      discussion_thread_id: input.discussionThreadId ?? null
    },
    requestContext
  )
}

export async function pagePullRequestGet(
  siteId: number,
  pagePullRequestId: number,
  requestContext: RequestContext = {}
): Promise<PagePullRequestDetail> {
  return client.request(
    "page_pull_request_get",
    { site_id: siteId, page_pull_request_id: pagePullRequestId },
    requestContext
  )
}

export async function pagePullRequestList(
  input: {
    siteId: number
    pageId?: number
    authorUserId?: number
    status?: PagePullRequestStatus
    limit?: number
    offset?: number
  },
  requestContext: RequestContext = {}
): Promise<PagePullRequestSummary[]> {
  return client.request(
    "page_pull_request_list",
    {
      site_id: input.siteId,
      page_id: input.pageId,
      author_user_id: input.authorUserId,
      status: input.status,
      limit: input.limit,
      offset: input.offset
    },
    requestContext
  )
}

export async function pagePullRequestMerge(
  input: {
    siteId: number
    pagePullRequestId: number
    reviewerUserId: number
    reviewNote?: string | null
    ipAddress: string
  },
  requestContext: RequestContext = {}
): Promise<PagePullRequestSummary> {
  return client.request(
    "page_pull_request_merge",
    {
      site_id: input.siteId,
      page_pull_request_id: input.pagePullRequestId,
      reviewer_user_id: input.reviewerUserId,
      review_note: input.reviewNote ?? null,
      ip_address: input.ipAddress
    },
    requestContext
  )
}

export async function pagePullRequestReject(
  input: {
    siteId: number
    pagePullRequestId: number
    reviewerUserId: number
    reviewNote?: string | null
  },
  requestContext: RequestContext = {}
): Promise<PagePullRequestSummary> {
  return client.request(
    "page_pull_request_reject",
    {
      site_id: input.siteId,
      page_pull_request_id: input.pagePullRequestId,
      reviewer_user_id: input.reviewerUserId,
      review_note: input.reviewNote ?? null
    },
    requestContext
  )
}

export async function pagePullRequestClose(
  siteId: number,
  pagePullRequestId: number,
  actorUserId: number,
  requestContext: RequestContext = {}
): Promise<PagePullRequestSummary> {
  return client.request(
    "page_pull_request_close",
    {
      site_id: siteId,
      page_pull_request_id: pagePullRequestId,
      actor_user_id: actorUserId
    },
    requestContext
  )
}
