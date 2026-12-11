import { contactList, contactRequestSend } from "$lib/server/deepwell/contacts"
import { getFileByHash } from "$lib/server/deepwell/file"
import { translate } from "$lib/server/deepwell/translate"
import { userView } from "$lib/server/deepwell/user"
import {
  userBlockRemove,
  userBlockSet,
  userBlockStatus
} from "$lib/server/deepwell/user-block"
import { failForActionError } from "$lib/server/load/action-error"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { getRequestContext } from "$lib/server/request-context"
import {
  loadWikidotUserInfo,
  resolveProfileContactState
} from "$lib/server/wikidot-user-info"
import { fail } from "@sveltejs/kit"

import type { ContactControlState } from "$lib/server/wikidot-user-info"
import type { UserType } from "$lib/types"

async function loadAvatar(fileHash: number[]) {
  const avatar = await getFileByHash(new Uint8Array(fileHash))
  const data = Buffer.from(await avatar.arrayBuffer()).toString("base64")
  return `data:${avatar.type};base64,${data}`
}

const profileContactKeys = {
  add: "contacts.add",
  requestSent: "contacts.request-sent",
  requestReceived: "contacts.request-received",
  existing: "contacts.existing",
  importedUnavailable: "contacts.imported-unavailable"
} as const

const profileContactEnglishLabels = {
  add: "Add to contacts",
  requestSent: "Contact request sent",
  requestReceived: "Contact request received",
  existing: "In your contacts",
  importedUnavailable:
    "Contacts are unavailable because this user does not have a local account."
}

function translatedLabels(catalogue: Record<string, string | undefined>) {
  const labels: Record<string, string> = {}
  for (const [id, key] of Object.entries(profileContactKeys)) {
    const translated = catalogue[key]
    labels[id] =
      typeof translated === "string" && translated.trim() !== "" && translated !== key
        ? translated
        : profileContactEnglishLabels[id as keyof typeof profileContactEnglishLabels]
  }
  return labels
}

function contactState(
  actorUserId: number | undefined,
  targetUserId: number,
  contacts: Awaited<ReturnType<typeof contactList>> | undefined
): {
  state: ContactControlState
  relationId?: number
} {
  if (actorUserId === undefined) return { state: "anonymous" }
  if (actorUserId === targetUserId) return { state: "self" }
  if (!contacts) return { state: "unavailable" }

  const contact = contacts.contacts.find(({ user }) => user.user_id === targetUserId)
  if (contact) return { state: "existing-contact", relationId: contact.relation_id }
  const outgoing = contacts.outgoing_requests.find(
    ({ user }) => user.user_id === targetUserId
  )
  if (outgoing) return { state: "outgoing-request", relationId: outgoing.relation_id }
  const incoming = contacts.incoming_requests.find(
    ({ user }) => user.user_id === targetUserId
  )
  if (incoming) return { state: "incoming-request", relationId: incoming.relation_id }
  return { state: "none" }
}

function labelForContactState(
  state: ContactControlState,
  labels: Record<string, string>
) {
  switch (state) {
    case "none":
      return labels.add
    case "outgoing-request":
      return labels.requestSent
    case "incoming-request":
      return labels.requestReceived
    case "existing-contact":
      return labels.existing
    case "unavailable":
      return labels.importedUnavailable
    default:
      return labels.add
  }
}

export async function load({ params, request, parent, locals }) {
  const { siteId } = loadSiteInfo(request.headers)
  const parentData = await parent()
  const { locales } = parentData

  let targetUserType: UserType | "wikidot" | undefined
  const observingUserView: typeof userView = async (...args) => {
    const response = await userView(...args)
    if (response.type === "user_found") {
      targetUserType = response.data.user.user_type
    }
    return response
  }

  const result = await loadWikidotUserInfo({
    siteId,
    locales,
    target: params.target,
    userView: observingUserView,
    loadAvatar
  })

  if (result.view === "user_found") {
    const labels = translatedLabels(
      await translate(
        locales,
        Object.fromEntries(Object.values(profileContactKeys).map((key) => [key, {}])),
        []
      )
    )
    const actorUserId = parentData.user_session?.user.user_id
    const contacts = parentData.user_session
      ? await contactList(getRequestContext(locals))
      : undefined
    const state = resolveProfileContactState(
      targetUserType,
      actorUserId,
      contactState(actorUserId, result.user.userId, contacts)
    )
    result.contactControl = {
      state: state.state,
      ...(state.relationId === undefined ? {} : { relationId: state.relationId }),
      label: labelForContactState(state.state, labels)
    }
    let blockedByMe = false
    if (actorUserId !== undefined && actorUserId !== result.user.userId) {
      try {
        const status = await userBlockStatus(
          result.user.userId,
          getRequestContext(locals)
        )
        blockedByMe = status.blocked_by_me
      } catch {
        blockedByMe = false
      }
    }
    return {
      ...result,
      blockControl: {
        canBlock: actorUserId !== undefined && actorUserId !== result.user.userId,
        blockedByMe
      }
    }
  }

  return result
}

export const actions = {
  contact: async ({ request, locals }) => {
    const formData = await request.formData()
    const targetUserId = Number(formData.get("targetUserId"))
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) {
      return fail(400, { message: "Invalid contact target." })
    }
    try {
      await contactRequestSend(targetUserId, getRequestContext(locals))
      return { contactRequestSent: true }
    } catch (error) {
      return failForActionError(error)
    }
  },
  blockUser: async ({ request, locals, getClientAddress }) => {
    const formData = await request.formData()
    const targetUserId = Number(formData.get("targetUserId"))
    const reason = String(formData.get("reason") ?? "").trim()
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) {
      return fail(400, { message: "Invalid block target." })
    }
    try {
      await userBlockSet(
        targetUserId,
        reason,
        getClientAddress(),
        getRequestContext(locals)
      )
      return { userBlocked: true }
    } catch (error) {
      return failForActionError(error)
    }
  },
  unblockUser: async ({ request, locals, getClientAddress }) => {
    const formData = await request.formData()
    const targetUserId = Number(formData.get("targetUserId"))
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) {
      return fail(400, { message: "Invalid unblock target." })
    }
    try {
      await userBlockRemove(targetUserId, getClientAddress(), getRequestContext(locals))
      return { userUnblocked: true }
    } catch (error) {
      return failForActionError(error)
    }
  }
}
