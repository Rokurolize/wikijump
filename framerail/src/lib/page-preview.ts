import {
  isArticleDataPreloadAnchor,
  isArticleDataPreloadEligible
} from "./article-preload"

export interface PagePreviewThumbnail {
  src: string
  alt: string
}

export interface PagePreviewSummary {
  slug: string
  title: string
  url: string
  excerpt: string
  thumbnail: PagePreviewThumbnail | null
}

const DEFAULT_MAX_EXCERPT_LENGTH = 220
const MAX_PREVIEW_SLUG_LENGTH = 256

const HTML_ENTITY_MAP: Record<string, string> = {
  "&amp;": "&",
  "&lt;": "<",
  "&gt;": ">",
  "&quot;": '"',
  "&#39;": "'",
  "&apos;": "'",
  "&nbsp;": " "
}

function decodeBasicEntities(text: string): string {
  return text
    .replace(/&(amp|lt|gt|quot|apos|nbsp);|&#39;/gi, (match) => {
      return HTML_ENTITY_MAP[match.toLowerCase()] ?? match
    })
    .replace(/&#(\d+);/g, (_match, code) => {
      const num = Number.parseInt(code, 10)
      return Number.isFinite(num) && num >= 32 && num <= 0x10ffff
        ? String.fromCodePoint(num)
        : " "
    })
}

export function extractPlainTextExcerpt(
  html: string,
  maxLength: number = DEFAULT_MAX_EXCERPT_LENGTH
): string {
  if (!html) return ""
  const withoutNonText = html
    .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, " ")
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, " ")
    .replace(/<noscript\b[^>]*>[\s\S]*?<\/noscript>/gi, " ")
    .replace(/<svg\b[^>]*>[\s\S]*?<\/svg>/gi, " ")
    .replace(/<!--[\s\S]*?-->/g, " ")
  const stripped = decodeBasicEntities(withoutNonText.replace(/<[^>]+>/g, " "))
  const normalized = stripped.replace(/\s+/g, " ").trim()
  if (normalized.length <= maxLength) return normalized

  const clipped = normalized.slice(0, maxLength)
  const lastSpace = clipped.lastIndexOf(" ")
  const boundary =
    lastSpace > Math.floor(maxLength * 0.6) ? clipped.slice(0, lastSpace) : clipped
  return `${boundary.trimEnd()}…`
}

function isSafeThumbnailSrc(src: string): boolean {
  const trimmed = src.trim()
  if (!trimmed) return false
  if (trimmed.startsWith("/") && !trimmed.startsWith("//")) return true
  try {
    const parsed = new URL(trimmed)
    return parsed.protocol === "https:" || parsed.protocol === "http:"
  } catch {
    return false
  }
}

export function extractThumbnailFromHtml(html: string): PagePreviewThumbnail | null {
  if (!html) return null
  const imgPattern = /<img\b([^>]+)>/gi
  let match: RegExpExecArray | null
  while ((match = imgPattern.exec(html)) !== null) {
    const attrs = match[1]
    const srcMatch = /\bsrc\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s"'=<>`]+))/i.exec(attrs)
    const rawSrc = srcMatch?.[1] ?? srcMatch?.[2] ?? srcMatch?.[3] ?? ""
    const src = decodeBasicEntities(rawSrc).trim()
    if (!isSafeThumbnailSrc(src)) continue

    const altMatch = /\balt\s*=\s*(?:"([^"]*)"|'([^']*)')/i.exec(attrs)
    const alt = decodeBasicEntities(altMatch?.[1] ?? altMatch?.[2] ?? "").trim()
    return { src, alt }
  }
  return null
}

export function extractPagePreviewSummary(input: {
  slug: string
  title: string
  compiledBodyHtml: string
  maxExcerptLength?: number
}): PagePreviewSummary {
  const cleanSlug = input.slug.replace(/^\/+/, "")
  return {
    slug: cleanSlug,
    title: input.title.trim() || cleanSlug,
    url: `/${cleanSlug}`,
    excerpt: extractPlainTextExcerpt(
      input.compiledBodyHtml,
      input.maxExcerptLength ?? DEFAULT_MAX_EXCERPT_LENGTH
    ),
    thumbnail: extractThumbnailFromHtml(input.compiledBodyHtml)
  }
}

export function normalizePreviewSlugParam(raw: string | null | undefined): string | null {
  if (typeof raw !== "string") return null
  const trimmed = raw.trim().replace(/^\/+/, "")
  if (!trimmed || trimmed.length > MAX_PREVIEW_SLUG_LENGTH) return null
  // eslint-disable-next-line no-control-regex -- explicitly reject ASCII control chars in slug query param
  if (trimmed.includes("..") || /[\u0000-\u001f\u007f\s?#\\]/.test(trimmed)) return null
  return trimmed
}

export function extractPreviewSlugFromHref(
  href: string | null | undefined,
  origin: string
): string | null {
  if (!isArticleDataPreloadEligible(href, origin)) return null
  try {
    const url = new URL(href!.trim(), origin)
    const pathname = url.pathname.replace(/\/{2,}/g, "/").replace(/^\/+|\/+$/g, "")
    if (!pathname) return null
    const firstSegment = pathname.split("/", 1)[0]
    return normalizePreviewSlugParam(decodeURIComponent(firstSegment))
  } catch {
    return null
  }
}

export function isLinkPreviewEligible(
  anchor: HTMLAnchorElement,
  origin: string
): boolean {
  if (anchor.hasAttribute("data-no-preview")) return false
  if (anchor.closest(".printuser")) return false
  if (!anchor.closest("#page-content, .page-content-container, [data-link-preview]")) {
    return false
  }
  return isArticleDataPreloadAnchor(anchor, origin)
}
