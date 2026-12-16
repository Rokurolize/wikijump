export const COMPARE_ZOOM_OPTIONS = [75, 85, 90, 100, 115] as const
export type CompareZoom = (typeof COMPARE_ZOOM_OPTIONS)[number]

export interface ParallelCompareParams {
  sourceSite: string
  sourceSlug: string
  targetSite: string
  targetSlug: string
  offset: number | null
  fragment: string | null
  layout: "side-by-side" | "stacked" | "source-only" | "target-only"
  syncControls: boolean
  focus: boolean
  zoom: CompareZoom
}

export const OFFICIAL_COMPARE_SITES = [
  { unix: "scp-wiki", label: "EN (scp-wiki)" },
  { unix: "scpaiueouiuiuiui", label: "JP Dummy (scpaiueouiuiuiui)" },
  { unix: "scp-jp", label: "JP Mirror (scp-jp)" },
  { unix: "scp-wiki-cn", label: "CN (scp-wiki-cn)" },
  { unix: "scp-int", label: "INT (scp-int)" },
  { unix: "scpko", label: "KO (scpko)" },
  { unix: "fondationscp", label: "FR (fondationscp)" },
  { unix: "lafundacionscp", label: "ES (lafundacionscp)" },
  { unix: "scp-wiki-de", label: "DE (scp-wiki-de)" },
  { unix: "fondazionescp", label: "IT (fondazionescp)" },
  { unix: "scp-pl", label: "PL (scp-pl)" },
  { unix: "scp-pt-br", label: "PT-BR (scp-pt-br)" },
  { unix: "scp-th", label: "TH (scp-th)" },
  { unix: "scp-ukrainian", label: "UA (scp-ukrainian)" },
  { unix: "scp-vn", label: "VN (scp-vn)" },
  { unix: "scp-zh-tr", label: "ZH-TR (scp-zh-tr)" },
  { unix: "scp-cs", label: "CS (scp-cs)" },
  { unix: "scp-id", label: "ID (scp-id)" }
] as const

const SITE_PATTERN = /^[a-z0-9][a-z0-9-]{0,62}$/u
const SLUG_PATTERN = /^[a-z0-9][a-z0-9:_-]{0,199}$/u

export function sanitizeSiteUnix(
  value: string | null | undefined,
  fallback: string
): string {
  const cleaned = (value ?? "").trim().toLowerCase()
  return SITE_PATTERN.test(cleaned) ? cleaned : fallback
}

export function sanitizePageSlug(
  value: string | null | undefined,
  fallback: string
): string {
  const cleaned = (value ?? "").trim().toLowerCase()
  return SLUG_PATTERN.test(cleaned) ? cleaned : fallback
}

export function sanitizeOffset(value: string | null | undefined): number | null {
  const cleaned = (value ?? "").trim()
  if (!cleaned) return null
  if (!/^[0-9]{1,2}$/u.test(cleaned)) return null
  const parsed = Number.parseInt(cleaned, 10)
  return Number.isInteger(parsed) && parsed >= 0 && parsed <= 99 ? parsed : null
}

export function sanitizeZoom(value: string | null | undefined): CompareZoom {
  const cleaned = (value ?? "").trim()
  const parsed = Number.parseInt(cleaned, 10)
  return (COMPARE_ZOOM_OPTIONS as readonly number[]).includes(parsed)
    ? (parsed as CompareZoom)
    : 100
}

export function sanitizeFocus(value: string | null | undefined): boolean {
  const cleaned = (value ?? "").trim().toLowerCase()
  if (cleaned === "0" || cleaned === "false" || cleaned === "off") return false
  return true
}

const MAX_FRAGMENT_LENGTH = 512

export function sanitizeFragment(value: string | null | undefined): string | null {
  const raw = (value ?? "").trim()
  if (!raw) return null
  const withoutHash = raw.startsWith("#") ? raw.slice(1) : raw
  if (!withoutHash || withoutHash.length > MAX_FRAGMENT_LENGTH) return null
  let decoded: string
  try {
    decoded = decodeURIComponent(withoutHash)
  } catch {
    decoded = withoutHash
  }
  if (!decoded || decoded.length > MAX_FRAGMENT_LENGTH) return null
  for (let index = 0; index < decoded.length; index += 1) {
    const code = decoded.charCodeAt(index)
    if (code <= 0x1f || code === 0x7f) return null
  }
  return decoded
}

