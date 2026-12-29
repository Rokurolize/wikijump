interface WikidotHistoryAuthor {
  "user-id": number
  "user-slug": string
  "user-name": string
  "user-karma": number
  "user-avatar-data": string
  "user-profile-url": string
}

interface WikidotHistoryRevisionFields {
  revision_id: number
  revision_number: number
  created_at: string
  page_id: number
  site_id: number
  user_id: number
  author: WikidotHistoryAuthor | null
  changes: string[]
  comments: string | null
}

export type WikidotHistoryPageRevision = WikidotHistoryRevisionFields

export interface WikidotHistoryFileRevision extends WikidotHistoryRevisionFields {
  revision_type: string
  file_id: number
}

interface WikidotHistoryTimelineRevisionBase extends WikidotHistoryRevisionFields {
  history_kind: "page" | "file"
  history_row_id: string
  page_revision_number: number | null
  revision_type?: string
  file_id?: number
  history_action_revision_id?: number | null
  wikitext?: string | null
  compiled_body_html?: string | null
  compiled_body_styles?: string[] | null
  compiled_top_bar_html?: string | null
  compiled_side_bar_html?: string | null
  compiled_at?: string | null
  compiled_generator?: string | null
}

export interface WikidotHistoryTimelineRevision extends WikidotHistoryTimelineRevisionBase {
  timeline_number: number
}

export const mergeWikidotHistoryTimeline = (
  pageRevisions: WikidotHistoryPageRevision[],
  fileRevisions: WikidotHistoryFileRevision[],
  totalRevisionCount: number
): WikidotHistoryTimelineRevision[] => {
  const pageTimes = pageRevisions.map((revision) => Date.parse(revision.created_at))
  const fileTimes = fileRevisions.map((revision) => Date.parse(revision.created_at))
  const pages: WikidotHistoryTimelineRevisionBase[] = pageRevisions.map((revision) => ({
    ...revision,
    history_kind: "page",
    history_row_id: String(revision.revision_id),
    page_revision_number: revision.revision_number
  }))

  const slowPageRevisionAtEvent = (eventTime: number) =>
    [...pageRevisions]
      .filter((pageRevision) => Date.parse(pageRevision.created_at) <= eventTime)
      .sort((a, b) => Date.parse(b.created_at) - Date.parse(a.created_at))[0] ??
    [...pageRevisions].sort(
      (a, b) => Date.parse(a.created_at) - Date.parse(b.created_at)
    )[0]

  const pageTimesAreFinite = pageTimes.every((time) => Number.isFinite(time))
  const ascendingPageIndexes = pageTimesAreFinite
    ? pageTimes.map((_, index) => index).sort((a, b) => pageTimes[a] - pageTimes[b])
    : []
  const firstAscendingPageIndexes: number[] = []
  for (const pageIndex of ascendingPageIndexes) {
    const previous = firstAscendingPageIndexes.at(-1)
    if (previous === undefined || pageTimes[pageIndex] !== pageTimes[previous]) {
      firstAscendingPageIndexes.push(pageIndex)
    }
  }

  const fastPageRevisionAtEvent = (eventTime: number) => {
    let lower = 0
    let upper = firstAscendingPageIndexes.length
    while (lower < upper) {
      const middle = Math.floor((lower + upper) / 2)
      if (pageTimes[firstAscendingPageIndexes[middle]] <= eventTime) lower = middle + 1
      else upper = middle
    }
    const pageIndex =
      lower > 0 ? firstAscendingPageIndexes[lower - 1] : firstAscendingPageIndexes[0]
    return pageIndex === undefined ? undefined : pageRevisions[pageIndex]
  }

  const files: WikidotHistoryTimelineRevisionBase[] = fileRevisions.map(
    (revision, index) => {
      const eventTime = fileTimes[index]
      const pageRevisionAtEvent =
        pageTimesAreFinite && Number.isFinite(eventTime)
          ? fastPageRevisionAtEvent(eventTime)
          : slowPageRevisionAtEvent(eventTime)

      return {
        ...revision,
        history_kind: "file",
        history_row_id: String(revision.revision_id),
        page_revision_number: pageRevisionAtEvent?.revision_number ?? null,
        history_action_revision_id: pageRevisionAtEvent?.revision_id ?? null,
        changes: ["files"],
        comments: revision.comments,
        wikitext: null,
        compiled_body_html: null,
        compiled_body_styles: null,
        compiled_top_bar_html: null,
        compiled_side_bar_html: null,
        compiled_at: null,
        compiled_generator: null
      }
    }
  )

  const timeline = [...pages, ...files]
  const timelineTimes = [...pageTimes, ...fileTimes]
  const timelineKindRanks = timeline.map((revision) =>
    revision.history_kind === "page" ? -1 : 1
  )
  const timelineOrder = timeline
    .map((_, index) => index)
    .sort((left, right) => {
      const a = timeline[left]
      const b = timeline[right]
      const timeDifference = timelineTimes[right] - timelineTimes[left]
      if (timeDifference !== 0) return timeDifference
      if (a.history_kind !== b.history_kind) return timelineKindRanks[left]
      return b.revision_id - a.revision_id
    })
  const sortedTimeline = timelineOrder.map((index) => timeline[index])

  const pageIds = new Set(pages.map((revision) => revision.history_row_id))
  const seenIds = new Set<string>()
  return sortedTimeline.map((revision, index) => {
    let historyRowId = revision.history_row_id
    if (
      revision.history_kind === "file" &&
      (pageIds.has(historyRowId) || seenIds.has(historyRowId))
    ) {
      historyRowId = `file-${historyRowId}`
    }
    seenIds.add(historyRowId)
    return {
      ...revision,
      history_row_id: historyRowId,
      timeline_number: totalRevisionCount - index - 1
    }
  })
}
