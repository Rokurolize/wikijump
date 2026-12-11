import { authGetSession } from "$lib/server/auth/get-session"
import { reportCreate } from "$lib/server/deepwell/report"
import { userBlockRemove, userBlockSet } from "$lib/server/deepwell/user-block"
import { loadMessageRecord } from "$lib/server/load/messages"
import { getRequestContext } from "$lib/server/request-context"
import { fail } from "@sveltejs/kit"

export async function load({ parent, locals, params }) {
  return loadMessageRecord(parent, locals, params.recordId)
}

export const actions = {
  reportMessage: async ({ request, cookies, locals, params, getClientAddress }) => {
    const sessionToken = cookies.get("wikijump_token")
    if (!sessionToken) {
      return fail(401, { reportError: "You must be logged in to report a message." })
    }
    const session = await authGetSession(sessionToken)
    if (!session) {
      return fail(401, { reportError: "You must be logged in to report a message." })
    }
    const formData = await request.formData()
    const reason = String(formData.get("reason") ?? "abusive").trim()
    const bodyRaw = String(formData.get("body") ?? "").trim()
    const body = bodyRaw.length > 0 ? bodyRaw : null

    try {
      const result = await reportCreate(
        "message",
        params.recordId,
        reason,
        body,
        getClientAddress(),
        { ...getRequestContext(locals), sessionToken }
      )
      return { reported: true, reportId: result.report_id, created: result.created }
    } catch {
      return fail(400, { reportError: "Could not submit message report." })
    }
  },
  blockSender: async ({ request, cookies, locals, getClientAddress }) => {
    const sessionToken = cookies.get("wikijump_token")
    if (!sessionToken || !(await authGetSession(sessionToken))) {
      return fail(401, { blockError: "You must be logged in to block a user." })
    }
    const formData = await request.formData()
    const targetUserId = Number(formData.get("targetUserId"))
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) {
      return fail(400, { blockError: "Invalid sender." })
    }
    try {
      await userBlockSet(
        targetUserId,
        "Blocked from private message",
        getClientAddress(),
        {
          ...getRequestContext(locals),
          sessionToken
        }
      )
      return { senderBlocked: true }
    } catch {
      return fail(400, { blockError: "Could not block sender." })
    }
  },
  unblockSender: async ({ request, cookies, locals, getClientAddress }) => {
    const sessionToken = cookies.get("wikijump_token")
    if (!sessionToken || !(await authGetSession(sessionToken))) {
      return fail(401, { blockError: "You must be logged in to unblock a user." })
    }
    const formData = await request.formData()
    const targetUserId = Number(formData.get("targetUserId"))
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) {
      return fail(400, { blockError: "Invalid sender." })
    }
    try {
      await userBlockRemove(targetUserId, getClientAddress(), {
        ...getRequestContext(locals),
        sessionToken
      })
      return { senderUnblocked: true }
    } catch {
      return fail(400, { blockError: "Could not unblock sender." })
    }
  }
}