export function buildComparePageHash(fragment: string | null | undefined): string {
  const normalized = sanitizeFragment(fragment)
  return normalized ? `#${encodeURIComponent(normalized)}` : ""
}

export function parseParallelCompareParams(
  searchParams: URLSearchParams,
  hash: string | null = null
): ParallelCompareParams {
  const layoutRaw = (searchParams.get("layout") ?? "side-by-side").trim().toLowerCase()
  const layout: ParallelCompareParams["layout"] =
    layoutRaw === "stacked" || layoutRaw === "source-only" || layoutRaw === "target-only"
      ? layoutRaw
      : "side-by-side"
  const sourceSlug = sanitizePageSlug(
    searchParams.get("source_slug") ?? searchParams.get("slug"),
    "scp-173"
  )
  const targetSlug = sanitizePageSlug(searchParams.get("target_slug"), sourceSlug)
  return {
    sourceSite: sanitizeSiteUnix(searchParams.get("source_site"), "scp-wiki"),
    sourceSlug,
    targetSite: sanitizeSiteUnix(searchParams.get("target_site"), "scpaiueouiuiuiui"),
    targetSlug,
    offset: sanitizeOffset(searchParams.get("offset")),
    fragment: sanitizeFragment(hash),
    layout,
    syncControls: searchParams.get("sync_controls") === "1",
    focus: sanitizeFocus(searchParams.get("focus")),
    zoom: sanitizeZoom(searchParams.get("zoom"))
  }
}

export interface MirrorPaneUrlOptions {
  offset?: number | null
  fragment?: string | null
  comparePane?: boolean
  focus?: boolean
  zoom?: CompareZoom
}

export function buildMirrorPaneUrl(
  baseOrigin: string,
  siteUnix: string,
  slug: string,
  options: MirrorPaneUrlOptions = {}
): string {
  const url = new URL(baseOrigin)
  const parts = url.hostname.split(".")
  const offsetSuffix =
    typeof options.offset === "number" &&
    Number.isInteger(options.offset) &&
    options.offset >= 0
      ? `/offset/${options.offset}`
      : ""
  const pathname = `/${encodeURI(slug)}${offsetSuffix}`
  if (
    parts.length >= 2 &&
    url.hostname !== "localhost" &&
    !/^\d+\.\d+\.\d+\.\d+$/.test(url.hostname)
  ) {
    url.hostname = `${siteUnix}.${parts.slice(1).join(".")}`
    url.pathname = pathname
  } else {
    url.pathname = pathname
    url.searchParams.set("_wj_site", siteUnix)
  }
  if (options.comparePane) {
    url.searchParams.set("_wj_compare_pane", "1")
    if (options.focus) {
      url.searchParams.set("_wj_compare_focus", "1")
    }
    if (options.zoom && options.zoom !== 100) {
      url.searchParams.set("_wj_compare_zoom", String(options.zoom))
    }
  }
  const fragment = sanitizeFragment(options.fragment)
  if (fragment) {
    url.hash = encodeURIComponent(fragment)
  }
  return url.toString()
}

type PagePair = Pick<
  ParallelCompareParams,
  "sourceSite" | "sourceSlug" | "targetSite" | "targetSlug"
>

function pagePairQuery(params: PagePair) {
  const query = new URLSearchParams()
  query.set("source_site", params.sourceSite)
  query.set("source_slug", params.sourceSlug)
  query.set("target_site", params.targetSite)
  query.set("target_slug", params.targetSlug)
  return query
}

export function buildSourceDiffUrl(params: PagePair) {
  return `/translate/source-diff?${pagePairQuery(params)}`
}

