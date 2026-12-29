import { page } from "$app/state"

import { editFailureMessage } from "./edit-failure-message"
import {
  buildEditorLabels,
  interpolateEditorLabel,
  type EditorCatalogue,
  type EditorLabelId,
  type EditorLabels
} from "./editor-labels"

export const currentEditorLabels = (): EditorLabels =>
  buildEditorLabels(
    (page.data?.internationalization ??
      page.error?.internationalization ??
      {}) as EditorCatalogue
  )

export const formatEditorLabel = (
  labels: EditorLabels,
  id: EditorLabelId,
  variables: Record<string, string | number> = {}
): string => interpolateEditorLabel(labels[id], variables)

export const currentEditFailureMessage = (
  failure: unknown,
  fallback = currentEditorLabels().lockRequestFailure
): string =>
  editFailureMessage(failure, {
    signedIn: Boolean(page.data?.user_session ?? page.error?.user_session),
    sessionExpired: currentEditorLabels().sessionExpired,
    fallback
  })
