export const COMPATIBILITY_PRIVATE_MESSAGES_PATH = "/account/messages"

export const compatibilityPrivateMessageDestination = (userId: number) =>
  `${COMPATIBILITY_PRIVATE_MESSAGES_PATH}#/new/${userId}`

export const parseCompatibilityMessageRecipientId = (value: string | null) => {
  if (!value || !/^[1-9]\d*$/u.test(value)) return null
  const recipientId = Number(value)
  return Number.isSafeInteger(recipientId) ? recipientId : null
}

export const parseCompatibilityNewMessageHash = (hash: string) => {
  const match = /^#\/new\/([1-9]\d*)$/u.exec(hash)
  return parseCompatibilityMessageRecipientId(match?.[1] ?? null)
}
