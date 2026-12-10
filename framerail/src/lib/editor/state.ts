/**
 * Serialization and restoration helpers for Sheaf / WikitextEditor state.
 */

export const SHEAF_STATE_VERSION = 1
export const DEFAULT_SHEAF_STATE_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000
const STORAGE_PREFIX = "wikijump:sheaf-state:v1:"

export interface SerializedSheafState {
  version: number
  key: string
  savedAt: number
  doc: string
  selectionAnchor: number
  selectionHead: number
  scrollTop: number
  scrollLeft: number
  title?: string
  comments?: string
}

export interface StorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

/**
 * Builds a deterministic storage key for a site and page slug.
 *
 * @param siteSlug - Site subdomain or identifier
 * @param pageSlug - Page slug being edited
 * @returns Namespaced localStorage key
 */
export function buildSheafStateKey(siteSlug: string, pageSlug: string): string {
  const site = siteSlug.trim().toLowerCase() || "default"
  const page = pageSlug.trim().toLowerCase() || "new"
  return `${STORAGE_PREFIX}${site}:${page}`
}

/**
 * Clamps a serialized selection range to the bounds of a document.
 *
 * @param anchor - Saved selection anchor offset
 * @param head - Saved selection head offset
 * @param docLength - Length of the target document
 * @returns Safe selection offsets within `[0, docLength]`
 */
export function clampSelectionToDoc(
  anchor: number,
  head: number,
  docLength: number
): { anchor: number; head: number } {
  const limit = Math.max(0, Math.floor(docLength))
  const safeAnchor = Number.isFinite(anchor)
    ? Math.min(Math.max(0, Math.floor(anchor)), limit)
    : 0
  const safeHead = Number.isFinite(head)
    ? Math.min(Math.max(0, Math.floor(head)), limit)
    : safeAnchor
  return { anchor: safeAnchor, head: safeHead }
}

/**
 * Serializes editor view state to JSON-safe storage.
 *
 * @param storage - Storage backend (for example `window.localStorage`)
 * @param state - Editor snapshot to persist
 * @returns `true` if persisted cleanly, `false` on storage errors
 */
export function saveSheafState(
  storage: StorageLike | null | undefined,
  state: SerializedSheafState
): boolean {
  if (!storage || !state.key) return false
  try {
    storage.setItem(state.key, JSON.stringify(state))
    return true
  } catch {
    return false
  }
}

/**
 * Loads and validates a previously persisted editor snapshot.
 *
 * @param storage - Storage backend to read from
 * @param key - Namespaced storage key
 * @param maxAgeMs - Maximum age before discarding stale state
 * @param nowMs - Current epoch timestamp in milliseconds
 * @returns Restored snapshot or `null` if missing, invalid, or expired
 */
export function loadSheafState(
  storage: StorageLike | null | undefined,
  key: string,
  maxAgeMs = DEFAULT_SHEAF_STATE_MAX_AGE_MS,
  nowMs = Date.now()
): SerializedSheafState | null {
  if (!storage || !key) return null
  try {
    const raw = storage.getItem(key)
    if (!raw) return null
    const parsed = JSON.parse(raw) as Partial<SerializedSheafState> | null
    if (
      parsed?.version !== SHEAF_STATE_VERSION ||
      typeof parsed.doc !== "string" ||
      typeof parsed.savedAt !== "number"
    ) {
      return null
    }
    if (nowMs - parsed.savedAt > maxAgeMs) {
      storage.removeItem(key)
      return null
    }
    const selection = clampSelectionToDoc(
      parsed.selectionAnchor ?? 0,
      parsed.selectionHead ?? 0,
      parsed.doc.length
    )
    return {
      version: SHEAF_STATE_VERSION,
      key,
      savedAt: parsed.savedAt,
      doc: parsed.doc,
      selectionAnchor: selection.anchor,
      selectionHead: selection.head,
      scrollTop:
        typeof parsed.scrollTop === "number" && Number.isFinite(parsed.scrollTop)
          ? Math.max(0, parsed.scrollTop)
          : 0,
      scrollLeft:
        typeof parsed.scrollLeft === "number" && Number.isFinite(parsed.scrollLeft)
          ? Math.max(0, parsed.scrollLeft)
          : 0,
      ...(typeof parsed.title === "string" ? { title: parsed.title } : {}),
      ...(typeof parsed.comments === "string" ? { comments: parsed.comments } : {})
    }
  } catch {
    return null
  }
}

/**
 * Clears persisted editor state for a key.
 *
 * @param storage - Storage backend
 * @param key - Namespaced storage key
 */
export function clearSheafState(
  storage: StorageLike | null | undefined,
  key: string
): void {
  if (!storage || !key) return
  try {
    storage.removeItem(key)
  } catch {
    // Storage may be unavailable in restricted contexts.
  }
}
