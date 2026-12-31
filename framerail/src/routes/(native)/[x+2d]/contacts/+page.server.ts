import {
  contactList,
  contactRequestAccept,
  contactRequestCancel,
  contactRequestDecline,
  contactRemove
} from "$lib/server/deepwell/contacts"
import { translate } from "$lib/server/deepwell/translate"
import { failForActionError } from "$lib/server/load/action-error"
import { getRequestContext } from "$lib/server/request-context"
import { fail, redirect } from "@sveltejs/kit"

import type { RequestEvent } from "@sveltejs/kit"

const contactLabelKeys = {
  contacts: "contacts",
  list: "contacts.list",
  listEmpty: "contacts.list-empty",
  incoming: "contacts.incoming",
  incomingEmpty: "contacts.incoming-empty",
  outgoing: "contacts.outgoing",
  outgoingEmpty: "contacts.outgoing-empty",
  accept: "contacts.accept",
  decline: "contacts.decline",
  cancel: "contacts.cancel",
  remove: "contacts.remove",
  error: "contacts.error"
} as const

const contactTranslateKeys = Object.fromEntries(
  Object.values(contactLabelKeys).map((key) => [key, {}])
)

const contactEnglishLabels = {
  contacts: "Contacts",
  list: "Contacts",
  listEmpty: "No contacts yet.",
  incoming: "Incoming requests",
  incomingEmpty: "No incoming contact requests.",
  outgoing: "Outgoing requests",
  outgoingEmpty: "No outgoing contact requests.",
  accept: "Accept",
  decline: "Decline",
  cancel: "Cancel request",
  remove: "Remove",
  error: "The contact action could not be completed."
}

function buildContactLabels(catalogue: Record<string, string | undefined>) {
  const resolved: Record<string, string> = {}
  for (const [id, key] of Object.entries(contactLabelKeys)) {
    const translated = catalogue[key]
    resolved[id] =
      typeof translated === "string" && translated.trim() !== "" && translated !== key
        ? translated
        : contactEnglishLabels[id as keyof typeof contactEnglishLabels]
  }
  return resolved
}

export async function load({ parent, locals }) {
  const parentData = await parent()
  if (!parentData.user_session?.user.user_id) {
    redirect(303, "/-/login")
  }

  const [internationalization, contacts] = await Promise.all([
    translate(parentData.locales, contactTranslateKeys, []),
    contactList(getRequestContext(locals))
  ])
  return {
    contactLabels: buildContactLabels(internationalization),
    contactList: contacts
  }
}

function requirePositiveInteger(value: FormDataEntryValue | null) {
  const parsed = Number(value)
  if (!Number.isSafeInteger(parsed) || parsed <= 0) {
    throw new Error("Invalid contact relation.")
  }
  return parsed
}

async function contactRelationAction(
  event: RequestEvent,
  operation: (
    relationId: number,
    requestContext: ReturnType<typeof getRequestContext>
  ) => Promise<unknown>
) {
  const formData = await event.request.formData()
  let relationId
  try {
    relationId = requirePositiveInteger(formData.get("relationId"))
  } catch {
    return fail(400, { message: "Invalid contact relation." })
  }
  try {
    await operation(relationId, getRequestContext(event.locals))
    return { contactActionCompleted: true }
  } catch (error) {
    return failForActionError(error)
  }
}

export const actions = {
  accept: (event: RequestEvent) => contactRelationAction(event, contactRequestAccept),
  decline: (event: RequestEvent) => contactRelationAction(event, contactRequestDecline),
  cancel: (event: RequestEvent) => contactRelationAction(event, contactRequestCancel),
  remove: (event: RequestEvent) => contactRelationAction(event, contactRemove)
}
