import { voteListUser } from "$lib/server/deepwell/vote"

import type { UserVoteHistoryEntry } from "$lib/server/deepwell/vote"
import type { RequestContext } from "$lib/server/request-context"

export const USER_VOTE_HISTORY_PER_PAGE = 50

export interface UserVoteHistoryPage {
  entries: UserVoteHistoryEntry[]
  total: number
  page: number
  perPage: number
  pageCount: number
  path: string
  hasPrevious: boolean
  hasNext: boolean
}

export function parseUserVoteHistoryPage(searchParams: URLSearchParams): number {
  const value = Number(searchParams.get("votesPage") ?? "1")
  return Number.isSafeInteger(value) && value > 0 ? value : 1
}

export async function loadUserVoteHistory(
  siteId: number,
  userId: number,
  requestUrlString: string,
  requestContext: RequestContext
): Promise<UserVoteHistoryPage> {
  const requestUrl = new URL(requestUrlString)
  const page = parseUserVoteHistoryPage(requestUrl.searchParams)
  const offset = (page - 1) * USER_VOTE_HISTORY_PER_PAGE
  const history = await voteListUser(
    siteId,
    userId,
    offset,
    USER_VOTE_HISTORY_PER_PAGE,
    requestContext
  )
  const pageCount = Math.max(1, Math.ceil(history.total / USER_VOTE_HISTORY_PER_PAGE))

  return {
    entries: history.votes,
    total: history.total,
    page,
    perPage: USER_VOTE_HISTORY_PER_PAGE,
    pageCount,
    path: requestUrl.pathname,
    hasPrevious: page > 1,
    hasNext: page < pageCount
  }
}
