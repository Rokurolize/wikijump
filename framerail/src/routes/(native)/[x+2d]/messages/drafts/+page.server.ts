import { loadMessageList } from "$lib/server/load/messages"

import type { MessageDraftListView } from "$lib/server/deepwell/message"

export async function load({ parent, locals, url }) {
  const result = await loadMessageList(parent, locals, "drafts", url)
  return { ...result, list: result.list as MessageDraftListView }
}
