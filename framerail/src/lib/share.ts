export interface SharePayload {
  title?: string
  text?: string
  url: string
}

export type ShareOutcome = "shared" | "copied" | "cancelled" | "failed"

export interface ShareNavigator {
  share?: (data: ShareData) => Promise<void>
  canShare?: (data?: ShareData) => boolean
  clipboard?: {
    writeText?: (text: string) => Promise<void>
  }
}

function isAbortError(error: unknown): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    "name" in error &&
    (error as { name?: unknown }).name === "AbortError"
  )
}

function buildShareData(payload: SharePayload): ShareData {
  const data: ShareData = { url: payload.url }
  const title = payload.title?.trim()
  const text = payload.text?.trim()
  if (title) data.title = title
  if (text) data.text = text
  return data
}

export async function shareLink(
  payload: SharePayload,
  nav?: ShareNavigator
): Promise<ShareOutcome> {
  const targetNavigator =
    nav ?? (typeof navigator !== "undefined" ? navigator : undefined)
  const shareData = buildShareData(payload)

  if (
    typeof targetNavigator?.share === "function" &&
    (typeof targetNavigator.canShare !== "function" ||
      targetNavigator.canShare(shareData))
  ) {
    try {
      await targetNavigator.share(shareData)
      return "shared"
    } catch (error) {
      if (isAbortError(error)) return "cancelled"
    }
  }

  if (typeof targetNavigator?.clipboard?.writeText === "function") {
    try {
      await targetNavigator.clipboard.writeText(payload.url)
      return "copied"
    } catch {
      return "failed"
    }
  }

  return "failed"
}
