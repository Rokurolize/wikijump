import { authGetSession } from "$lib/server/auth/get-session"
import {
  messageDraftCreate,
  messageDraftDelete,
  messageDraftEdit,
  messageDraftGet,
  messageDraftSend,
  messageGet,
  messageMarkRead,
  messageMarkUnread,
  messageDraftList,
  messageInboxList,
  messageSentList
} from "$lib/server/deepwell/message"
import {
  siteBlockCreate,
  siteBlockKeys,
  siteBlockList,
  siteBlockRemove
} from "$lib/server/deepwell/site-block"
import { userGet } from "$lib/server/deepwell/user"
import {
  failForActionError,
  failForMissingSession,
  normalizeActionError,
  requireActionSession
} from "$lib/server/load/action-error"
import { parseMessagePagination } from "$lib/private-message-pagination"
import { getRequestContext } from "$lib/server/request-context"
import {
  DEEPWELL_SITE_BLOCK_MEMBER,
  DEEPWELL_SITE_NOT_FOUND,
  isMessageDeletedError,
  isMessageNotFoundError,
  isRateLimitedError,
  isUserBlockedUserError,
  messageDraftAlreadySentRecordId
} from "$lib/server/deepwell/public-error"
import { translate } from "$lib/server/deepwell/translate"
import { fail, redirect } from "@sveltejs/kit"
import { createHash, randomUUID } from "node:crypto"

import type { RequestEvent } from "@sveltejs/kit"
import type { PreloadDataAsync } from "$lib/server/deepwell/views"

export const privateMessageKeys = {
  messages: {},
  inbox: {},
  sent: {},
  save: {},
  send: {},
  delete: {},
  edit: {},
  cancel: {},
  "private-messages.compose": {},
  "private-messages.drafts": {},
  "private-messages.edit-draft": {},
  "private-messages.reply": {},
  "private-messages.recipients": {},
  "private-messages.recipients-help": {},
  "private-messages.subject": {},
  "private-messages.body": {},
  "private-messages.from": {},
  "private-messages.to": {},
  "private-messages.date": {},
  "private-messages.open": {},
  "private-messages.back": {},
  "private-messages.unread": {},
  "private-messages.read": {},
  "private-messages.mark-unread": {},
  "private-messages.mark-read": {},
  "private-messages.page-size": {},
  "private-messages.apply": {},
  "private-messages.previous": {},
  "private-messages.next": {},
  "private-messages.inbox-empty": {},
  "private-messages.sent-empty": {},
  "private-messages.drafts-empty": {},
  "private-messages.missing": {},
  "private-messages.error-recipients": {},
  "private-messages.error-recipient-missing": {},
  "private-messages.error-recipient-blocked": {},
  "private-messages.error-subject": {},
  "private-messages.error-body": {},
  "private-messages.error-send": {},
  "private-messages.error-send-rate-limited": {},
  "private-messages.desktop-notification-title": {},
  ...siteBlockKeys()
}

type MessageParent = PreloadDataAsync

const WIKIDOT_SENTINEL_USER_IDS = new Set([2_147_483_647, 2_147_483_646])

async function requirePrivateMessageParent(parent: MessageParent, locals: App.Locals) {
  const parentData = await parent()
  if (!parentData.user_session?.user.user_id) {
    redirect(303, "/-/login")
  }
  return {
    parentData,
    context: getRequestContext(locals)
  }
}

export async function loadPrivateMessageBase(parent: MessageParent, locals: App.Locals) {
  const { parentData, context } = await requirePrivateMessageParent(parent, locals)
  const internationalization = await translate(parentData.locales, privateMessageKeys, [])
  return {
    parentData,
    context,
    internationalization
  }
}

export async function loadAccountMessages(parent: MessageParent) {
  const parentData = await parent()
  const internationalization = await translate(parentData.locales, privateMessageKeys, [])
  return {
    user_session: parentData.user_session,
    internationalization,
    composeKey: randomUUID()
  }
}

