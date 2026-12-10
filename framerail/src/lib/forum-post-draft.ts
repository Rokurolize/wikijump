export interface StorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

export interface ForumPostDraftScope {
  siteId: number
  threadId: number
  parentPostId?: number | null
  postId?: number | null
}

export interface ForumPostDraft {
  title: string
  source: string
  updatedAt: number
  failedSubmission: boolean
  lastError?: string
}

export interface ForumCollapsibleRecommendation {
  wordCount: number
  wordLimit: number | null
  hasCollapsible: boolean
  recommendCollapsible: boolean
  message: string | null
}

export type ForumPostSubmissionResult<T> =
  { ok: true; value: T } | { ok: false; draftPreserved: boolean; error: string }

export const DEFAULT_FORUM_DRAFT_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000

const DRAFT_KEY_PREFIX = "wj:forum-post-draft:v1"

export function forumPostDraftKey(scope: ForumPostDraftScope): string {
  if (scope.postId !== null && scope.postId !== undefined) {
    return `${DRAFT_KEY_PREFIX}:site:${scope.siteId}:thread:${scope.threadId}:edit:${scope.postId}`
  }
  const parentPart =
    scope.parentPostId !== null && scope.parentPostId !== undefined
      ? String(scope.parentPostId)
      : "root"
  return `${DRAFT_KEY_PREFIX}:site:${scope.siteId}:thread:${scope.threadId}:parent:${parentPart}`
}

export function saveForumPostDraft(
  storage: StorageLike | null | undefined,
  scope: ForumPostDraftScope,
  draft: Omit<ForumPostDraft, "updatedAt"> & { updatedAt?: number }
): boolean {
  if (!storage) return false
  if (draft.title.trim() === "" && draft.source.trim() === "") {
    clearForumPostDraft(storage, scope)
    return false
  }
  const payload: ForumPostDraft = {
    title: draft.title,
    source: draft.source,
    updatedAt: draft.updatedAt ?? Date.now(),
    failedSubmission: draft.failedSubmission,
    ...(draft.lastError ? { lastError: draft.lastError } : {})
  }
  try {
    storage.setItem(forumPostDraftKey(scope), JSON.stringify(payload))
    return true
  } catch {
    return false
  }
}

export function loadForumPostDraft(
  storage: StorageLike | null | undefined,
  scope: ForumPostDraftScope,
  nowMs: number = Date.now(),
  maxAgeMs: number = DEFAULT_FORUM_DRAFT_MAX_AGE_MS
): ForumPostDraft | null {
  if (!storage) return null
  const key = forumPostDraftKey(scope)
  let raw: string | null
  try {
    raw = storage.getItem(key)
  } catch {
    return null
  }
  if (!raw) return null
  try {
    const parsed = JSON.parse(raw) as Partial<ForumPostDraft>
    if (
      typeof parsed.title !== "string" ||
      typeof parsed.source !== "string" ||
      typeof parsed.updatedAt !== "number"
    ) {
      clearForumPostDraft(storage, scope)
      return null
    }
    if (maxAgeMs > 0 && nowMs - parsed.updatedAt > maxAgeMs) {
      clearForumPostDraft(storage, scope)
      return null
    }
    return {
      title: parsed.title,
      source: parsed.source,
      updatedAt: parsed.updatedAt,
      failedSubmission: Boolean(parsed.failedSubmission),
      ...(typeof parsed.lastError === "string" ? { lastError: parsed.lastError } : {})
    }
  } catch {
    clearForumPostDraft(storage, scope)
    return null
  }
}

export function clearForumPostDraft(
  storage: StorageLike | null | undefined,
  scope: ForumPostDraftScope
): void {
  if (!storage) return
  try {
    storage.removeItem(forumPostDraftKey(scope))
  } catch {
    // Storage may be unavailable in restricted contexts.
  }
}

export async function submitForumPostWithRecovery<T>(
  storage: StorageLike | null | undefined,
  scope: ForumPostDraftScope,
  input: { title: string; source: string },
  submit: () => Promise<T>,
  nowMs: () => number = Date.now
): Promise<ForumPostSubmissionResult<T>> {
  saveForumPostDraft(storage, scope, {
    title: input.title,
    source: input.source,
    updatedAt: nowMs(),
    failedSubmission: false
  })

  try {
    const value = await submit()
    clearForumPostDraft(storage, scope)
    return { ok: true, value }
  } catch (err) {
    const message =
      err instanceof Error && err.message.trim() !== ""
        ? err.message
        : "Network error while submitting forum post."
    const draftPreserved = saveForumPostDraft(storage, scope, {
      title: input.title,
      source: input.source,
      updatedAt: nowMs(),
      failedSubmission: true,
      lastError: message
    })
    return { ok: false, draftPreserved, error: message }
  }
}

export function countForumPostWords(source: string): number {
  const trimmed = source.trim()
  if (trimmed === "") return 0
  return trimmed.split(/\s+/u).length
}

export function hasForumCollapsible(source: string): boolean {
  return source.toLowerCase().includes("[[collapsible")
}

export function evaluateForumCollapsibleRecommendation(
  source: string,
  softWordLimit: number | null | undefined
): ForumCollapsibleRecommendation {
  const wordCount = countForumPostWords(source)
  const hasCollapsible = hasForumCollapsible(source)
  const wordLimit =
    typeof softWordLimit === "number" &&
    Number.isFinite(softWordLimit) &&
    softWordLimit > 0
      ? Math.floor(softWordLimit)
      : null
  const recommendCollapsible =
    wordLimit !== null && wordCount > wordLimit && !hasCollapsible
  const message = recommendCollapsible
    ? `Your post is ${wordCount} words (above this site's ${wordLimit}-word guideline). Consider wrapping long sections in a [[collapsible]] block.`
    : null
  return {
    wordCount,
    wordLimit,
    hasCollapsible,
    recommendCollapsible,
    message
  }
}
