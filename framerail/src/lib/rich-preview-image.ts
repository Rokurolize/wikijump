export const RICH_PREVIEW_WIDTH = 1200
export const RICH_PREVIEW_HEIGHT = 630

export interface RichPreviewThemeOverride {
  backgroundColor?: string
  accentColor?: string
  textColor?: string
  mutedColor?: string
  badgeLabel?: string
}

export interface RichPreviewOptions {
  siteName: string
  pageTitle: string
  secondaryTitle?: string | null
  slug: string
  author?: string | null
  rating?: number | null
  tags?: readonly string[]
  themeOverride?: RichPreviewThemeOverride | null
}

function escapeXml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;")
}

function safeHexColor(value: string | undefined, fallback: string): string {
  if (!value) return fallback
  const trimmed = value.trim()
  return /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(trimmed)
    ? trimmed
    : fallback
}

function truncate(value: string, max: number): string {
  return value.length > max ? `${value.slice(0, max - 1)}…` : value
}

export function renderRichPreviewSvg(options: RichPreviewOptions): string {
  const theme = options.themeOverride ?? {}
  const bg = safeHexColor(theme.backgroundColor, "#16181d")
  const accent = safeHexColor(theme.accentColor, "#b01")
  const text = safeHexColor(theme.textColor, "#f5f7fa")
  const muted = safeHexColor(theme.mutedColor, "#a3adbd")

  const siteName = escapeXml(truncate(options.siteName, 48))
  const pageTitle = escapeXml(truncate(options.pageTitle, 56))
  const slug = escapeXml(truncate(options.slug.replace(/^\/+/, ""), 64))
  const subtitle = options.secondaryTitle?.trim()
    ? `<text x="72" y="302" fill="${muted}" font-family="system-ui, -apple-system, sans-serif" font-size="28" font-weight="500">${escapeXml(truncate(options.secondaryTitle.trim(), 78))}</text>`
    : ""
  const badge = theme.badgeLabel?.trim()
    ? `<rect x="920" y="54" width="208" height="40" rx="8" fill="${accent}" /><text x="1024" y="80" text-anchor="middle" fill="#ffffff" font-family="system-ui, -apple-system, sans-serif" font-size="18" font-weight="700">${escapeXml(truncate(theme.badgeLabel.trim(), 28))}</text>`
    : ""

  const metaParts: string[] = []
  if (options.author?.trim()) {
    metaParts.push(`By ${truncate(options.author.trim(), 32)}`)
  }
  if (typeof options.rating === "number") {
    metaParts.push(`Rating ${options.rating >= 0 ? "+" : ""}${options.rating}`)
  }
  const metaLine = escapeXml(metaParts.join("  •  "))

  let x = 72
  const tagChips: string[] = []
  for (const rawTag of (options.tags ?? []).slice(0, 5)) {
    const clean = truncate(rawTag, 20)
    const width = Math.min(240, Math.max(64, clean.length * 11 + 28))
    if (x + width > 1128) break
    tagChips.push(
      `<rect x="${x}" y="510" width="${width}" height="38" rx="19" fill="${accent}" fill-opacity="0.18" stroke="${accent}" stroke-opacity="0.55" /><text x="${x + 14}" y="534" fill="${text}" font-family="system-ui, -apple-system, sans-serif" font-size="18" font-weight="600">${escapeXml(clean)}</text>`
    )
    x += width + 12
  }

  return `<svg xmlns="http://www.w3.org/2000/svg" width="${RICH_PREVIEW_WIDTH}" height="${RICH_PREVIEW_HEIGHT}" viewBox="0 0 ${RICH_PREVIEW_WIDTH} ${RICH_PREVIEW_HEIGHT}" role="img" aria-label="${pageTitle} — ${siteName}"><rect width="${RICH_PREVIEW_WIDTH}" height="${RICH_PREVIEW_HEIGHT}" fill="${bg}" /><rect x="0" y="0" width="18" height="${RICH_PREVIEW_HEIGHT}" fill="${accent}" /><text x="72" y="84" fill="${accent}" font-family="system-ui, -apple-system, sans-serif" font-size="26" font-weight="700">${siteName}</text>${badge}<text x="72" y="236" fill="${text}" font-family="system-ui, -apple-system, sans-serif" font-size="58" font-weight="800">${pageTitle}</text>${subtitle}<text x="72" y="392" fill="${muted}" font-family="ui-monospace, SFMono-Regular, monospace" font-size="22">/${slug}</text><text x="72" y="456" fill="${text}" font-family="system-ui, -apple-system, sans-serif" font-size="24" font-weight="600">${metaLine}</text>${tagChips.join("")}</svg>`
}

export function buildRichPreviewMetaTags(
  origin: string,
  slug: string,
  title: string
): { name: string; content: string }[] {
  const cleanOrigin = origin.replace(/\/+$/, "")
  const cleanSlug = slug.replace(/^\/+/, "")
  const url = `${cleanOrigin}/${cleanSlug}/preview-image.svg`
  return [
    { name: "og:image", content: url },
    { name: "og:image:type", content: "image/svg+xml" },
    { name: "og:image:width", content: String(RICH_PREVIEW_WIDTH) },
    { name: "og:image:height", content: String(RICH_PREVIEW_HEIGHT) },
    { name: "og:image:alt", content: title },
    { name: "twitter:card", content: "summary_large_image" },
    { name: "twitter:image", content: url }
  ]
}
