import {
  loadMessageList,
  messageMarkReadAction,
  messageMarkUnreadAction,
  siteBlockCreateAction,
  siteBlockRemoveAction
} from "$lib/server/load/messages"

import type { MessageListView } from "$lib/server/deepwell/message"

export async function load({ parent, locals, url }) {
  const result = await loadMessageList(parent, locals, "inbox", url)
  return { ...result, list: result.list as MessageListView }
}

export const actions = {
  markRead: messageMarkReadAction,
  markUnread: messageMarkUnreadAction,
  blockSite: siteBlockCreateAction,
  unblockSite: siteBlockRemoveAction
}
