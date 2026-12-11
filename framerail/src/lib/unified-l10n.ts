/**
 * Unified constant-key localization catalog shared with Deepwell Fluent
 * message IDs.
 */

export const MESSAGE_KEYS = {
  CLOSE_WINDOW_PROMPT: "close-window-prompt",
  SAVE_PAGE_ACTION: "save-page-action",
  CANCEL_ACTION: "cancel-action",
  CONFIRM_DELETE_TITLE: "confirm-delete-title",
  STATUS_OPERATIONAL: "status-operational",
  STATUS_DEGRADED: "status-degraded",
  STATUS_OUTAGE: "status-outage",
  SPELLCHECK_ADD_WORD: "spellcheck-add-word",
  SHEAF_TOGGLE_PREVIEW: "sheaf-toggle-preview"
} as const

export type MessageKeyName = keyof typeof MESSAGE_KEYS
export type FluentMessageId = (typeof MESSAGE_KEYS)[MessageKeyName]

const CORE_BUNDLES: Readonly<
  Record<string, Readonly<Partial<Record<FluentMessageId, string>>>>
> = {
  en: {
    "close-window-prompt": "Close window",
    "save-page-action": "Save",
    "cancel-action": "Cancel",
    "confirm-delete-title": "Confirm deletion",
    "status-operational": "Operational",
    "status-degraded": "Degraded performance",
    "status-outage": "Service outage",
    "spellcheck-add-word": "Add to personal dictionary",
    "sheaf-toggle-preview": "Toggle preview"
  },
  pl: {
    "close-window-prompt": "Zamknij okno"
  },
  ja: {
    "close-window-prompt": "ウィンドウを閉じる"
  }
}

export function resolveUnifiedMessage(
  key: MessageKeyName,
  preferredLocales: readonly string[] = ["en"]
): string {
  const id = MESSAGE_KEYS[key]
  for (const rawLocale of preferredLocales) {
    const normalized = rawLocale.trim().toLowerCase()
    const exact = CORE_BUNDLES[normalized]?.[id]
    if (exact !== undefined) return exact
    const base = normalized.split("-")[0]
    const baseMatch = CORE_BUNDLES[base]?.[id]
    if (baseMatch !== undefined) return baseMatch
  }
  return CORE_BUNDLES.en[id] ?? id
}

const LEGACY_MARKER_SEPARATOR = ":"
const LEGACY_SHORT_UNTRANSLATED_PREFIX = `UT${LEGACY_MARKER_SEPARATOR}`
const LEGACY_LONG_UNTRANSLATED_PREFIX = `UNTRANSLATED${LEGACY_MARKER_SEPARATOR}`

export function hasUntranslatedPlaceholder(text: string): boolean {
  const trimmed = text.trimStart()
  return (
    trimmed.startsWith(LEGACY_SHORT_UNTRANSLATED_PREFIX) ||
    trimmed.startsWith(LEGACY_LONG_UNTRANSLATED_PREFIX)
  )
}