export function buildComparePageSearch(params: ParallelCompareParams): string {
  const query = pagePairQuery(params)
  if (params.syncControls) query.set("sync_controls", "1")
  if (params.offset !== null) {
    query.set("offset", String(params.offset))
  }
  if (params.layout !== "side-by-side") {
    query.set("layout", params.layout)
  }
  if (!params.focus) {
    query.set("focus", "0")
  }
  if (params.zoom !== 100) {
    query.set("zoom", String(params.zoom))
  }
  return `?${query.toString()}`
}

export function buildComparePageUrl(
  params: ParallelCompareParams,
  pathname = "/translate/compare"
): string {
  return `${pathname}${buildComparePageSearch(params)}${buildComparePageHash(params.fragment)}`
}

export interface CompareNavigationTarget {
  offset: number | null
  fragment: string | null
}

export interface ComparePagePath {
  slug: string
  offset: number | null
}

function decodePathSegment(segment: string): string {
  try {
    return decodeURIComponent(segment)
  } catch {
    return segment
  }
}

export function parseComparePagePath(pathname: string): ComparePagePath | null {
  const segments = pathname.split("/").filter(Boolean).map(decodePathSegment)
  if (segments.length === 0) return null
  const slug = segments[0].trim().toLowerCase()
  if (!slug) return null
  if (segments.length === 1) return { slug, offset: null }
  if (
    segments.length === 3 &&
    segments[1].toLowerCase() === "offset" &&
    /^[0-9]{1,2}$/u.test(segments[2])
  ) {
    const offset = Number.parseInt(segments[2], 10)
    if (Number.isInteger(offset) && offset >= 0 && offset <= 99) {
      return { slug, offset }
    }
  }
  return null
}

function isCompareWikiHost(linkHostname: string, pageHostname: string): boolean {
  const link = linkHostname.toLowerCase()
  const page = pageHostname.toLowerCase()
  if (link === page) return true
  if (link === "wikidot.com" || link.endsWith(".wikidot.com")) return true
  if (page === "localhost" || page === "127.0.0.1" || page === "[::1]") {
    return link === "localhost" || link === "127.0.0.1" || link.endsWith(".localhost")
  }
  if (!page.includes(".")) return false
  const base = page.split(".").slice(1).join(".")
  return Boolean(base) && (link === base || link.endsWith(`.${base}`))
}

export function resolveCompareNavigationHref(
  href: string,
  pageUrl: string
): CompareNavigationTarget | null {
  let page: URL
  let link: URL
  try {
    page = new URL(pageUrl)
    link = new URL(href, page)
  } catch {
    return null
  }
  if (link.protocol !== "http:" && link.protocol !== "https:") return null
  if (!isCompareWikiHost(link.hostname, page.hostname)) return null
  const pagePath = parseComparePagePath(page.pathname)
  const linkPath = parseComparePagePath(link.pathname)
  if (!pagePath || pagePath.slug !== linkPath?.slug) return null
  return {
    offset: linkPath.offset,
    fragment: sanitizeFragment(link.hash)
  }
}

export function swapComparePanes(params: ParallelCompareParams): ParallelCompareParams {
  return {
    ...params,
    sourceSite: params.targetSite,
    sourceSlug: params.targetSlug,
    targetSite: params.sourceSite,
    targetSlug: params.sourceSlug
  }
}

export function stepCompareOffset(offset: number | null, delta: -1 | 1): number | null {
  if (offset === 0 && delta === -1) return null
  return Math.max(0, Math.min(99, (offset ?? 0) + delta))
}

export function compareShortcut(
  event: Pick<
    KeyboardEvent,
    | "key"
    | "altKey"
    | "ctrlKey"
    | "shiftKey"
    | "metaKey"
    | "isComposing"
    | "defaultPrevented"
    | "repeat"
  >,
  target: { tagName: string; isContentEditable?: boolean } | null
) {
  if (
    !event.altKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.metaKey ||
    event.isComposing ||
    event.defaultPrevented ||
    target?.isContentEditable ||
    /^(input|textarea|select)$/iu.test(target?.tagName ?? "")
  ) {
    return null
  }
  const key = event.key.toLowerCase()
  if (key === "[" || key === "]") return key
  if (!event.repeat && (key === "s" || key === "f" || key === "x" || key === "r")) {
    return key
  }
  return null
}
