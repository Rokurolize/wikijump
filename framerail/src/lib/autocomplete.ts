export type AutocompleteKind = "pages" | "users" | "members" | "tags" | "categories"

export interface AutocompleteSuggestion {
  value: string
  label: string
  kind: AutocompleteKind
  subtitle?: string | null
}

export interface AutocompleteResponse {
  query: string
  kind: AutocompleteKind
  suggestions: AutocompleteSuggestion[]
}

export type AutocompleteFetcher = (
  query: string,
  signal: AbortSignal
) => Promise<AutocompleteSuggestion[]>

export function normalizeAutocompleteQuery(raw: string): string {
  return raw.trim().replace(/\s+/g, " ")
}

function matchTier(needleLower: string, candidate: string): number {
  const candLower = candidate.toLowerCase()
  if (candLower === needleLower) return 0
  if (candLower.startsWith(needleLower)) return 1
  const tokens = candLower.split(/[^a-z0-9]+/i).filter(Boolean)
  if (tokens.some((token) => token.startsWith(needleLower))) return 2
  if (candLower.includes(needleLower)) return 3
  return 4
}

export function filterAndRankSuggestions(
  query: string,
  suggestions: readonly AutocompleteSuggestion[],
  limit = 10
): AutocompleteSuggestion[] {
  const normalized = normalizeAutocompleteQuery(query)
  if (!normalized) return []
  const needleLower = normalized.toLowerCase()
  const maxItems = Math.max(1, Math.min(50, limit))

  return suggestions
    .filter(
      (item) =>
        item.value.toLowerCase().includes(needleLower) ||
        item.label.toLowerCase().includes(needleLower)
    )
    .sort((a, b) => {
      const aTier = Math.min(
        matchTier(needleLower, a.value),
        matchTier(needleLower, a.label)
      )
      const bTier = Math.min(
        matchTier(needleLower, b.value),
        matchTier(needleLower, b.label)
      )
      if (aTier !== bTier) return aTier - bTier
      if (a.value.length !== b.value.length) return a.value.length - b.value.length
      return a.value.toLowerCase().localeCompare(b.value.toLowerCase())
    })
    .slice(0, maxItems)
}

export interface AutocompleteControllerOptions {
  fetcher: AutocompleteFetcher
  minQueryLength?: number
  debounceMs?: number
  onUpdate: (state: {
    loading: boolean
    suggestions: AutocompleteSuggestion[]
    error: string | null
  }) => void
}

export interface AutocompleteController {
  request: (rawQuery: string) => void
  cancel: () => void
}

export function createAutocompleteController(
  options: AutocompleteControllerOptions
): AutocompleteController {
  const minQueryLength = Math.max(1, options.minQueryLength ?? 1)
  const debounceMs = Math.max(0, options.debounceMs ?? 150)

  let timer: ReturnType<typeof setTimeout> | null = null
  let activeAbort: AbortController | null = null
  let sequence = 0

  function cancel(): void {
    if (timer !== null) {
      clearTimeout(timer)
      timer = null
    }
    if (activeAbort !== null) {
      activeAbort.abort()
      activeAbort = null
    }
  }

  function request(rawQuery: string): void {
    cancel()
    const normalized = normalizeAutocompleteQuery(rawQuery)
    if (normalized.length < minQueryLength) {
      sequence += 1
      options.onUpdate({ loading: false, suggestions: [], error: null })
      return
    }

    const currentSeq = ++sequence
    options.onUpdate({ loading: true, suggestions: [], error: null })

    const execute = async () => {
      const abortController = new AbortController()
      activeAbort = abortController
      try {
        const results = await options.fetcher(normalized, abortController.signal)
        if (currentSeq !== sequence || abortController.signal.aborted) return
        options.onUpdate({ loading: false, suggestions: results, error: null })
      } catch (err) {
        if (currentSeq !== sequence || abortController.signal.aborted) return
        const message = err instanceof Error ? err.message : "Autocomplete failed"
        options.onUpdate({ loading: false, suggestions: [], error: message })
      } finally {
        if (activeAbort === abortController) activeAbort = null
      }
    }

    if (debounceMs === 0) {
      void execute()
    } else {
      timer = setTimeout(() => {
        timer = null
        void execute()
      }, debounceMs)
    }
  }

  return { request, cancel }
}

export function buildAutocompleteEndpointUrl(
  kind: AutocompleteKind,
  query: string,
  limit = 10
): string {
  const params = new URLSearchParams({
    kind,
    q: normalizeAutocompleteQuery(query),
    limit: String(Math.max(1, Math.min(50, limit)))
  })
  return `/-/autocomplete?${params.toString()}`
}

export function createSiteAutocompleteFetcher(
  kind: AutocompleteKind,
  limit = 10,
  fetchImpl: typeof fetch = fetch
): AutocompleteFetcher {
  return async (
    query: string,
    signal: AbortSignal
  ): Promise<AutocompleteSuggestion[]> => {
    const normalized = normalizeAutocompleteQuery(query)
    if (!normalized) return []
    const response = await fetchImpl(
      buildAutocompleteEndpointUrl(kind, normalized, limit),
      {
        method: "GET",
        headers: { Accept: "application/json" },
        signal
      }
    )
    if (!response.ok) {
      throw new Error(`Autocomplete request failed (${response.status})`)
    }
    const payload = (await response.json()) as Partial<AutocompleteResponse>
    return Array.isArray(payload.suggestions) ? payload.suggestions : []
  }
}
