export const EXTERNAL_LINK_CLASS = "wj-link-external"
export const NO_EXTERNAL_ICON_CLASS = "no-external-icon"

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

  if (external && !anchor.classList.contains(NO_EXTERNAL_ICON_CLASS)) {
    anchor.classList.add(EXTERNAL_LINK_CLASS)
    return true
  }

  anchor.classList.remove(EXTERNAL_LINK_CLASS)
  return false
}
