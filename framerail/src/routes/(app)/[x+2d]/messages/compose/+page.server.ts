import {
  loadComposeMessage,
  messageSaveDraftAction,
  messageSendDraftAction
} from "$lib/server/load/messages"

export async function load({ parent, locals, url }) {
  return loadComposeMessage(parent, locals, url)
}

export const actions = {
  save: messageSaveDraftAction,
  send: messageSendDraftAction
}
