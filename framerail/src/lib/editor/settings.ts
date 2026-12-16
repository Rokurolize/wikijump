/** User-configurable settings for the Sheaf / WikitextEditor experience. */

import type { StorageLike } from "./state"

export const SHEAF_SETTINGS_STORAGE_KEY = "wikijump:sheaf-settings:v1"

export interface SheafSettings {
  gutters: boolean
  spellcheck: boolean
  spellcheckNearCursor: boolean
  lineWrapping: boolean
  darkMode: boolean
  debugMode: boolean
  restoreState: boolean
  rtlPreview: boolean
}

export const DEFAULT_SHEAF_SETTINGS: Readonly<SheafSettings> = Object.freeze({
  gutters: true,
  spellcheck: true,
  spellcheckNearCursor: false,
  lineWrapping: true,
  darkMode: false,
  debugMode: false,
  restoreState: true,
  rtlPreview: false
})

/**
 * Normalizes partial or untrusted settings input onto safe boolean
 * defaults.
 *
 * @param raw - Untrusted settings object
 * @returns Complete validated `SheafSettings` object
 */
export function normalizeSheafSettings(
  raw: Partial<Record<keyof SheafSettings, unknown>> | null | undefined
): SheafSettings {
  if (!raw || typeof raw !== "object") {
    return { ...DEFAULT_SHEAF_SETTINGS }
  }
  return {
    gutters:
      typeof raw.gutters === "boolean" ? raw.gutters : DEFAULT_SHEAF_SETTINGS.gutters,
    spellcheck:
      typeof raw.spellcheck === "boolean"
        ? raw.spellcheck
        : DEFAULT_SHEAF_SETTINGS.spellcheck,
    spellcheckNearCursor:
      typeof raw.spellcheckNearCursor === "boolean"
        ? raw.spellcheckNearCursor
        : DEFAULT_SHEAF_SETTINGS.spellcheckNearCursor,
    lineWrapping:
      typeof raw.lineWrapping === "boolean"
        ? raw.lineWrapping
        : DEFAULT_SHEAF_SETTINGS.lineWrapping,
    darkMode:
      typeof raw.darkMode === "boolean" ? raw.darkMode : DEFAULT_SHEAF_SETTINGS.darkMode,
    debugMode:
      typeof raw.debugMode === "boolean"
        ? raw.debugMode
        : DEFAULT_SHEAF_SETTINGS.debugMode,
    restoreState:
      typeof raw.restoreState === "boolean"
        ? raw.restoreState
        : DEFAULT_SHEAF_SETTINGS.restoreState,
    rtlPreview:
      typeof raw.rtlPreview === "boolean"
        ? raw.rtlPreview
        : DEFAULT_SHEAF_SETTINGS.rtlPreview
  }
}

/**
 * Loads Sheaf settings from storage, falling back to defaults.
 *
 * @param storage - Storage backend
 * @returns Loaded or default `SheafSettings`
 */
export function loadSheafSettings(
  storage: StorageLike | null | undefined
): SheafSettings {
  if (!storage) return { ...DEFAULT_SHEAF_SETTINGS }
  try {
    const raw = storage.getItem(SHEAF_SETTINGS_STORAGE_KEY)
    if (!raw) return { ...DEFAULT_SHEAF_SETTINGS }
    return normalizeSheafSettings(JSON.parse(raw))
  } catch {
    return { ...DEFAULT_SHEAF_SETTINGS }
  }
}

/**
 * Persists Sheaf settings to storage.
 *
 * @param storage - Storage backend
 * @param settings - Settings to persist
 * @returns `true` if saved, `false` on storage failure
 */
export function saveSheafSettings(
  storage: StorageLike | null | undefined,
  settings: SheafSettings
): boolean {
  if (!storage) return false
  try {
    storage.setItem(SHEAF_SETTINGS_STORAGE_KEY, JSON.stringify(settings))
    return true
  } catch {
    return false
  }
}
