import { client } from "$lib/server/deepwell"

import type { RequestContext } from "../../request-context"

export interface UserContentWarningTagPreference {
  tag: string
  mode: "warn" | "hide"
  created_at: string
  updated_at: string
}

export async function userContentWarningTagsGet(
  requestContext: RequestContext
): Promise<UserContentWarningTagPreference[]> {
  return client.request("user_content_warning_tags_get", {}, requestContext)
}

export async function userContentWarningTagSet(
  tag: string,
  mode: "warn" | "hide",
  requestContext: RequestContext
): Promise<UserContentWarningTagPreference> {
  return client.request("user_content_warning_tag_set", { tag, mode }, requestContext)
}

export async function userContentWarningTagDelete(
  tag: string,
  requestContext: RequestContext
): Promise<boolean> {
  return client.request("user_content_warning_tag_delete", { tag }, requestContext)
}
