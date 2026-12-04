import { loadMessageRecord } from "$lib/server/load/messages"

export async function load({ parent, locals, params }) {
  return loadMessageRecord(parent, locals, params.recordId)
}
