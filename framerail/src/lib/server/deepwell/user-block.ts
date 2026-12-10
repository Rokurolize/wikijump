import { client } from "$lib/server/deepwell"

import type { RequestContext } from "$lib/server/request-context"

export interface UserBlockStatus {
  blocked_by_me: boolean
  blocked_by_them: boolean
}

export async function userBlockSet(
  targetUserId: number,
  reason = "",
  ipAddress = "127.0.0.1",
  context: RequestContext = {}
): Promise<void> {
  await client.request(
    "user_block_set",
    { target_user_id: targetUserId, reason, ip_address: ipAddress },
    context
  )
}

export async function userBlockRemove(
  targetUserId: number,
  ipAddress = "127.0.0.1",
  context: RequestContext = {}
): Promise<boolean> {
  return client.request(
    "user_block_remove",
    { target_user_id: targetUserId, ip_address: ipAddress },
    context
  )
}

export async function userBlockStatus(
  targetUserId: number,
  context: RequestContext = {}
): Promise<UserBlockStatus> {
  return client.request("user_block_status", { target_user_id: targetUserId }, context)
}

export async function userBlockList(context: RequestContext = {}): Promise<number[]> {
  return client.request("user_block_list", {}, context)
}