export async function loadMessageList(
  parent: MessageParent,
  locals: App.Locals,
  folder: "inbox" | "sent" | "drafts",
  url: URL
) {
  const { parentData, context } = await requirePrivateMessageParent(parent, locals)
  const pagination = parseMessagePagination(url.searchParams)
  const parameters = { offset: pagination.offset, limit: pagination.perPage }
  const [internationalization, list, siteBlocks] = await Promise.all([
    translate(parentData.locales, privateMessageKeys, []),
    folder === "inbox"
      ? messageInboxList(context, parameters)
      : folder === "sent"
        ? messageSentList(context, parameters)
        : messageDraftList(context, parameters),
    folder === "inbox" ? siteBlockList(context) : Promise.resolve({ blocks: [] })
  ])

  return {
    internationalization,
    folder,
    list,
    pagination,
    siteBlocks
  }
}

async function fetchMessageRecord(
  recordId: string,
  context: ReturnType<typeof getRequestContext>
) {
  try {
    return { message: await messageGet(recordId, context), deleted: false }
  } catch (error) {
    return { message: null, deleted: isMessageDeletedError(error) }
  }
}

export async function loadMessageRecord(
  parent: MessageParent,
  locals: App.Locals,
  recordId: string
) {
  const { parentData, context } = await requirePrivateMessageParent(parent, locals)
  const [internationalization, record] = await Promise.all([
    translate(parentData.locales, privateMessageKeys, []),
    fetchMessageRecord(recordId, context)
  ])
  return {
    internationalization,
    ...record
  }
}

async function fetchReplyOriginal(
  replyTo: string,
  context: ReturnType<typeof getRequestContext>
) {
  try {
    return { ok: true as const, original: await messageGet(replyTo, context) }
  } catch {
    return { ok: false as const }
  }
}

export async function loadComposeMessage(
  parent: MessageParent,
  locals: App.Locals,
  url: URL
) {
  const { parentData, context } = await requirePrivateMessageParent(parent, locals)
  const replyTo = url.searchParams.get("replyTo")
  let recipient = url.searchParams.get("to") ?? ""
  let subject = url.searchParams.get("subject") ?? ""
  const wikitext = url.searchParams.get("body") ?? url.searchParams.get("wikitext") ?? ""
  const [internationalization, replyLookup] = await Promise.all([
    translate(parentData.locales, privateMessageKeys, []),
    replyTo ? fetchReplyOriginal(replyTo, context) : Promise.resolve(null)
  ])
  if (replyLookup) {
    if (!replyLookup.ok) {
      return {
        internationalization,
        compose: null,
        missingReplyTo: replyTo
      }
    }
    const { original } = replyLookup
    recipient =
      original.sender.user_slug &&
      original.sender.user_id !== parentData.user_session?.user.user_id
        ? original.sender.user_slug
        : (original.recipients.find(
            ({ user_slug, recipient_type }) => user_slug && recipient_type === "regular"
          )?.user_slug ?? recipient)
    if (!subject) {
      subject = original.subject.startsWith("Re: ")
        ? original.subject
        : `Re: ${original.subject}`
    }
  }

  return {
    internationalization,
    compose: {
      recipient,
      subject,
      wikitext,
      replyTo,
      composeKey: randomUUID()
    },
    missingReplyTo: null
  }
}

async function fetchMessageDraft(
  draftId: string,
  context: ReturnType<typeof getRequestContext>
) {
  try {
    return await messageDraftGet(draftId, context)
  } catch {
    return null
  }
}

export async function loadMessageDraft(
  parent: MessageParent,
  locals: App.Locals,
  draftId: string
) {
  const { parentData, context } = await requirePrivateMessageParent(parent, locals)
  const [internationalization, draft] = await Promise.all([
    translate(parentData.locales, privateMessageKeys, []),
    fetchMessageDraft(draftId, context)
  ])
  return {
    internationalization,
    draft
  }
}

