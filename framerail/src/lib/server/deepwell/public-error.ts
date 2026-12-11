export const DEEPWELL_USER_EXISTS = 2100
export const DEEPWELL_INVALID_AUTHENTICATION = 3000
export const DEEPWELL_SESSION_INVALID = 3001
export const DEEPWELL_NOT_AUTHENTICATED = 3007
export const DEEPWELL_PERMISSION_DENIED = 3106
export const DEEPWELL_NOT_LATEST_REVISION_ID = 4303
export const DEEPWELL_PAGE_EDIT_LOCK_CONFLICT = 4304
export const DEEPWELL_PAGE_EDIT_LOCK_MISSING = 4305
export const DEEPWELL_ROLE_REVISION_CONFLICT = 3110
export const DEEPWELL_USER_REVISION_CONFLICT = 4112
export const DEEPWELL_USER_CONTACT_TARGET_UNAVAILABLE = 4115
export const DEEPWELL_USER_BLOCKED_USER = 6100
export const DEEPWELL_INVALID_REGISTRATION_CHALLENGE = 4114
export const DEEPWELL_RATE_LIMITED = 1203
export const DEEPWELL_FILTER_VIOLATION = 5100
export const DEEPWELL_LOCALE_MESSAGE_MISSING = 5002
export const DEEPWELL_MESSAGE_NOT_FOUND = 2014
export const DEEPWELL_MESSAGE_DRAFT_NOT_FOUND = 2015
export const DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT = 2030
export const DEEPWELL_MESSAGE_DELETED = 2033
export const DEEPWELL_SITE_NOT_FOUND = 2004
export const DEEPWELL_PAGE_NOT_FOUND = 2005
export const DEEPWELL_SITE_BLOCK_MEMBER = 6102
export const DEEPWELL_FORUM_DISABLED = 1328
export const DEEPWELL_PAGE_HOLD_ACTIVE = 2109

export const isForumDisabledError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_FORUM_DISABLED

export const isUserExistsError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_USER_EXISTS

export const isInvalidRegistrationChallengeError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_INVALID_REGISTRATION_CHALLENGE

export const isRateLimitedError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_RATE_LIMITED

export const isNotLatestRevisionIdError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_NOT_LATEST_REVISION_ID

export const isPageEditLockConflictError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_PAGE_EDIT_LOCK_CONFLICT

export const isPageEditLockMissingError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_PAGE_EDIT_LOCK_MISSING

export const isUserRevisionConflictError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_USER_REVISION_CONFLICT

export const isUserContactTargetUnavailableError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_USER_CONTACT_TARGET_UNAVAILABLE

export const isUserBlockedUserError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_USER_BLOCKED_USER

export const isRoleRevisionConflictError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_ROLE_REVISION_CONFLICT

export const isMissingLocaleMessageError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_LOCALE_MESSAGE_MISSING

export const isInvalidAuthenticationError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_INVALID_AUTHENTICATION

export const isInvalidSessionTokenError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_SESSION_INVALID

export const isNotAuthenticatedError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_NOT_AUTHENTICATED

export const isPermissionDeniedError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_PERMISSION_DENIED

export const isMessageDeletedError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_MESSAGE_DELETED

export const isSiteNotFoundError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_SITE_NOT_FOUND

export const isPageNotFoundError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_PAGE_NOT_FOUND

export const isPageHoldActiveError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  error.code === DEEPWELL_PAGE_HOLD_ACTIVE

const PUBLIC_STRUCTURED_ERROR_CODES = new Set<number>([
  DEEPWELL_PAGE_HOLD_ACTIVE,
  DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT
])

export const stripPrivateDeepwellErrorData = <T>(response: T): T => {
  if (Array.isArray(response)) {
    return response.map(stripPrivateDeepwellErrorData) as T
  }

  if (response === null || typeof response !== "object") return response

  const error = (response as { error?: unknown }).error
  if (error === null || typeof error !== "object" || Array.isArray(error)) {
    return response
  }

  const errorObject = error as Record<string, unknown>
  if (!("data" in errorObject) || typeof errorObject.data === "string") {
    return response
  }

  if (
    typeof errorObject.code === "number" &&
    PUBLIC_STRUCTURED_ERROR_CODES.has(errorObject.code)
  ) {
    return response
  }

  const publicError = { ...errorObject }
  delete publicError.data
  return { ...response, error: publicError } as T
}

export const isMessageNotFoundError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  (error.code === DEEPWELL_MESSAGE_NOT_FOUND ||
    error.code === DEEPWELL_MESSAGE_DRAFT_NOT_FOUND)

export const isMessageDraftAlreadySentError = (error: unknown): boolean =>
  error !== null &&
  typeof error === "object" &&
  "code" in error &&
  (error as { code?: unknown }).code === DEEPWELL_MESSAGE_DRAFT_ALREADY_SENT

export const messageDraftAlreadySentRecordId = (error: unknown): string | null => {
  if (!isMessageDraftAlreadySentError(error)) return null
  const data = (error as { data?: unknown }).data
  if (data === null || typeof data !== "object") return null
  const extra = (data as { extra?: unknown }).extra
  const items = Array.isArray(extra) ? extra : [extra]
  for (const item of items) {
    if (item !== null && typeof item === "object") {
      const recordId = (item as { record_id?: unknown }).record_id
      if (typeof recordId === "string" && recordId.length > 0) return recordId
    }
  }
  return null
}
