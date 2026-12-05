import type { Locales } from "$lib/types"

export type PrivateMessageErrorKey =
  | "private-messages.error-body"
  | "private-messages.error-recipient-blocked"
  | "private-messages.error-recipient-missing"
  | "private-messages.error-recipients"
  | "private-messages.error-send"
  | "private-messages.error-send-rate-limited"
  | "private-messages.error-subject"
  | "private-messages.missing"

type PrivateMessageCopyKey =
  | "cancel"
  | "save"
  | "send"
  | "private-messages.apply"
  | "private-messages.body"
  | "private-messages.date"
  | "private-messages.from"
  | "private-messages.mark-read"
  | "private-messages.mark-unread"
  | "private-messages.next"
  | "private-messages.page-size"
  | "private-messages.previous"
  | "private-messages.read"
  | "private-messages.recipients"
  | "private-messages.recipients-help"
  | "private-messages.subject"
  | "private-messages.to"
  | "private-messages.unread"
  | PrivateMessageErrorKey

export type PrivateMessageCopy = Pick<Partial<Locales>, PrivateMessageCopyKey>

export interface PrivateMessageViewData {
  internationalization?: PrivateMessageCopy
  locales?: readonly string[]
}

export interface PrivateMessageComposeForm {
  composeKey?: string
  draftId?: string
  errorKey?: string
  message?: string
  recipients?: string
  subject?: string
  wikitext?: string
}
