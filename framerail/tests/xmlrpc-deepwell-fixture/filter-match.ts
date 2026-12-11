import type { RpcParams } from "./context.ts"
import { fixtureState } from "./context.ts"

const FILTER_BYPASS_TOKENS = ["fixture-session-token", "fixture-platform-session-token"]

const normalizeLiteral = (value: string): string => value.normalize("NFKC").toLowerCase()

const regexFromFilter = (source: string): RegExp => {
  if (source.startsWith("(?i)")) return new RegExp(source.slice(4), "iu")
  return new RegExp(source, "u")
}

export const pageFilterMatches = (texts: (string | null | undefined)[]) =>
  fixtureState.filters.filter((filter) => {
    if (filter.deleted_at) return false
    if (!filter.affects_page) return false
    if (filter.site_id !== null && filter.site_id !== 6000005) return false
    let regex: RegExp
    try {
      regex = regexFromFilter(filter.regex)
    } catch {
      return false
    }
    if (filter.match_kind === "substring") {
      const needle = normalizeLiteral(filter.regex)
      return texts.some(
        (text) =>
          typeof text === "string" &&
          text !== "" &&
          normalizeLiteral(text).includes(needle)
      )
    }
    return texts.some(
      (text) => typeof text === "string" && text !== "" && regex.test(text)
    )
  })

export const canBypassFilters = (token: string | string[] | undefined) =>
  typeof token === "string" && FILTER_BYPASS_TOKENS.includes(token)

export const recordFilterAudit = (
  eventType: "filter.violation" | "filter.override" | "filter.flag",
  token: string | string[] | undefined,
  matches: Record<string, RpcParams>[],
  field: string
) => {
  fixtureState.filterAuditEvents.push({
    event_type: eventType,
    session_token: typeof token === "string" ? token : null,
    filter_ids: matches.map((filter) => filter.filter_id),
    scopes: matches.map((filter) => (filter.site_id === null ? "platform" : "site")),
    field,
    created_at: new Date().toISOString()
  })
}

export const recordContentFlagReview = (
  matches: Record<string, RpcParams>[],
  objectType: string,
  objectId: string,
  submittedValue: string
) => {
  const warnings = []
  for (const filter of matches) {
    const key = `${objectType}:${objectId}:${filter.filter_id}:wikitext`
    let item = fixtureState.moderationReviewItems.find(
      (entry) => entry.dedupe_key === key && entry.status === "open"
    )
    if (!item) {
      item = {
        review_item_id: fixtureState.nextModerationReviewItemId++,
        created_at: "2026-01-05T00:00:00Z",
        updated_at: "2026-01-05T00:00:00Z",
        resolved_at: null,
        site_id: filter.site_id,
        item_type: "content_flag",
        object_type: objectType,
        object_id: objectId,
        filter_id: filter.filter_id,
        field: "wikitext",
        status: "open",
        resolution_outcome: null,
        resolved_by: null,
        resolution_note: null,
        occurrence_count: 0,
        dedupe_key: key
      }
      fixtureState.moderationReviewItems.push(item)
    }
    item.occurrence_count += 1
    fixtureState.moderationReviewIncidences.push({
      incidence_id: fixtureState.nextModerationReviewIncidenceId++,
      review_item_id: item.review_item_id,
      created_at: "2026-01-05T00:00:00Z",
      actor_user_id: 6000008,
      filter_id: filter.filter_id,
      severity: "flag",
      object_type: objectType,
      object_id: objectId,
      field: "wikitext",
      public_reason: filter.public_reason,
      submitted_value: submittedValue,
      context: {}
    })
    warnings.push({
      field: "wikitext",
      reason_category: "content_flag",
      public_reason: filter.public_reason
    })
  }
  return warnings
}
