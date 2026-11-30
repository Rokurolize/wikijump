import type { RequestContext } from "../request-context"
import { client } from "$lib/server/deepwell"

export interface ModerationReviewItem {
  review_item_id: number
  created_at: string
  updated_at: string
  resolved_at: string | null
  site_id: number | null
  item_type: string
  object_type: string
  object_id: string
  filter_id: number | null
  field: string | null
  status: string
  resolution_outcome: string | null
  resolved_by: number | null
  resolution_note: string | null
  occurrence_count: number
  reporter_user_id: number | null
  report_reason: string | null
  report_body: string | null
  resolution_note_visibility: string
}

export interface ModerationReviewIncidence {
  incidence_id: number
  review_item_id: number
  created_at: string
  actor_user_id: number | null
  ip_address?: string
  filter_id: number
  severity: string
  object_type: string
  object_id: string
  field: string | null
  public_reason: string | null
  submitted_value: string
  context: unknown
}

export interface ModerationReviewListOutput {
  items: ModerationReviewItem[]
  next_cursor: number | null
}

export interface VandalismScore {
  score_id: number
  created_at: string
  site_id: number
  page_id: number
  revision_id: number
  actor_user_id: number | null
  event_type: string
  score: number
  threshold: number
  flagged: boolean
  model_version: string
  heuristic_version: string
  config_snapshot: Record<string, unknown>
  factors: Record<string, unknown>
  inputs: Record<string, unknown>
}

export interface ModerationReviewDetailOutput {
  item: ModerationReviewItem
  incidences: ModerationReviewIncidence[]
  vandalism_score?: VandalismScore | null
}

export async function moderationReviewList(
  siteId: number | undefined,
  status: string | null,
  requestContext: RequestContext = {}
): Promise<ModerationReviewListOutput> {
  return client.request(
    "moderation_review_list",
    { site_id: siteId ?? null, status, cursor: null, limit: 20 },
    requestContext
  )
}

export async function moderationReviewGet(
  reviewItemId: number,
  requestContext: RequestContext = {}
): Promise<ModerationReviewDetailOutput> {
  return client.request(
    "moderation_review_get",
    { review_item_id: reviewItemId },
    requestContext
  )
}

export async function moderationReviewResolve(
  reviewItemId: number,
  outcome: string,
  resolutionNote: string | null,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<ModerationReviewItem> {
  return client.request(
    "moderation_review_resolve",
    {
      review_item_id: reviewItemId,
      outcome,
      resolution_note: resolutionNote,
      ip_address: ipAddress
    },
    requestContext
  )
}

export interface BanSearchLookupOutput {
  status: string
  outcome: string
  public_reason: string | null
}

export async function banSearchLookup(
  siteId: number,
  user: string,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<BanSearchLookupOutput> {
  return client.request(
    "wikidot_ban_search_module",
    { site_id: siteId, user, ip_address: ipAddress },
    requestContext
  )
}
