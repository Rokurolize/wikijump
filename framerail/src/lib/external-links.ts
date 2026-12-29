export const EXTERNAL_LINK_CLASS = "wj-link-external"
export const INTERNAL_LINK_CLASS = "wj-link-internal"
export const NO_EXTERNAL_ICON_CLASS = "no-external-icon"
export const EXTERNAL_LINK_REL_TOKENS = ["noopener", "noreferrer"] as const

const HTTP_PROTOCOLS = new Set(["http:", "https:"])

export function isExternalLinkHref(
  href: string | null | undefined,
  currentOrigin: string
): boolean {
  const trimmed = href?.trim()
  if (!trimmed || trimmed.startsWith("#")) return false

  let base: URL
  try {
    base = new URL(currentOrigin)
  } catch {
    return false
  }

  let parsed: URL
  try {
    parsed = new URL(trimmed, base)
  } catch {
    return false
  }

  if (!HTTP_PROTOCOLS.has(parsed.protocol)) return false

  return parsed.origin !== base.origin
}

export interface ExternalLinkAnchorLike {
  getAttribute(name: string): string | null
  setAttribute?(name: string, value: string): void
  classList: {
    contains(token: string): boolean
    add(token: string): void
    remove(token: string): void
  }
}

export function syncExternalLinkClass(
  anchor: ExternalLinkAnchorLike,
  currentOrigin: string
): boolean {
  const href = anchor.getAttribute("href")
  const external = isExternalLinkHref(href, currentOrigin)

  if (external) {
    anchor.classList.remove(INTERNAL_LINK_CLASS)
    if (typeof anchor.setAttribute === "function") {
      const existing = (anchor.getAttribute("rel") ?? "").split(/\s+/).filter(Boolean)
      const lower = new Set(existing.map((token) => token.toLowerCase()))
      for (const required of EXTERNAL_LINK_REL_TOKENS) {
        if (!lower.has(required)) {
          existing.push(required)
        }
      }
      anchor.setAttribute("rel", existing.join(" "))
    }
    if (!anchor.classList.contains(NO_EXTERNAL_ICON_CLASS)) {
      anchor.classList.add(EXTERNAL_LINK_CLASS)
      return true
    }
    anchor.classList.remove(EXTERNAL_LINK_CLASS)
    return false
  }

  anchor.classList.remove(EXTERNAL_LINK_CLASS)
  const trimmed = href?.trim()
  if (trimmed && !trimmed.startsWith("#")) {
    try {
      const base = new URL(currentOrigin)
      const parsed = new URL(trimmed, base)
      if (HTTP_PROTOCOLS.has(parsed.protocol) && parsed.origin === base.origin) {
        anchor.classList.add(INTERNAL_LINK_CLASS)
      }
    } catch {
      // Invalid origins and hrefs are left unclassified.
    }
  }
  return false
}