function fieldStrings(formData: FormData) {
  return {
    draftId: String(formData.get("draftId") ?? ""),
    composeKey: String(formData.get("composeKey") ?? ""),
    recipientsText: String(formData.get("recipients") ?? ""),
    subject: String(formData.get("subject") ?? "").trim(),
    wikitext: String(formData.get("wikitext") ?? "").trim(),
    replyTo: String(formData.get("replyTo") ?? "") || null,
    locale: String(formData.get("locale") ?? "en") || "en"
  }
}

function actionValues(input: ReturnType<typeof fieldStrings>) {
  return {
    draftId: input.draftId,
    composeKey: input.composeKey,
    recipients: input.recipientsText,
    subject: input.subject,
    wikitext: input.wikitext
  }
}

type ComposeDraftSession = {
  active: number
  draftId?: string
  sentRecordId?: string
  tail: Promise<void>
  lastUsedAt: number
}

const COMPOSE_DRAFT_SESSION_LIMIT = 1024
const COMPOSE_DRAFT_SESSION_TTL_MS = 10 * 60 * 1000
const composeDraftSessions = new Map<string, ComposeDraftSession>()

const composeDraftSessionKey = (sessionToken: string, composeKey: string) =>
  /^[A-Za-z0-9_-]{8,128}$/u.test(composeKey)
    ? createHash("sha256").update(`${sessionToken}\0${composeKey}`).digest("hex")
    : null

export function resetComposeDraftSessionsForTest() {
  composeDraftSessions.clear()
}

export function composeDraftSessionCountForTest() {
  return composeDraftSessions.size
}

export function retireIdleComposeDraftSessionsForTest(now = Date.now()) {
  retireIdleComposeDraftSessions(now)
}

export function withComposeDraftSessionForTest<T>(
  key: string,
  operation: (session: ComposeDraftSession) => Promise<T>
) {
  return withComposeDraftSession(key, operation)
}

export function runComposeActionForTest<T>(
  event: RequestEvent,
  input: ReturnType<typeof fieldStrings>,
  action: (session: ComposeDraftSession | undefined) => Promise<T>
) {
  return runComposeAction(event, input, action)
}

class ComposeDraftSessionLimitError extends Error {}

function retireIdleComposeDraftSessions(now: number) {
  for (const [candidateKey, candidate] of composeDraftSessions) {
    if (
      candidate.active === 0 &&
      now - candidate.lastUsedAt >= COMPOSE_DRAFT_SESSION_TTL_MS
    ) {
      composeDraftSessions.delete(candidateKey)
    }
  }
}

const alreadySentRecordId = (error: unknown) => messageDraftAlreadySentRecordId(error)

function composeDraftSession(key: string) {
  const existing = composeDraftSessions.get(key)
  if (existing) return existing

  const now = Date.now()
  retireIdleComposeDraftSessions(now)
  if (composeDraftSessions.size >= COMPOSE_DRAFT_SESSION_LIMIT) {
    const idleEntry = [...composeDraftSessions].find(
      ([, candidate]) => candidate.active === 0
    )
    if (idleEntry) composeDraftSessions.delete(idleEntry[0])
    else throw new ComposeDraftSessionLimitError("Too many active compose sessions")
  }

  const session: ComposeDraftSession = {
    active: 0,
    tail: Promise.resolve(),
    lastUsedAt: now
  }
  composeDraftSessions.set(key, session)
  return session
}

const withComposeDraftSession = async <T>(
  key: string,
  operation: (session: ComposeDraftSession) => Promise<T>
) => {
  const session = composeDraftSession(key)
  session.active += 1
  const result = session.tail.then(async () => {
    try {
      return await operation(session)
    } finally {
      session.active -= 1
      session.lastUsedAt = Date.now()
    }
  })
  session.tail = result.then(
    () => undefined,
    () => undefined
  )
  return result
}

