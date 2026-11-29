import { fixtureState } from "./context.ts"

const FILTER_BYPASS_TOKENS = ["fixture-session-token", "fixture-platform-session-token"]

const regexFromFilter = (source: string): RegExp => {
  if (source.startsWith("(?i)")) return new RegExp(source.slice(4), "iu")
  return new RegExp(source, "u")
}

export const pageFilterMatches = (texts: Array<string | null | undefined>) =>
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
    return texts.some(
      (text) => typeof text === "string" && text !== "" && regex.test(text)
    )
  })

export const canBypassFilters = (token: string | string[] | undefined) =>
  typeof token === "string" && FILTER_BYPASS_TOKENS.includes(token)

export const recordFilterAudit = (
  eventType: "filter.violation" | "filter.override",
  token: string | string[] | undefined,
  matches: Array<Record<string, any>>,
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
