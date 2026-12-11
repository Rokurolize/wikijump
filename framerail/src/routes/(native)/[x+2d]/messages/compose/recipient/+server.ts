import {
  isInvalidSessionTokenError,
  isNotAuthenticatedError,
  isPermissionDeniedError,
  isRateLimitedError
} from "$lib/server/deepwell/public-error"
import {
  resolvePrivateMessageRecipientById,
  resolvePrivateMessageRecipientByUsername
} from "$lib/server/load/messages"
import {
  parseCompatibilityMessageRecipientId,
  parseCompatibilityMessageRecipientUsername
} from "$lib/wikidot/private-message-destination"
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

  const rawUserId = url.searchParams.get("userId")
  const rawUsername = url.searchParams.get("username") ?? url.searchParams.get("to")

  let recipient
  try {
    if (rawUserId !== null) {
      const recipientId = parseCompatibilityMessageRecipientId(rawUserId)
      if (recipientId === null) {
        return textResponse(400, "Invalid recipient")
      }
      recipient = await resolvePrivateMessageRecipientById(recipientId, locals)
    } else if (rawUsername !== null) {
      const username = parseCompatibilityMessageRecipientUsername(rawUsername)
      if (username === null) {
        return textResponse(400, "Invalid recipient")
      }
      recipient = await resolvePrivateMessageRecipientByUsername(username, locals)
    } else {
      return textResponse(400, "Invalid recipient")
    }
  } catch (error) {
    if (isNotAuthenticatedError(error) || isInvalidSessionTokenError(error)) {
      return textResponse(401, "Authentication required")
    }
    if (isPermissionDeniedError(error)) {
      return textResponse(403, "Permission denied")
    }
    if (isRateLimitedError(error)) {
      return textResponse(429, "Too many requests")
    }
    throw error
  }

  const recipientName = recipient?.slug ?? recipient?.name
  if (!recipient || !recipientName) {
    return textResponse(404, "Recipient not found")
  }

  return json({ recipient: recipientName }, { headers: { "cache-control": "no-store" } })
}