const runComposeAction = async <T>(
  event: RequestEvent,
  input: ReturnType<typeof fieldStrings>,
  action: (session: ComposeDraftSession | undefined) => Promise<T>
) => {
  const sessionToken = event.cookies.get("wikijump_token")
  const key = sessionToken ? composeDraftSessionKey(sessionToken, input.composeKey) : null
  if (!key) return action(undefined)
  try {
    return await withComposeDraftSession(key, action)
  } catch (error) {
    if (error instanceof ComposeDraftSessionLimitError) {
      return fail(503, {
        ...actionValues(input),
        errorKey: "private-messages.error-send"
      }) as T
    }
    throw error
  }
}

const unavailablePrivateMessageRecipient = (user: {
  user_id: number
  deleted_at?: string | null
  is_deleted?: boolean
}) =>
  WIKIDOT_SENTINEL_USER_IDS.has(user.user_id) ||
  (user.deleted_at !== null && user.deleted_at !== undefined) ||
  user.is_deleted === true

export async function resolvePrivateMessageRecipientById(
  recipientId: number,
  locals: App.Locals
) {
  if (
    !Number.isSafeInteger(recipientId) ||
    recipientId <= 0 ||
    WIKIDOT_SENTINEL_USER_IDS.has(recipientId)
  ) {
    return null
  }

  const user = await userGet(recipientId, getRequestContext(locals))
  if (!user || unavailablePrivateMessageRecipient(user)) return null
  return user
}

export async function resolvePrivateMessageRecipientByUsername(
  username: string,
  locals: App.Locals
) {
  const trimmed = username.trim()
  if (!trimmed || trimmed.length > 128) return null

  const normalizedName = trimmed
    .normalize("NFKC")
    .toLowerCase()
    .replaceAll(":", "-")
    .replace(/[\s_]+/gu, "-")
    .replace(/[^\p{Letter}\p{Number}-]+/gu, "")
    .replace(/-+/gu, "-")
    .replace(/^-|-$/gu, "")

  const context = getRequestContext(locals)
  const user =
    (await userGet(trimmed, context)) ??
    (normalizedName && normalizedName !== trimmed
      ? await userGet(normalizedName, context)
      : null)
  if (!user || unavailablePrivateMessageRecipient(user)) return null
  return user
}

export async function loadComposeMessageByUsername(
  parent: MessageParent,
  locals: App.Locals,
  username: string
) {
  const { parentData } = await requirePrivateMessageParent(parent, locals)
  const [internationalization, recipientUser] = await Promise.all([
    translate(parentData.locales, privateMessageKeys, []),
    resolvePrivateMessageRecipientByUsername(username, locals)
  ])
  const recipientName = recipientUser?.slug ?? recipientUser?.name ?? null

  if (!recipientUser || !recipientName) {
    return {
      internationalization,
      compose: null,
      missingRecipient: username
    }
  }

  return {
    internationalization,
    compose: {
      recipient: recipientName,
      subject: "",
      wikitext: "",
      replyTo: null,
      composeKey: randomUUID()
    },
    missingRecipient: null
  }
}

async function resolveRecipients(recipientsText: string, locals: App.Locals) {
  const names = recipientsText
    .split(/[\n,]+/)
    .map((name) => name.trim())
    .filter(Boolean)
  const uniqueNames = [...new Set(names)]
  const recipients: number[] = []
  for (const name of uniqueNames) {
    const normalizedName = name
      .normalize("NFKC")
      .toLowerCase()
      .replaceAll(":", "-")
      .replace(/[\s_]+/gu, "-")
      .replace(/[^\p{Letter}\p{Number}-]+/gu, "")
      .replace(/-+/gu, "-")
      .replace(/^-|-$/gu, "")
    const user =
      (await userGet(name, getRequestContext(locals))) ??
      (normalizedName !== name
        ? await userGet(normalizedName, getRequestContext(locals))
        : null)
    if (!user) {
      return { errorKey: "private-messages.error-recipient-missing" as const }
    }
    if (unavailablePrivateMessageRecipient(user)) {
      return { errorKey: "private-messages.error-recipient-missing" as const }
    }
    if (!recipients.includes(user.user_id)) {
      recipients.push(user.user_id)
    }
  }
  if (recipients.length === 0) {
    return { errorKey: "private-messages.error-recipients" as const }
  }
  return { recipients }
}

