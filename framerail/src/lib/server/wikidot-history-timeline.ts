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
  const pages: WikidotHistoryTimelineRevisionBase[] = pageRevisions.map((revision) => ({
    ...revision,
    history_kind: "page",
    history_row_id: String(revision.revision_id),
    page_revision_number: revision.revision_number
  }))
  const files: WikidotHistoryTimelineRevisionBase[] = fileRevisions.map((revision) => {
    const eventTime = Date.parse(revision.created_at)
    const pageRevisionAtEvent =
      [...pageRevisions]
        .filter((pageRevision) => Date.parse(pageRevision.created_at) <= eventTime)
        .sort((a, b) => Date.parse(b.created_at) - Date.parse(a.created_at))[0] ??
      [...pageRevisions].sort(
        (a, b) => Date.parse(a.created_at) - Date.parse(b.created_at)
      )[0]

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
  })

  const timeline = [...pages, ...files].sort((a, b) => {
    const timeDifference = Date.parse(b.created_at) - Date.parse(a.created_at)
    if (timeDifference !== 0) return timeDifference
    if (a.history_kind !== b.history_kind) {
      return a.history_kind === "page" ? -1 : 1
    }
    return b.revision_id - a.revision_id
  })

  const pageIds = new Set(pages.map((revision) => revision.history_row_id))
  const seenIds = new Set<string>()
  return timeline.map((revision, index) => {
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
