import { contactList, contactRequestSend } from "$lib/server/deepwell/contacts"
import { reportCreate } from "$lib/server/deepwell/report"
import { getFileByHash } from "$lib/server/deepwell/file"
import { translate } from "$lib/server/deepwell/translate"
import { userView } from "$lib/server/deepwell/user"
import { failForActionError } from "$lib/server/load/action-error"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { getRequestContext } from "$lib/server/request-context"
import { loadWikidotUserInfo } from "$lib/server/wikidot-user-info"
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
    const state =
      targetUserType === "wikidot"
        ? { state: "unavailable" as const }
        : contactState(actorUserId, result.user.userId, contacts)
    result.contactControl = {
      state: state.state,
      ...(state.relationId === undefined ? {} : { relationId: state.relationId }),
      label: labelForContactState(state.state, labels)
    }
  }

  return result
}

export const actions = {
  report: async ({ request, locals, getClientAddress }) => {
    const formData = await request.formData()
    const targetUserId = Number(formData.get("targetUserId"))
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) {
      return fail(400, { message: "Invalid report target." })
    }
    try {
      const report = await reportCreate(
        "user",
        String(targetUserId),
        "abusive",
        null,
        getClientAddress(),
        getRequestContext(locals)
      )
      return { report }
    } catch (error) {
      return failForActionError(error)
    }
  },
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
  }
}
