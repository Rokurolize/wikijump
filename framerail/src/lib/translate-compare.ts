export interface ParallelCompareParams {
  sourceSite: string
  sourceSlug: string
  targetSite: string
  targetSlug: string
  layout: "side-by-side" | "stacked" | "target-only"
}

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

export function parseParallelCompareParams(
  searchParams: URLSearchParams
): ParallelCompareParams {
  const layoutRaw = (searchParams.get("layout") ?? "side-by-side").trim().toLowerCase()
  const layout: ParallelCompareParams["layout"] =
    layoutRaw === "stacked" || layoutRaw === "target-only" ? layoutRaw : "side-by-side"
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
    layout
  }
}

export function buildMirrorPaneUrl(
  baseOrigin: string,
  siteUnix: string,
  slug: string
): string {
  const url = new URL(baseOrigin)
  const parts = url.hostname.split(".")
  if (
    parts.length >= 2 &&
    url.hostname !== "localhost" &&
    !/^\d+\.\d+\.\d+\.\d+$/.test(url.hostname)
  ) {
    url.hostname = `${siteUnix}.${parts.slice(1).join(".")}`
    url.pathname = `/${encodeURI(slug)}`
  } else {
    url.pathname = `/${encodeURI(slug)}`
    url.searchParams.set("_wj_site", siteUnix)
  }
  return url.toString()
}
