import {
  loadMessageDraft,
  messageDeleteDraftAction,
  messageSaveDraftAction,
  messageSendDraftAction
} from "$lib/server/load/messages"

export async function load({ parent, locals, params }) {
  return loadMessageDraft(parent, locals, params.draftId)
}

export const actions = {
  save: messageSaveDraftAction,
  send: messageSendDraftAction,
  delete: messageDeleteDraftAction
}
