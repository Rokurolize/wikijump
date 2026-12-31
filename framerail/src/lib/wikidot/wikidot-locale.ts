import { interpolateEditorLabel, localizedEditorLabel } from "./localized-editor-label.ts"
import type { EditPermissionResult } from "./page-lock-status.ts"

export const normalizeWikidotLocale = (locale: string | null | undefined): string =>
  `${locale ?? ""}`.toLowerCase().replaceAll("_", "-")

export const isJapaneseWikidotLocale = (locale: string | null | undefined): boolean => {
  const normalized = normalizeWikidotLocale(locale)
  return normalized === "ja" || normalized.startsWith("ja-") || normalized === "jp"
}

export const isEnglishWikidotLocale = (locale: string | null | undefined): boolean => {
  const normalized = normalizeWikidotLocale(locale)
  return normalized === "en" || normalized.startsWith("en-")
}

export const editPermissionDeniedDialog = (
  locale: string | null | undefined
): {
  title: string
  message: string
  extraMessage: string
  actionLink: { href: string; label: string }
  inlineActionLink: boolean
  closeLabel: string
} | null => {
  if (!isEnglishWikidotLocale(locale)) return null
  return {
    title: "Permission error",
    message: "Please note:",
    extraMessage:
      "Sorry, you can not edit this page. Only members of this site, owner (creator) of this page, site administrators and perhaps selected moderators are allowed to do it.",
    actionLink: { href: "#action:login", label: "Sign in as Wikidot user" },
    inlineActionLink: true,
    closeLabel: "close message"
  }
}

export interface EditLockDeniedDialog {
  state: boolean
  title: string | null
  message: string | null
  extraMessage: string | null
  closeLabel: string | null
  data: null
}

export const editLockDeniedDialog = (
  internationalization: Record<string, string | undefined> | undefined,
  result: EditPermissionResult | null | undefined
): EditLockDeniedDialog | null => {
  const status = result?.lock_status
  if (!status?.lock_present || status.can_edit || result?.can_edit) return null

  const reason = status.reason?.trim()
    ? status.reason.trim()
    : localizedEditorLabel(
        internationalization,
        "editor-lock-reason-none",
        "no reason given"
      )

  return {
    state: true,
    title: localizedEditorLabel(
      internationalization,
      "editor-lock-denied-title",
      "Page locked"
    ),
    message: localizedEditorLabel(
      internationalization,
      "editor-lock-denied-lead-in",
      "Please note:"
    ),
    extraMessage: interpolateEditorLabel(
      localizedEditorLabel(
        internationalization,
        "editor-lock-denied-message",
        "This page is locked, so you cannot edit it. Reason: { $reason }"
      ),
      { reason }
    ),
    closeLabel: internationalization?.close ?? null,
    data: null
  }
}

export const editPermissionDeniedMessage = (
  locale: string | null | undefined
): string => {
  const normalized = normalizeWikidotLocale(locale)
  if (isJapaneseWikidotLocale(normalized)) return "このページを編集する権限がありません。"

  const language = normalized.split("-", 1)[0]
  if (language === "ko") return "이 페이지를 편집할 권한이 없습니다."
  if (language === "zh") {
    return /^(zh-hant|zh-tw|zh-hk|zh-mo)(-|$)/u.test(normalized)
      ? "您沒有權限編輯此頁面。"
      : "您没有权限编辑此页面。"
  }

  return "You don't have permission to edit this page."
}

export interface EditDeniedPopup {
  state: boolean
  title?: string | null
  leadIn?: string | null
  message: string | null
  extraMessage?: string | null
  actionLink?: { href: string; label: string } | null
  inlineActionLink?: boolean | null
  closeLabel?: string | null
  data: unknown | null
}

export const editDeniedPopup = (
  result: EditPermissionResult | null | undefined,
  internationalization: Record<string, string | undefined> | undefined,
  locale: string | null | undefined
): EditDeniedPopup => {
  const lockDialog = editLockDeniedDialog(internationalization, result)
  if (lockDialog) return lockDialog

  const deniedDialog = editPermissionDeniedDialog(locale)
  if (deniedDialog) return { state: true, ...deniedDialog, data: null }

  return {
    state: true,
    message: editPermissionDeniedMessage(locale),
    data: null
  }
}

export const createPageDeniedMessage = (): string =>
  "Sorry, you can not create a new page in this category. Only members of this site, site administrators and perhaps selected moderators are allowed to do it."

export const movePermissionDeniedMessage = (): string =>
  "You don't have permission to move this page."

export const deletePermissionDeniedMessage = (): string =>
  "You don't have permission to delete this page."

/**
 * Wikidot exposes `ja-corrections` as a site language identifier, but it
 * is not a valid BCP 47 locale and JavaScript's Intl APIs reject it.
 * Preserve the raw identifier at the Wikidot compatibility boundary and
 * use Japanese only when passing locale preferences to Intl.
 */
export const toIntlLocales = (locales: string[]): string[] =>
  locales.map((locale) =>
    locale.toLowerCase().replaceAll("_", "-") === "ja-corrections" ? "ja" : locale
  )
