export const COMPATIBILITY_PRIVATE_MESSAGES_PATH = "/account/messages"

export interface CompatibilityPrivateMessagePrefill {
  subject?: string
  body?: string
}

export interface ParsedCompatibilityNewMessagePrefill {
  recipientId: number | null
  subject: string
  body: string
}

export const compatibilityPrivateMessageDestination = (
  userId: number,
  prefill?: CompatibilityPrivateMessagePrefill
) => {
  const params = new URLSearchParams()
  if (prefill?.subject) params.set("subject", prefill.subject)
  if (prefill?.body) params.set("body", prefill.body)
  const query = params.toString()
  return query
    ? `${COMPATIBILITY_PRIVATE_MESSAGES_PATH}#/new/${userId}?${query}`
    : `${COMPATIBILITY_PRIVATE_MESSAGES_PATH}#/new/${userId}`
}

export const privateMessageComposeByUsernamePath = (username: string) =>
  `/-/messages/compose/to/${encodeURIComponent(username.trim())}`

export const parseCompatibilityMessageRecipientId = (value: string | null) => {
  if (!value || !/^[1-9]\d*$/u.test(value)) return null
  const recipientId = Number(value)
  return Number.isSafeInteger(recipientId) ? recipientId : null
}

export const parseCompatibilityMessageRecipientUsername = (value: string | null) => {
  if (!value) return null
  let decoded: string
  try {
    decoded = decodeURIComponent(value)
  } catch {
    return null
  }
  const trimmed = decoded.trim()
  if (!trimmed || trimmed.length > 128 || /[/\\?#\r\n]/u.test(trimmed)) return null
  return trimmed
}

export const parseCompatibilityNewMessageHash = (hash: string) => {
  const match = /^#\/new\/([1-9]\d*)(?:\?.*)?$/u.exec(hash)
  return parseCompatibilityMessageRecipientId(match?.[1] ?? null)
}

export const parseCompatibilityNewMessagePrefill = (
  hash: string,
  search = ""
): ParsedCompatibilityNewMessagePrefill => {
  const match = /^#\/new\/([1-9]\d*)(?:\?(.*))?$/u.exec(hash)
  const recipientId = parseCompatibilityMessageRecipientId(match?.[1] ?? null)
  const hashParams = new URLSearchParams(match?.[2] ?? "")
  const searchParams = new URLSearchParams(
    search.startsWith("?") ? search.slice(1) : search
  )
  const subject = hashParams.get("subject") ?? searchParams.get("subject") ?? ""
  const body =
    hashParams.get("body") ??
    hashParams.get("wikitext") ??
    searchParams.get("body") ??
    searchParams.get("wikitext") ??
    ""

  return { recipientId, subject, body }
}

export type CompatibilityNewMessageTarget =
  { kind: "userId"; userId: number } | { kind: "username"; username: string }

export const parseCompatibilityNewMessageTarget = (
  hash: string
): CompatibilityNewMessageTarget | null => {
  const match = /^#\/new\/([^/?#]+)(?:\?.*)?$/u.exec(hash)
  if (!match?.[1]) return null
  const raw = match[1]
  const userId = parseCompatibilityMessageRecipientId(raw)
  if (userId !== null) return { kind: "userId", userId }
  if (/^\d+$/u.test(raw)) return null
  const username = parseCompatibilityMessageRecipientUsername(raw)
  if (username === null) return null
  return { kind: "username", username }
}
