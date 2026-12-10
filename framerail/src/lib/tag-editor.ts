export const DEFAULT_PAGE_TAGS_HELP_COPY =
  "Tags are space-separated keywords used to categorize and search pages on this site. Select existing tags to remove them or add new tags below, then review your changes before saving."

export interface TagDiff {
  added: string[]
  removed: string[]
  unchanged: string[]
  hasChanges: boolean
}

export const normalizeTagToken = (raw: string): string => raw.trim().toLowerCase()

export const parseTagsInput = (raw: string): string[] => {
  const seen = new Set<string>()
  const result: string[] = []
  for (const token of raw.split(/[\s,]+/u)) {
    const normalized = normalizeTagToken(token)
    if (normalized.length > 0 && !seen.has(normalized)) {
      seen.add(normalized)
      result.push(normalized)
    }
  }
  return result
}

export const computeTagDiff = (
  originalTags: readonly string[],
  proposedTags: readonly string[]
): TagDiff => {
  const originalNormalized = parseTagsInput(originalTags.join(" "))
  const proposedNormalized = parseTagsInput(proposedTags.join(" "))
  const originalSet = new Set(originalNormalized)
  const proposedSet = new Set(proposedNormalized)

  const added = proposedNormalized.filter((tag) => !originalSet.has(tag))
  const removed = originalNormalized.filter((tag) => !proposedSet.has(tag))
  const unchanged = proposedNormalized.filter((tag) => originalSet.has(tag))

  return {
    added,
    removed,
    unchanged,
    hasChanges: added.length > 0 || removed.length > 0
  }
}

export const toggleTagInList = (
  currentTags: readonly string[],
  tag: string
): string[] => {
  const normalized = normalizeTagToken(tag)
  if (!normalized) return [...currentTags]
  const list = parseTagsInput(currentTags.join(" "))
  if (list.includes(normalized)) {
    return list.filter((item) => item !== normalized)
  }
  return [...list, normalized]
}

export const addTagsToList = (
  currentTags: readonly string[],
  rawInput: string
): string[] => {
  const incoming = parseTagsInput(rawInput)
  return parseTagsInput([...currentTags, ...incoming].join(" "))
}

export const resolvePageTagsHelpCopy = (
  siteHelpCopy: string | null | undefined
): string => {
  const trimmed = siteHelpCopy?.trim()
  return trimmed && trimmed.length > 0 ? trimmed : DEFAULT_PAGE_TAGS_HELP_COPY
}
