export interface PageStylesheetLink {
  href: string
  media?: string | null
  integrity?: string | null
  crossorigin?: string | null
}

// Escape only a `<` that could open markup in a raw-text `<style>` element
// (tag name, `/`, `!`, or `?` follows), keeping `</style>` breakout
// neutralized case-insensitively while preserving Media/Container Queries
// range operators (`width <= 767px`, `width<40rem`) whose `<` is followed
// by whitespace, `=`, or a digit (#4528).
const escapeStyleRawText = (css: string) => css.replace(/<(?=[A-Za-z/!?])/g, "\\3C ")

const escapeHtmlAttr = (value: string) =>
  value
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")

const isSafeStylesheetHref = (href: string): boolean => {
  const trimmed = href.trim()
  if (!trimmed || trimmed.length > 2048) return false
  if (/[\s"'<>\\]/.test(trimmed)) return false
  if (trimmed.startsWith("/") && !trimmed.startsWith("//")) return true
  return trimmed.startsWith("https://") && trimmed.length > "https://".length
}

const cjkUnifiedIdeograph =
  /[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\u{20000}-\u{3134f}\u{2f800}-\u{2fa1f}]/u
const italicElement = /<(?:em|i)(?:\s|>)/iu
const monospaceElement = /<(?:code|kbd|pre|samp|tt|var)(?:\s|>)/iu

const publicSans = "/fonts/variable/PublicSans-VariableFont.woff2"
const publicSansItalic = "/fonts/variable/PublicSans-Italic-VariableFont.woff2"
const redHatDisplay = "/fonts/variable/RedHatDisplayVF.woff2"
const redHatDisplayItalic = "/fonts/variable/RedHatDisplayVF-Italic.woff2"
const cascadiaMono = "/fonts/variable/CascadiaMono.woff2"
const cascadiaMonoItalic = "/fonts/variable/CascadiaMonoItalic.woff2"

const cjkFontFileForLocale = (locale: string): string => {
  const normalizedLocale = locale.toLowerCase()

  if (normalizedLocale === "zh-hk" || normalizedLocale.startsWith("zh-hk-")) {
    return "NotoSansHK-VF.woff2"
  }

  if (
    normalizedLocale === "zh-tw" ||
    normalizedLocale.startsWith("zh-tw-") ||
    normalizedLocale === "zh-hant" ||
    normalizedLocale.startsWith("zh-hant-")
  ) {
    return "NotoSansTC-VF.woff2"
  }

  if (normalizedLocale === "ko" || normalizedLocale.startsWith("ko-")) {
    return "NotoSansKR-VF.woff2"
  }

  if (normalizedLocale === "zh" || normalizedLocale.startsWith("zh-")) {
    return "NotoSansSC-VF.woff2"
  }

  return "NotoSansJP-VF.woff2"
}

const stylesheetImportPattern =
  /@import\s+(?:url\(\s*)?(["']?)((?:https:\/\/|\/)[^\s"')]+)\1\s*\)?\s*([^;]*)(?:;|$)/giu

const stylesheetPreloadLinkKey = (link: PageStylesheetLink) =>
  `${link.href.trim()}\0${link.media?.trim() ?? ""}\0${link.crossorigin ?? ""}`

const extractedStylesheetImportLinks = (
  styles: readonly string[]
): PageStylesheetLink[] => {
  const links: PageStylesheetLink[] = []
  for (const css of styles) {
    for (const match of css.matchAll(stylesheetImportPattern)) {
      const condition = match[3]?.trim() ?? ""
      if (/^(?:layer|supports)(?:\s|\()/iu.test(condition)) continue
      links.push({ href: match[2], media: condition || null })
    }
  }
  return links
}

const BLACK_HIGHLIGHTER_NESTED_IMPORT_HREFS = Object.freeze([
  "https://fonts.googleapis.com/css2?family=Recursive:slnt,wght,CASL,CRSV,MONO@-15..0,300..1000,0..1,0..1,0..1&display=swap",
  "https://fonts.googleapis.com/css2?family=Inter:ital,opsz,wght@0,14..32,100..900;1,14..32,100..900&display=swap",
  "https://fonts.googleapis.com/css2?family=Nanum+Gothic+Coding:wght@400;700&display=swap",
  "https://fonts.googleapis.com/css2?family=M+PLUS+1p:wght@400;500;700;800&display=swap",
  "https://fonts.googleapis.com/css2?family=Noto+Sans+SC:wght@400..800&display=swap",
  "https://fonts.googleapis.com/css2?family=Noto+Sans+TC:wght@400..800&display=swap",
  "https://fonts.googleapis.com/css2?family=Kanit:ital,wght@0,400;0,500;0,600;0,700;1,400;1,500;1,600;1,700&display=swap"
])

const BLACK_HIGHLIGHTER_STYLESHEET_HREFS = Object.freeze([
  "https://cdn.scpwiki.com/theme/en/black-highlighter/css/min/black-highlighter.min.css",
  "https://scp-wiki-cdn.nyc3.cdn.digitaloceanspaces.com/theme/en/black-highlighter/css/min/black-highlighter.min.css"
])

const KNOWN_NESTED_STYLESHEET_IMPORTS: Readonly<Record<string, readonly string[]>> =
  Object.freeze(
    Object.fromEntries(
      BLACK_HIGHLIGHTER_STYLESHEET_HREFS.map((href) => [
        href,
        BLACK_HIGHLIGHTER_NESTED_IMPORT_HREFS
      ])
    )
  )

const withKnownNestedStylesheetImports = (
  links: readonly PageStylesheetLink[]
): PageStylesheetLink[] =>
  links.flatMap((link) => {
    const nested = KNOWN_NESTED_STYLESHEET_IMPORTS[link.href.trim()] ?? []
    return [link, ...nested.map((href) => ({ href, media: link.media ?? null }))]
  })

export function buildGeneratedStylesheetPreloadHead(
  styles: readonly string[],
  links: readonly PageStylesheetLink[] = []
): string {
  const seen = new Set<string>()
  return withKnownNestedStylesheetImports([
    ...links,
    ...extractedStylesheetImportLinks(styles)
  ])
    .filter((link) => {
      if (!isSafeStylesheetHref(link.href)) return false
      const key = stylesheetPreloadLinkKey(link)
      if (seen.has(key)) return false
      seen.add(key)
      return true
    })
    .map((link) => {
      const attrs = [
        `rel="preload"`,
        `as="style"`,
        `href="${escapeHtmlAttr(link.href.trim())}"`
      ]
      if (link.media?.trim()) {
        attrs.push(`media="${escapeHtmlAttr(link.media.trim())}"`)
      }
      if (link.integrity?.trim()) {
        attrs.push(`integrity="${escapeHtmlAttr(link.integrity.trim())}"`)
      }
      if (link.crossorigin === "anonymous" || link.crossorigin === "use-credentials") {
        attrs.push(`crossorigin="${link.crossorigin}"`)
      }
      return `<link ${attrs.join(" ")} />`
    })
    .join("")
}

export function buildGeneratedPageStylesHead(
  styles: readonly string[],
  styleAttributes = ""
): string {
  return styles
    .map((css) => `<style${styleAttributes}>${escapeStyleRawText(css)}</style>`)
    .join("")
}

export function buildGeneratedStylesheetLinksHead(
  links: readonly PageStylesheetLink[]
): string {
  return links
    .filter((link) => isSafeStylesheetHref(link.href))
    .map((link) => {
      const attrs = [`rel="stylesheet"`, `href="${escapeHtmlAttr(link.href.trim())}"`]
      if (link.media?.trim()) {
        attrs.push(`media="${escapeHtmlAttr(link.media.trim())}"`)
      }
      if (link.integrity?.trim()) {
        attrs.push(`integrity="${escapeHtmlAttr(link.integrity.trim())}"`)
      }
      if (link.crossorigin === "anonymous" || link.crossorigin === "use-credentials") {
        attrs.push(`crossorigin="${link.crossorigin}"`)
      }
      return `<link ${attrs.join(" ")} />`
    })
    .join("")
}

export function getCjkFontPreloadHref(
  locale: string,
  renderedText: readonly (string | null | undefined)[]
): string | null {
  if (
    !renderedText.some(
      (text) => text !== null && text !== undefined && cjkUnifiedIdeograph.test(text)
    )
  ) {
    return null
  }

  return `/fonts/variable/${cjkFontFileForLocale(locale)}`
}

export function getPageFontPreloadHrefs(
  locale: string,
  renderedHtml: string | null | undefined,
  additionalRenderedText: readonly (string | null | undefined)[] = []
): string[] {
  const hrefs = [publicSans, redHatDisplay]
  const html = renderedHtml ?? ""
  const usesItalic = italicElement.test(html)
  const usesMonospace = monospaceElement.test(html)

  if (usesItalic) hrefs.push(publicSansItalic, redHatDisplayItalic)
  if (usesMonospace) hrefs.push(cascadiaMono)
  if (usesItalic && usesMonospace) hrefs.push(cascadiaMonoItalic)

  const cjkHref = getCjkFontPreloadHref(locale, [renderedHtml, ...additionalRenderedText])
  if (cjkHref !== null) hrefs.push(cjkHref)

  return hrefs
}
