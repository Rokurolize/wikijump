export interface OfflinePageOffsetEntry {
  slug: string
  offset: number
  url: string
  title: string
  html: string
  cachedAt: number
}

export interface OfflineOffsetStorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

const STORAGE_PREFIX = "wikijump:offline-offsets:v1:"
export const DEFAULT_MAX_PRELOADED_OFFSETS = 50

function normalizeSlug(slug: string): string {
  return slug
    .trim()
    .replace(/^\/+|\/+$/g, "")
    .toLowerCase()
}

export function buildOffsetUrl(slug: string, offset: number): string {
  const normalized = normalizeSlug(slug)
  return `/${normalized}/offset/${offset}`
}

export function parseOffsetFromPath(
  hrefOrPath: string,
  expectedSlug: string,
  baseOrigin = "https://wikijump.invalid"
): number | null {
  const normalizedSlug = normalizeSlug(expectedSlug)
  if (!normalizedSlug) return null

  let parsed: URL
  let base: URL
  try {
    base = new URL(baseOrigin)
    parsed = new URL(hrefOrPath, base)
  } catch {
    return null
  }
  if (parsed.origin !== base.origin) {
    return null
  }

  const trimmedPath = parsed.pathname.replace(/^\/+|\/+$/g, "")
  const segments = trimmedPath.split("/")
  if (segments.length !== 3) return null
  if (segments[0].toLowerCase() !== normalizedSlug) return null
  if (segments[1].toLowerCase() !== "offset") return null
  if (!/^\d+$/.test(segments[2])) return null

  const offset = Number.parseInt(segments[2], 10)
  return Number.isSafeInteger(offset) && offset >= 0 ? offset : null
}

export function extractOffsetLinksFromHtml(
  html: string,
  slug: string,
  baseOrigin = "https://wikijump.invalid",
  maxOffsets = DEFAULT_MAX_PRELOADED_OFFSETS
): number[] {
  const found = new Set<number>()
  const hrefPattern = /href\s*=\s*(?:"([^"]+)"|'([^']+)')/gi
  let match: RegExpExecArray | null
  while ((match = hrefPattern.exec(html)) !== null) {
    const href = match[1] ?? match[2] ?? ""
    const offset = parseOffsetFromPath(href, slug, baseOrigin)
    if (offset !== null) {
      found.add(offset)
      if (found.size >= maxOffsets) break
    }
  }
  return [...found].sort((a, b) => a - b)
}

export function extractOffsetLinksFromRoot(
  root: ParentNode,
  slug: string,
  baseOrigin = "https://wikijump.invalid",
  maxOffsets = DEFAULT_MAX_PRELOADED_OFFSETS
): number[] {
  const found = new Set<number>()
  const anchors = root.querySelectorAll("a[href]")
  for (const anchor of anchors) {
    const href = anchor.getAttribute("href")
    if (!href) continue
    const offset = parseOffsetFromPath(href, slug, baseOrigin)
    if (offset !== null) {
      found.add(offset)
      if (found.size >= maxOffsets) break
    }
  }
  return [...found].sort((a, b) => a - b)
}

export function extractPageContentFromDocumentHtml(
  documentHtml: string
): { title: string; html: string } | null {
  if (typeof DOMParser !== "undefined") {
    const doc = new DOMParser().parseFromString(documentHtml, "text/html")
    const content = doc.getElementById("page-content")
    if (!content) return null
    return {
      title: doc.title ?? "",
      html: content.innerHTML
    }
  }

  const titleMatch = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(documentHtml)
  const title = titleMatch ? titleMatch[1].trim() : ""

  const openMatch = /<div\b[^>]*\bid=(?:"page-content"|'page-content')[^>]*>/i.exec(
    documentHtml
  )
  if (openMatch?.index === undefined) return null

  const startIndex = openMatch.index + openMatch[0].length
  const tagPattern = /<\/?div\b[^>]*>/gi
  tagPattern.lastIndex = startIndex
  let depth = 1
  let tagMatch: RegExpExecArray | null
  while ((tagMatch = tagPattern.exec(documentHtml)) !== null) {
    if (tagMatch[0].startsWith("</")) {
      depth -= 1
      if (depth === 0) {
        return {
          title,
          html: documentHtml.slice(startIndex, tagMatch.index)
        }
      }
    } else if (!tagMatch[0].endsWith("/>")) {
      depth += 1
    }
  }
  return null
}

export class OfflinePageOffsetStore {
  readonly #storage: OfflineOffsetStorageLike | null
  readonly #origin: string

  constructor(storage: OfflineOffsetStorageLike | null, origin = "") {
    this.#storage = storage
    this.#origin = origin
  }