async function prepareDraft(
  event: RequestEvent,
  input: ReturnType<typeof fieldStrings>,
  composeSession: ComposeDraftSession | undefined
) {
  const { cookies, locals } = event
  const values = actionValues(input)
  if (!input.recipientsText.trim()) {
    return fail(400, { ...values, errorKey: "private-messages.error-recipients" })
  }
  if (!input.subject) {
    return fail(400, { ...values, errorKey: "private-messages.error-subject" })
  }
  if (!input.wikitext) {
    return fail(400, { ...values, errorKey: "private-messages.error-body" })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession(values)

  try {
    const session = requireActionSession(await authGetSession(sessionToken))
    if (composeSession?.sentRecordId) {
      return { sentRecordId: composeSession.sentRecordId, values }
    }
    const resolved = await resolveRecipients(input.recipientsText, locals)
    if ("errorKey" in resolved) {
      return fail(400, { ...values, errorKey: resolved.errorKey })
    }
    const context = getRequestContext(locals)
    const draftInput = {
      recipients: resolved.recipients,
      locale: input.locale,
      subject: input.subject,
      wikitext: input.wikitext
    }
    if (input.draftId) {
      const draft = await messageDraftEdit(
        { draftId: input.draftId, ...draftInput },
        context
      )
      if (composeSession) composeSession.draftId = draft.external_id
      return { draft, values }
    }

    const createInput = {
      userId: session.user_id,
      replyTo: input.replyTo,
      composeKey: input.composeKey || null,
      ...draftInput
    }
    if (!composeSession) {
      try {
        const draft = await messageDraftCreate(createInput, context)
        return { draft, values }
      } catch (error) {
        const recordId = alreadySentRecordId(error)
        if (recordId) {
          return { sentRecordId: recordId, values }
        }
        throw error
      }
    }

    let draft
    if (composeSession.draftId) {
      draft = await messageDraftEdit(
        { draftId: composeSession.draftId, ...draftInput },
        context
      )
    } else {
      try {
        draft = await messageDraftCreate(createInput, context)
      } catch (error) {
        const recordId = alreadySentRecordId(error)
        if (recordId) {
          composeSession.sentRecordId = recordId
          return { sentRecordId: recordId, values }
        }
        throw error
      }
    }
    composeSession.draftId = draft.external_id
    return { draft, values }
  } catch (error) {
    if (isMessageNotFoundError(error)) {
      return fail(404, { ...values, errorKey: "private-messages.missing" })
    }
    return failForActionError(error, values)
  }
}

export async function messageSaveDraftAction(event: RequestEvent) {
  const input = fieldStrings(await event.request.formData())
  return runComposeAction(event, input, async (composeSession) => {
    const prepared = await prepareDraft(event, input, composeSession)
    if ("sentRecordId" in prepared) {
      redirect(303, `/-/messages/${prepared.sentRecordId}`)
    }
    if ("draft" in prepared) {
      redirect(303, `/-/messages/drafts/${prepared.draft.external_id}`)
    }
    return prepared
  })
}

export async function messageSendDraftAction(event: RequestEvent) {
  const input = fieldStrings(await event.request.formData())
  return runComposeAction(event, input, async (composeSession) => {
    const prepared = await prepareDraft(event, input, composeSession)
    if ("sentRecordId" in prepared) {
      redirect(303, `/-/messages/${prepared.sentRecordId}`)
    }
    if (!("draft" in prepared)) {
      return prepared
    }

    const failureValues = { ...prepared.values, draftId: prepared.draft.external_id }
    let record
    try {
      record = await messageDraftSend(
        prepared.draft.external_id,
        event.getClientAddress(),
        getRequestContext(event.locals),
        input.composeKey || null
      )
      if (composeSession) composeSession.sentRecordId = record.external_id
    } catch (error) {
      if (isMessageNotFoundError(error)) {
        if (composeSession?.sentRecordId) {
          redirect(303, `/-/messages/${composeSession.sentRecordId}`)
        }
        return fail(404, { ...failureValues, errorKey: "private-messages.missing" })
      }
      if (isUserBlockedUserError(error)) {
        return fail(403, {
          ...failureValues,
          errorKey: "private-messages.error-recipient-blocked"
        })
      }
      if (isRateLimitedError(error)) {
        return fail(429, {
          ...failureValues,
          errorKey: "private-messages.error-send-rate-limited"
        })
      }
      return failForActionError(error, failureValues, 400)
    }
    redirect(303, `/-/messages/${record.external_id}`)
  })
}

async function messageSetReadStateAction(
  { request, cookies, locals }: RequestEvent,
  read: boolean
) {
  const formData = await request.formData()
  const recordId = String(formData.get("recordId") ?? "")
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession()

  try {
    requireActionSession(await authGetSession(sessionToken))
    if (read) {
      await messageMarkRead(recordId, getRequestContext(locals))
    } else {
      await messageMarkUnread(recordId, getRequestContext(locals))
    }
  } catch (error) {
    if (isMessageNotFoundError(error)) {
      return fail(404, { errorKey: "private-messages.missing" })
    }
    return failForActionError(error)
  }
  redirect(303, "/-/messages")
}

export async function messageMarkReadAction(event: RequestEvent) {
  return messageSetReadStateAction(event, true)
}

export async function messageMarkUnreadAction(event: RequestEvent) {
  return messageSetReadStateAction(event, false)
}

export async function messageDeleteDraftAction({
  request,
  cookies,
  locals
}: RequestEvent) {
  const formData = await request.formData()
  const draftId = String(formData.get("draftId") ?? "")
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) return failForMissingSession()

  try {
    requireActionSession(await authGetSession(sessionToken))
    await messageDraftDelete(draftId, getRequestContext(locals))
  } catch (error) {
    if (isMessageNotFoundError(error)) {
      return fail(404, { errorKey: "private-messages.missing" })
    }
    return failForActionError(error)
  }
  redirect(303, "/-/messages/drafts")
}

