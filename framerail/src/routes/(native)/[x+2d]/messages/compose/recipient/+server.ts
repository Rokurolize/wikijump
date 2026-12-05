import { resolvePrivateMessageRecipientById } from "$lib/server/load/messages"
import { parseCompatibilityMessageRecipientId } from "$lib/wikidot/private-message-destination"
import { getRequestContext } from "$lib/server/request-context"
import { json } from "@sveltejs/kit"

import type { RequestHandler } from "./$types"

const textResponse = (status: number, message: string) =>
  new Response(`${message}\n`, {
    status,
    headers: { "cache-control": "no-store" }
  })

export const GET: RequestHandler = async ({ url, locals }) => {
  if (!getRequestContext(locals)?.sessionToken) {
    return textResponse(401, "Authentication required")
  }

  const recipientId = parseCompatibilityMessageRecipientId(url.searchParams.get("userId"))
  if (recipientId === null) {
    return textResponse(400, "Invalid recipient")
  }

  const recipient = await resolvePrivateMessageRecipientById(recipientId, locals)
  const recipientName = recipient?.slug ?? recipient?.name
  if (!recipient || !recipientName) {
    return textResponse(404, "Recipient not found")
  }

  return json({ recipient: recipientName }, { headers: { "cache-control": "no-store" } })
}
