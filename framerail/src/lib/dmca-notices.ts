export type DmcaNoticeType = "takedown" | "counter-notice" | "retraction"
export type DmcaNoticeStatus = "processed" | "reversed" | "rejected" | "pending"

export interface DmcaNoticeRecord {
  id: string
  receivedDate: string
  publishedDate: string
  noticeType: DmcaNoticeType
  status: DmcaNoticeStatus
  affectedPaths: string[]
  summary: string
  redactedText: string
  externalUrl?: string
}

export const PUBLISHED_DMCA_NOTICES: readonly DmcaNoticeRecord[] = Object.freeze([])

export function resolveDmcaArchiveUrl(
  env: Record<string, string | undefined> = process.env
): string | null {
  const raw = env.WIKIJUMP_DMCA_ARCHIVE_URL?.trim()
  if (!raw) return null
  try {
    const parsed = new URL(raw)
    if (parsed.protocol !== "https:") return null
    return parsed.href
  } catch {
    return null
  }
}

export function filterDmcaNotices(
  notices: readonly DmcaNoticeRecord[],
  options: {
    noticeType?: DmcaNoticeType | "all"
    query?: string
  } = {}
): DmcaNoticeRecord[] {
  const typeFilter = options.noticeType ?? "all"
  const query = options.query?.trim().toLowerCase() ?? ""

  return notices
    .filter((notice) => {
      if (typeFilter !== "all" && notice.noticeType !== typeFilter) return false
      if (!query) return true
      const haystack = [
        notice.id,
        notice.summary,
        notice.redactedText,
        ...notice.affectedPaths
      ]
        .join(" ")
        .toLowerCase()
      return haystack.includes(query)
    })
    .sort((left, right) => right.receivedDate.localeCompare(left.receivedDate))
}
