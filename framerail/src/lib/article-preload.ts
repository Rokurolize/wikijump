export type ArticlePreloadEligibility = "article-data" | "code-only"

/**
 * Raw path prefixes: any path starting with these is excluded. Use for
 * prefixes that are not a complete route-segment name by themselves.
 */
const EXCLUDED_RAW_PREFIXES = ["/-/", "/_", "/common--"] as const

/**
 * Exact path or path-segment boundary prefixes: `/forum-guide` stays
 * eligible while `/forum/...` and `/forum` do not.
 */
const EXCLUDED_EXACT_OR_SEGMENT_PREFIXES = [
  "/api",
  "/ajax-module-connector.php",
  "/feed",
  "/forum",
  "/local--favicon",
  "/local--iosicon",
  "/local--wp8icon",
  "/printer--friendly",
  "/.well-known",
  "/xml-rpc-api.php"
] as const

/**
 * Sitemap routes are file-like (`sitemap.xml`, `sitemap_page_1.xml`) and
 * must never data-preload, while normal article slugs beginning with
 * "sitemap" must not be excluded.
 */
const EXCLUDED_SITEMAP_PATTERN = /^\/sitemap(?:\.xml|_page_\d+\.xml)(?:\/|$)/i

/**
 * First slug-segment prefixes that identify utility/special pages which
 * are not article data-preload targets. The brief excludes system: and
 * random: utility slugs and tag/search pages; search: is treated as a
 * search utility slug.
 */
const EXCLUDED_SLUG_PREFIXES = ["system:", "random:", "search:"] as const

function normalizePathname(pathname: string): string {
  // Collapse duplicate slashes and ensure leading slash for classification.
  const collapsed = pathname.replace(/\/{2,}/g, "/")
  return collapsed.startsWith("/") ? collapsed : `/${collapsed}`
}

function decodePathSegment(segment: string): string {
  try {
    return decodeURIComponent(segment)
  } catch {
    return segment
  }
}

function firstSlugSegment(pathname: string): string | null {
  const normalized = normalizePathname(pathname)
  if (normalized === "/") return null
  const segment = normalized.slice(1).split("/", 1)[0]
  if (!segment) return null
  return decodePathSegment(segment)
}

function hasExcludedPathPrefix(pathname: string): boolean {
  const normalized = normalizePathname(pathname)
  if (EXCLUDED_SITEMAP_PATTERN.test(normalized)) return true
  if (EXCLUDED_RAW_PREFIXES.some((prefix) => normalized.startsWith(prefix))) return true
  return EXCLUDED_EXACT_OR_SEGMENT_PREFIXES.some((prefix) => {
    return normalized === prefix || normalized.startsWith(`${prefix}/`)
  })
}

function hasExcludedSlugPrefix(pathname: string): boolean {
  const slug = firstSlugSegment(pathname)
  if (slug === null) return false
  const lower = slug.toLowerCase()
  return EXCLUDED_SLUG_PREFIXES.some((prefix) => lower.startsWith(prefix))
}

/**
 * Returns true when a resolved same-origin URL is eligible for bounded
 * hover-intent article data preloading.
 *
 * Eligibility is deliberately conservative: when route class cannot be
 * known confidently at render time, this returns false so callers fall
 * back to code preloading only.
 */
export function isArticleDataPreloadEligible(
  href: string | null | undefined,
  origin: string
): boolean {
  if (typeof href !== "string") return false
  const trimmed = href.trim()
  if (!trimmed) return false
  // Unencoded whitespace makes route classification ambiguous.
  if (/\s/.test(trimmed)) return false

  // Fragment-only and non-http(s) schemes are never article data targets.
  if (trimmed.startsWith("#")) return false
  if (/^[a-zA-Z][a-zA-Z\d+.-]*:/.test(trimmed) && !/^https?:/i.test(trimmed)) {
    return false
  }

  let url: URL
  let baseOrigin: string
  try {
    baseOrigin = new URL(origin).origin
  } catch {
    return false
  }
  try {
    url = new URL(trimmed, baseOrigin)
  } catch {
    return false
  }

  if (url.origin !== baseOrigin) return false
  if (url.protocol !== "http:" && url.protocol !== "https:") return false

  const pathname = normalizePathname(url.pathname)

  // Root is the app index article route; eligible unless otherwise excluded.
  if (pathname === "/") return true

  if (hasExcludedPathPrefix(pathname)) return false
  if (hasExcludedSlugPrefix(pathname)) return false

  // Exclude dotfile-ish internal paths and anything that is not a simple site
  // page route. Known non-article top-level routes are excluded above; unknown
  // top-level segments with extensions or special chars are treated as unknown.
  const slug = firstSlugSegment(pathname)
  if (slug === null) return false
  if (slug.includes(".")) return false

  // /user:info/... is a (app) route but not an article preload target.
  if (slug.toLowerCase().startsWith("user:")) return false

  return true
}

export function isArticleDataPreloadAnchor(
  anchor: Pick<HTMLAnchorElement, "href" | "target" | "hasAttribute" | "getAttribute">,
  origin: string
): boolean {
  const target = anchor.target?.trim().toLowerCase()
  if (target && target !== "_self") return false
  if (anchor.hasAttribute("download")) return false
  const rel = anchor.getAttribute("rel")?.split(/\s+/).filter(Boolean) ?? []
  if (rel.includes("external")) return false
  return isArticleDataPreloadEligible(anchor.href, origin)
}
