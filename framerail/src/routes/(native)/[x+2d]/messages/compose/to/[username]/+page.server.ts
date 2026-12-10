import {
  loadComposeMessageByUsername,
  messageSaveDraftAction,
  messageSendDraftAction
} from "$lib/server/load/messages"

export async function load({ parent, locals, params }) {
  return loadComposeMessageByUsername(parent, locals, params.username)
}

export const actions = {
  save: messageSaveDraftAction,
  send: messageSendDraftAction
}
