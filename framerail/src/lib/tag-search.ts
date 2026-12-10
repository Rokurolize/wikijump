export interface AdvancedTagSearchFilters {
  includeTags?: readonly string[]
  excludeTags?: readonly string[]
  anyOfTagGroups?: ReadonlyArray<readonly string[]>
  xorTagGroups?: ReadonlyArray<readonly string[]>
  authors?: readonly string[]
  categories?: readonly string[]
  createdAfter?: string
  createdBefore?: string
  updatedAfter?: string
  updatedBefore?: string
  textQuery?: string
}

const cleanTokens = (values: readonly string[] | undefined): string[] => {
  if (!values) return []
  const seen = new Set<string>()
  const out: string[] = []
  for (const raw of values) {
    const token = raw.trim().toLowerCase()
    if (token.length > 0 && !seen.has(token)) {
      seen.add(token)
      out.push(token)
    }
  }
  return out
}

export const buildAdvancedTagSearchQuery = (
  filters: AdvancedTagSearchFilters
): string => {
  const parts: string[] = []

  for (const tag of cleanTokens(filters.includeTags)) {
    parts.push(`+${tag}`)
  }
  for (const tag of cleanTokens(filters.excludeTags)) {
    parts.push(`-${tag}`)
  }
  for (const group of filters.anyOfTagGroups ?? []) {
    const tokens = cleanTokens(group)
    if (tokens.length > 0) {
      parts.push(tokens.join("|"))
    }
  }
  for (const group of filters.xorTagGroups ?? []) {
    const tokens = cleanTokens(group)
    if (tokens.length >= 2) {
      parts.push(tokens.join("^"))
    } else if (tokens.length === 1) {
      parts.push(`+${tokens[0]}`)
    }
  }

  const authors = cleanTokens(filters.authors)
  if (authors.length > 0) {
    parts.push(`author:${authors.join(",")}`)
  }
  const categories = cleanTokens(filters.categories)
  if (categories.length > 0) {
    parts.push(`category:${categories.join(",")}`)
  }
  if (filters.createdAfter?.trim()) {
    parts.push(`created>=${filters.createdAfter.trim()}`)
  }
  if (filters.createdBefore?.trim()) {
    parts.push(`created<=${filters.createdBefore.trim()}`)
  }
  if (filters.updatedAfter?.trim()) {
    parts.push(`updated>=${filters.updatedAfter.trim()}`)
  }
  if (filters.updatedBefore?.trim()) {
    parts.push(`updated<=${filters.updatedBefore.trim()}`)
  }
  if (filters.textQuery?.trim()) {
    parts.push(filters.textQuery.trim())
  }

  return parts.join(" ")
}