export async function siteBlockCreateAction({ request, locals }: RequestEvent) {
  const formData = await request.formData()
  const site = formData.get("site")?.toString().trim() ?? ""
  if (!site) {
    return fail(400, { siteBlockErrorKey: "site-blocks.error-site", siteBlockSite: site })
  }

  try {
    await siteBlockCreate(site, getRequestContext(locals))
    return { siteBlockSuccessKey: "site-blocks.blocked" }
  } catch (error) {
    const details = normalizeActionError(error)
    const errorKey =
      details.code === DEEPWELL_SITE_BLOCK_MEMBER
        ? "site-blocks.error-member"
        : details.code === DEEPWELL_SITE_NOT_FOUND
          ? "site-blocks.error-site"
          : "site-blocks.error"
    return failForActionError(
      error,
      { siteBlockErrorKey: errorKey, siteBlockSite: site },
      400
    )
  }
}

export async function siteBlockRemoveAction({ request, locals }: RequestEvent) {
  const formData = await request.formData()
  const relationId = Number(formData.get("relation_id"))
  if (!Number.isInteger(relationId) || relationId <= 0) {
    return fail(400, { siteBlockErrorKey: "site-blocks.error" })
  }

  try {
    await siteBlockRemove(relationId, getRequestContext(locals))
    return { siteBlockSuccessKey: "site-blocks.unblocked" }
  } catch (error) {
    return failForActionError(error, { siteBlockErrorKey: "site-blocks.error" }, 400)
  }
}
