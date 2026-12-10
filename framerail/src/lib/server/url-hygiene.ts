const EXEMPT_PREFIXES = ["/_app/", "/_/"]

/**
 * Collapses repeated `/` runs and strips trailing `/` from a URL pathname
 * (preserving the root `"/"` path).
 */
export function normalizeUrlPathname(pathname: string): string {
  if (!pathname) return "/"
  let collapsed = pathname.replace(/\/{2,}/gu, "/")
  if (collapsed.length > 1 && collapsed.endsWith("/")) {
    collapsed = collapsed.replace(/\/+$/u, "") || "/"
  }
  return collapsed
}

/**
 * Returns a canonical redirect target (pathname + search) when the
 * incoming GET/HEAD request path contains trailing or repeated slashes, or
 * `null` if the URL is already canonical or exempt.
 */
export function canonicalizeRequestUrl(url: URL, method: string): string | null {
  if (method !== "GET" && method !== "HEAD") return null
  const { pathname, search } = url
  if (pathname === "/") return null
  if (EXEMPT_PREFIXES.some((prefix) => pathname.startsWith(prefix))) return null

  const normalized = normalizeUrlPathname(pathname)
  if (normalized === pathname) return null
  return `${normalized}${search}`
}
