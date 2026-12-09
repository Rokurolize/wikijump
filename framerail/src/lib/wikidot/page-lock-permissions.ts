export type NormalizedPageLockType = "permission-only" | "author-or-permission-only"

export type LockTypeLabelKey =
  "wiki-page-lock.permission-only" | "wiki-page-lock.author-or-permission-only"

export type LockTypeDescriptionKey =
  "wiki-page-lock.permission-only-text" | "wiki-page-lock.author-or-permission-only-text"

export interface LockPermissionDisplay {
  lockType: NormalizedPageLockType
  labelKey: LockTypeLabelKey
  descriptionKey: LockTypeDescriptionKey
  label: string
  description: string
}

const DEFAULT_LABELS: Record<LockTypeLabelKey, string> = {
  "wiki-page-lock.permission-only": "Permission Only",
  "wiki-page-lock.author-or-permission-only": "Permission/Author Only"
}

const DEFAULT_DESCRIPTIONS: Record<LockTypeDescriptionKey, string> = {
  "wiki-page-lock.permission-only-text":
    "Only site administrators, moderators or members with lock bypass permission, whitelisted users, or users with an active temporary release can edit.",
  "wiki-page-lock.author-or-permission-only-text":
    "Only site members who are page authors, site administrators, moderators or members with lock bypass permission, whitelisted users, or users with an active temporary release can edit."
}

export function normalizePageLockType(
  lockType: string | null | undefined
): NormalizedPageLockType {
  return lockType === "author-or-permission-only"
    ? "author-or-permission-only"
    : "permission-only"
}

export function resolveLockPermissionDisplay(
  lockType: string | null | undefined,
  internationalization?: Partial<
    Record<LockTypeLabelKey | LockTypeDescriptionKey, string>
  >
): LockPermissionDisplay {
  const normalized = normalizePageLockType(lockType)
  const labelKey: LockTypeLabelKey =
    normalized === "author-or-permission-only"
      ? "wiki-page-lock.author-or-permission-only"
      : "wiki-page-lock.permission-only"
  const descriptionKey: LockTypeDescriptionKey =
    normalized === "author-or-permission-only"
      ? "wiki-page-lock.author-or-permission-only-text"
      : "wiki-page-lock.permission-only-text"

  return {
    lockType: normalized,
    labelKey,
    descriptionKey,
    label: internationalization?.[labelKey] ?? DEFAULT_LABELS[labelKey],
    description:
      internationalization?.[descriptionKey] ?? DEFAULT_DESCRIPTIONS[descriptionKey]
  }
}
