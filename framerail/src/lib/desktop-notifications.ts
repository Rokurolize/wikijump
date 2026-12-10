export interface DesktopNotificationMessage {
  record_id: string
  subject: string
  sender_name: string | null
  flag_read: boolean
  flag_inbox: boolean
}

export type NotificationDisplayMode = "standard" | "subtle" | "badge-only" | "muted"

export interface DesktopNotificationDecisionInput {
  enabled: boolean
  displayMode?: NotificationDisplayMode
  permission: NotificationPermission | "unsupported"
  messages: DesktopNotificationMessage[]
  seenRecordIds: ReadonlySet<string>
  initialized: boolean
}

export interface DesktopNotificationDecision {
  notify: DesktopNotificationMessage[]
  nextSeenRecordIds: Set<string>
  nextInitialized: boolean
}

export function decideInboxDesktopNotifications(
  input: DesktopNotificationDecisionInput
): DesktopNotificationDecision {
  const nextSeenRecordIds = new Set(input.seenRecordIds)
  const unreadInbox = input.messages.filter(
    (message) => message.flag_inbox && !message.flag_read
  )
  for (const message of unreadInbox) {
    nextSeenRecordIds.add(message.record_id)
  }

  const suppressedByDisplayMode =
    input.displayMode === "badge-only" || input.displayMode === "muted"
  if (
    !input.enabled ||
    suppressedByDisplayMode ||
    input.permission !== "granted" ||
    !input.initialized
  ) {
    return {
      notify: [],
      nextSeenRecordIds,
      nextInitialized: true
    }
  }

  const notify = unreadInbox.filter(
    (message) => !input.seenRecordIds.has(message.record_id)
  )
  return {
    notify,
    nextSeenRecordIds,
    nextInitialized: true
  }
}

const SEEN_STORAGE_KEY = "wikijump.desktop-notifications.seen"
const INIT_STORAGE_KEY = "wikijump.desktop-notifications.initialized"

function loadSeenRecordIds(): Set<string> {
  if (typeof sessionStorage === "undefined") return new Set()
  try {
    const raw = sessionStorage.getItem(SEEN_STORAGE_KEY)
    if (!raw) return new Set()
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return new Set()
    return new Set(parsed.filter((value): value is string => typeof value === "string"))
  } catch {
    return new Set()
  }
}

function storeSeenRecordIds(seenRecordIds: ReadonlySet<string>): void {
  if (typeof sessionStorage === "undefined") return
  try {
    sessionStorage.setItem(SEEN_STORAGE_KEY, JSON.stringify([...seenRecordIds]))
  } catch {
    // Ignore storage failures; notifications remain functional.
  }
}

function loadInitialized(): boolean {
  if (typeof sessionStorage === "undefined") return false
  try {
    return sessionStorage.getItem(INIT_STORAGE_KEY) === "1"
  } catch {
    return false
  }
}

function storeInitialized(): void {
  if (typeof sessionStorage === "undefined") return
  try {
    sessionStorage.setItem(INIT_STORAGE_KEY, "1")
  } catch {
    // Ignore storage failures; notifications remain functional.
  }
}

export function observeInboxDesktopNotifications(input: {
  enabled: boolean
  displayMode?: NotificationDisplayMode
  messages: DesktopNotificationMessage[]
  title: (message: DesktopNotificationMessage) => string
}): void {
  if (typeof window === "undefined") return
  const permission: NotificationPermission | "unsupported" =
    typeof Notification === "undefined" ? "unsupported" : Notification.permission
  const decision = decideInboxDesktopNotifications({
    enabled: input.enabled,
    displayMode: input.displayMode,
    permission,
    messages: input.messages,
    seenRecordIds: loadSeenRecordIds(),
    initialized: loadInitialized()
  })
  storeSeenRecordIds(decision.nextSeenRecordIds)
  if (decision.nextInitialized) storeInitialized()
  if (permission !== "granted") return
  for (const message of decision.notify) {
    try {
      new Notification(input.title(message), { tag: `wj-pm-${message.record_id}` })
    } catch {
      // Ignore notification failures; the inbox UI remains functional.
    }
  }
}
