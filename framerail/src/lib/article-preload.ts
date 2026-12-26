const EXCLUDED_RAW_PREFIXES = ["/-/", "/_", "/common--"] as const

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

const EXCLUDED_SITEMAP_PATTERN = /^\/sitemap(?:\.xml|_page_\d+\.xml)(?:\/|$)/i

const EXCLUDED_SLUG_PREFIXES = ["system:", "random:", "search:"] as const

function normalizePathname(pathname: string): string {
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
  if (/\s/.test(trimmed)) return false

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

  if (pathname === "/") return true

  if (hasExcludedPathPrefix(pathname)) return false
  if (hasExcludedSlugPrefix(pathname)) return false

  const slug = firstSlugSegment(pathname)
  if (slug === null) return false
  if (slug.includes(".")) return false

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
