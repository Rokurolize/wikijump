import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../../request-context"

export interface UsernameChangeRecord {
  history_id: number
  user_id: number
  previous_name: string
  previous_slug: string
  new_name: string
  new_slug: string
  changed_by: number
  changed_at: string
}

export type UsernameResolution =
  | { status: "current"; user_id: number; name: string; slug: string }
  | {
      status: "renamed"
      user_id: number
      current_name: string
      current_slug: string
      matched_previous_name: string
      matched_previous_slug: string
      changed_at: string | null
    }
  | {
      status: "deleted"
      user_id: number
      last_known_name: string
      last_known_slug: string
      deleted_at: string | null
    }
  | { status: "not_found"; queried_slug: string }

export async function userUsernameHistory(
  user: number | string,
  requestContext: RequestContext = {}
): Promise<UsernameChangeRecord[]> {
  return client.request("user_username_history", { user }, requestContext)
}

export async function userResolveUsername(
  username: string,
  requestContext: RequestContext = {}
): Promise<UsernameResolution> {
  return client.request("user_resolve_username", { username }, requestContext)
}
