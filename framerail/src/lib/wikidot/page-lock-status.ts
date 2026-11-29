export interface PageLockStatus {
  lock_present: boolean
  can_edit: boolean
  lock_type: string | null
  reason: string
  expires_at: string | null
}

export interface EditPermissionResult {
  can_edit: boolean
  lock_status?: PageLockStatus | null
}

export const activePageLock = (
  status: PageLockStatus | null | undefined
): PageLockStatus | null => (status?.lock_present ? status : null)