  #key(slug: string): string {
    return `${STORAGE_PREFIX}${this.#origin}:${normalizeSlug(slug)}`
  }

  getAllForPage(slug: string): Record<number, OfflinePageOffsetEntry> {
    if (!this.#storage) return {}
    try {
      const raw = this.#storage.getItem(this.#key(slug))
      if (!raw) return {}
      const parsed = JSON.parse(raw) as Record<string, OfflinePageOffsetEntry>
      if (!parsed || typeof parsed !== "object") return {}
      const result: Record<number, OfflinePageOffsetEntry> = {}
      for (const [key, entry] of Object.entries(parsed)) {
        const numeric = Number.parseInt(key, 10)
        if (
          Number.isSafeInteger(numeric) &&
          entry &&
          typeof entry.html === "string" &&
          typeof entry.url === "string"
        ) {
          result[numeric] = entry
        }
      }
      return result
    } catch {
      return {}
    }
  }

  get(slug: string, offset: number): OfflinePageOffsetEntry | null {
    return this.getAllForPage(slug)[offset] ?? null
  }

  set(entry: OfflinePageOffsetEntry): boolean {
    if (!this.#storage) return false
    const existing = this.getAllForPage(entry.slug)
    existing[entry.offset] = entry
    try {
      this.#storage.setItem(this.#key(entry.slug), JSON.stringify(existing))
      return true
    } catch {
      return false
    }
  }

  clearForPage(slug: string): void {
    if (!this.#storage) return
    try {
      this.#storage.removeItem(this.#key(slug))
    } catch {
      // Ignore storage access errors in restricted browsing contexts.
    }
  }
}

export function createBrowserOfflineOffsetStore(): OfflinePageOffsetStore {
  const storage =
    typeof localStorage !== "undefined"
      ? (localStorage as OfflineOffsetStorageLike)
      : null
  const origin = typeof window !== "undefined" ? window.location.origin : ""
  return new OfflinePageOffsetStore(storage, origin)
}

export interface PreloadPageOffsetsOptions {
  slug: string
  currentOffset: number
  currentTitle: string
  currentHtml: string
  baseOrigin: string
  store: OfflinePageOffsetStore
  fetcher?: typeof fetch
  signal?: AbortSignal
  maxOffsets?: number
}

export async function preloadPageOffsetsForOfflineReading(
  options: PreloadPageOffsetsOptions
): Promise<number[]> {
  const {
    slug,
    currentOffset,
    currentTitle,
    currentHtml,
    baseOrigin,
    store,
    signal,
    maxOffsets = DEFAULT_MAX_PRELOADED_OFFSETS
  } = options
  const fetcher = options.fetcher ?? globalThis.fetch
  const normalizedSlug = normalizeSlug(slug)
  if (!normalizedSlug || !fetcher) return []

  const visited = new Set<number>([currentOffset])
  const storedOffsets: number[] = []

  if (
    store.set({
      slug: normalizedSlug,
      offset: currentOffset,
      url: buildOffsetUrl(normalizedSlug, currentOffset),
      title: currentTitle,
      html: currentHtml,
      cachedAt: Date.now()
    })
  ) {
    storedOffsets.push(currentOffset)
  }

  const queue = extractOffsetLinksFromHtml(
    currentHtml,
    normalizedSlug,
    baseOrigin,
    maxOffsets
  ).filter((offset) => !visited.has(offset))

  while (queue.length > 0 && visited.size < maxOffsets) {
    if (signal?.aborted) break
    const nextOffset = queue.shift()
    if (nextOffset === undefined || visited.has(nextOffset)) continue
    visited.add(nextOffset)

    const url = buildOffsetUrl(normalizedSlug, nextOffset)
    try {
      const response = await fetcher(url, {
        credentials: "same-origin",
        signal
      })
      if (!response.ok) continue
      const documentHtml = await response.text()
      const extracted = extractPageContentFromDocumentHtml(documentHtml)
      if (!extracted) continue

      if (
        store.set({
          slug: normalizedSlug,
          offset: nextOffset,
          url,
          title: extracted.title || currentTitle,
          html: extracted.html,
          cachedAt: Date.now()
        })
      ) {
        storedOffsets.push(nextOffset)
      }

      const discovered = extractOffsetLinksFromHtml(
        extracted.html,
        normalizedSlug,
        baseOrigin,
        maxOffsets
      )
      for (const candidate of discovered) {
        if (!visited.has(candidate) && !queue.includes(candidate)) {
          queue.push(candidate)
        }
      }
    } catch {
      if (signal?.aborted) break
    }
  }

  return storedOffsets.sort((a, b) => a - b)
}

export interface OfflineOffsetNavigationOptions {
  root: HTMLElement
  slug: string
  baseOrigin: string
  store: OfflinePageOffsetStore
  isOffline?: () => boolean
  onSwap?: (entry: OfflinePageOffsetEntry) => void
}

export function installOfflineOffsetNavigation(
  options: OfflineOffsetNavigationOptions
): () => void {
  const { root, slug, baseOrigin, store, onSwap } = options
  const isOffline =
    options.isOffline ??
    (() => typeof navigator !== "undefined" && navigator.onLine === false)

  const handleClick = (event: MouseEvent) => {
    if (
      event.defaultPrevented ||
      event.button !== 0 ||
      event.metaKey ||
      event.ctrlKey ||
      event.shiftKey ||
      event.altKey
    ) {
      return
    }
    if (!isOffline()) return

    const target = event.target
    if (!(target instanceof Element)) return
    const anchor = target.closest("a[href]")
    if (!anchor) return
    const href = anchor.getAttribute("href")
    if (!href) return

    const offset = parseOffsetFromPath(href, slug, baseOrigin)
    if (offset === null) return

    const cached = store.get(slug, offset)
    if (!cached) return

    event.preventDefault()
    root.innerHTML = cached.html
    if (typeof document !== "undefined" && cached.title) {
      document.title = cached.title
    }
    if (typeof window !== "undefined" && window.history?.pushState) {
      window.history.pushState(null, "", cached.url)
      window.scrollTo?.(0, 0)
    }
    onSwap?.(cached)
  }

  root.addEventListener("click", handleClick)
  return () => {
    root.removeEventListener("click", handleClick)
  }
}
