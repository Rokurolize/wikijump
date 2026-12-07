import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../request-context"

export interface UserVoteHistoryEntry {
  page_vote_id: number
  page_id: number
  page_slug: string
  page_title: string
  rating_system: "points" | "stars"
  value: number
  created_at: string
}

export interface UserVoteHistory {
  votes: UserVoteHistoryEntry[]
  total: number
}

export async function voteListUser(
  siteId: number,
  userId: number,
  offset: number,
  limit: number,
  requestContext: RequestContext
): Promise<UserVoteHistory> {
  return client.request(
    "vote_list_user",
    {
      site_id: siteId,
      user_id: userId,
      offset,
      limit
    },
    requestContext
  )
}
