const UNAUTHENTICATED_STATUS = 401

export const isUnauthenticatedFailure = (failure: unknown): boolean =>
  (failure as { status?: unknown } | null | undefined)?.status === UNAUTHENTICATED_STATUS

export const editFailureMessage = (
  failure: unknown,
  {
    signedIn,
    sessionExpired,
    fallback
  }: { signedIn: boolean; sessionExpired: string; fallback: string }
): string => {
  if (signedIn && isUnauthenticatedFailure(failure)) return sessionExpired
  const message = (failure as { message?: unknown } | null | undefined)?.message
  return typeof message === "string" ? message : fallback
}
