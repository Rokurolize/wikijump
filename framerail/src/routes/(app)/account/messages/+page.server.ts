import {
  loadAccountMessages,
  messageSaveDraftAction,
  messageSendDraftAction
} from "$lib/server/load/messages"

export async function load({ parent }) {
  return loadAccountMessages(parent)
}

export const actions = {
  save: messageSaveDraftAction,
  send: messageSendDraftAction
}
