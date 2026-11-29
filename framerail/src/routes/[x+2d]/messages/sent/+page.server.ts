import { loadMessageList } from "$lib/server/load/messages"

import type { MessageListView } from "$lib/server/deepwell/message"

export async function load({ parent, locals }) {
  const result = await loadMessageList(parent, locals, "sent")
  return { ...result, list: result.list as MessageListView }
}
