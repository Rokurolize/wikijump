export const COMPARE_ZOOM_OPTIONS = [75, 85, 90, 100, 115] as const
export type CompareZoom = (typeof COMPARE_ZOOM_OPTIONS)[number]

export interface ParallelCompareParams {
  sourceSite: string
  sourceSlug: string
  targetSite: string
  targetSlug: string
  offset: number | null
  layout: "side-by-side" | "stacked" | "source-only" | "target-only"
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

export function parseParallelCompareParams(
  searchParams: URLSearchParams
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
    layout,
    focus: sanitizeFocus(searchParams.get("focus")),
    zoom: sanitizeZoom(searchParams.get("zoom"))
  }
}

export interface MirrorPaneUrlOptions {
  offset?: number | null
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
  return url.toString()
}

export function buildComparePageSearch(params: ParallelCompareParams): string {
  const query = new URLSearchParams()
  query.set("source_site", params.sourceSite)
  query.set("source_slug", params.sourceSlug)
  query.set("target_site", params.targetSite)
  query.set("target_slug", params.targetSlug)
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
