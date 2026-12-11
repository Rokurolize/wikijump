import { json } from "@sveltejs/kit"
import { forumPostSourceGet } from "$lib/server/deepwell/forum"
import {
  isForumDisabledError,
  isInvalidSessionTokenError,
  isNotAuthenticatedError,
  isPermissionDeniedError
} from "$lib/server/deepwell/public-error"
import { getRequestContext } from "$lib/server/request-context"
import { parsePositiveIntId } from "$lib/server/wikijump-api-v1"
import type { RequestHandler } from "./$types"

export const GET: RequestHandler = async ({ params, locals }) => {
  const postId = parsePositiveIntId(params.id)
  if (postId === null) {
    return json({ error: "invalid_post_id" }, { status: 400 })
  }
  const requestContext = getRequestContext(locals)
  const siteId = requestContext?.siteId
  if (siteId === undefined) {
    return json({ error: "missing_site_context" }, { status: 400 })
  }
  try {
    const result = await forumPostSourceGet(siteId, postId, requestContext)
    return json({
      version: "1.0.0",
      post_id: postId,
      source: result
    })
  } catch (error) {
    const headers = { "cache-control": "no-store" }
    if (isNotAuthenticatedError(error) || isInvalidSessionTokenError(error)) {
      return json({ error: "not_authenticated" }, { status: 401, headers })
    }
    if (isForumDisabledError(error)) {
      return json({ error: "forum_disabled" }, { status: 403, headers })
    }
    if (isPermissionDeniedError(error)) {
      return json({ error: "permission_denied" }, { status: 403, headers })
    }
    throw error
  }
}
