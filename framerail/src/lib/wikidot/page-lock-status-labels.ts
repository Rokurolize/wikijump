import { page } from "$app/state"

import { interpolateEditorLabel, localizedEditorLabel } from "./localized-editor-label.ts"

const internationalization = () =>
  (page.data?.internationalization ?? page.error?.internationalization ?? {}) as Record<
    string,
    string | undefined
  >

export const currentPageLockStatusLabels = () => {
  const catalogue = internationalization()
  return {
    lockStatus: localizedEditorLabel(
      catalogue,
      "editor-lock-status",
      "This page is locked."
    ),
    lockStatusEditable: localizedEditorLabel(
      catalogue,
      "editor-lock-status-editable",
      "You have permission to edit this page despite the lock."
    ),
    lockReasonNone: localizedEditorLabel(
      catalogue,
      "editor-lock-reason-none",
      "no reason given"
    )
  }
}

export const formatPageLockStatusReason = (reason: string) =>
  interpolateEditorLabel(
    localizedEditorLabel(
      internationalization(),
      "editor-lock-status-reason",
      "Reason: { $reason }"
    ),
    { reason }
  )
