export const WIKIDOT_REQUEST_INFO_MARKER = "/*__WIKIDOT_REQUEST_INFO__*/"
const REQUEST_INFO_TEMPLATE_SCRIPT =
  /<script data-wikidot-request-info nonce="[^"]+">\s*\/\*__WIKIDOT_REQUEST_INFO__\*\/\s*<\/script>/u
const WIKIDOT_DOCUMENT_LANGUAGE_MARKER = "<meta data-wikidot-document-language />"

const SITE_SLUG_PATTERN = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u

const requireSafeInteger = (value: number, name: string): number => {
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new Error(`${name} must be a non-negative safe integer`)
  }
  return value
}

const requireString = (value: string, name: string, maximumLength = 1024): string => {
  const hasControlCharacter =
    typeof value === "string" &&
    [...value].some((character) => {
      const codePoint = character.codePointAt(0)
      return codePoint !== undefined && (codePoint < 32 || codePoint === 127)
    })
  if (
    typeof value !== "string" ||
    value.length === 0 ||
    value.length > maximumLength ||
    hasControlCharacter
  ) {
    throw new Error(`${name} must be a non-empty string without control characters`)
  }
  return value
}

const requireSiteSlug = (value: string): string => {
  if (typeof value !== "string" || !SITE_SLUG_PATTERN.test(value)) {
    throw new Error("site slug is outside the supported unix-name grammar")
  }
  return value
}

const requireRequestHost = (value: string): string => {
  const host = requireString(value, "request host", 261).toLowerCase()
  let parsed: URL
  try {
    parsed = new URL(`http://${host}`)
  } catch {
    throw new Error("request host is outside the supported host grammar")
  }
  const hostWithoutDefaultPort = host.replace(/:80$/u, "")
  if (
    parsed.username ||
    parsed.password ||
    parsed.pathname !== "/" ||
    parsed.search ||
    parsed.hash ||
    (parsed.host !== host && parsed.host !== hostWithoutDefaultPort)
  ) {
    throw new Error("request host is outside the supported host grammar")
  }
  return host
}

export const requestHostFromRequest = (request: Request): string => {
  return requireRequestHost(request.headers.get("host") ?? new URL(request.url).host)
}

export const buildWikidotRequestInfo = ({
  domain,
  site,
  page
}: {
  domain: string
  site: {
    site_id: number
    slug: string
    locale: string
  }
  page: {
    page_id: number
    page_category_id: number
    slug: string
  }
}) => {
  const siteUnixName = requireSiteSlug(site.slug)
  const pageUnixName = requireString(page.slug, "page slug")
  return {
    domain: requireRequestHost(domain),
    siteId: requireSafeInteger(site.site_id, "site ID"),
    siteUnixName,
    categoryId: requireSafeInteger(page.page_category_id, "page category ID"),
    requestPageName: pageUnixName,
    lang: requireString(site.locale, "site locale", 64),
    pageUnixName,
    pageId: requireSafeInteger(page.page_id, "page ID")
  }
}

const scriptString = (value: string) =>
  JSON.stringify(value)
    .replaceAll("<", "\\u003c")
    .replaceAll("\u2028", "\\u2028")
    .replaceAll("\u2029", "\\u2029")

const htmlAttribute = (value: string) =>
  value
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")

export const serializeWikidotRequestInfo = (
  info: ReturnType<typeof buildWikidotRequestInfo> | undefined
) => {
  if (!info) return ""
  const validated = buildWikidotRequestInfo({
    domain: info.domain,
    site: {
      site_id: info.siteId,
      slug: info.siteUnixName,
      locale: info.lang
    },
    page: {
      page_id: info.pageId,
      page_category_id: info.categoryId,
      slug: info.pageUnixName
    }
  })
  if (validated.requestPageName !== info.requestPageName) {
    throw new Error("request page name must equal page unix name")
  }
  return [
    "var WIKIREQUEST = {};",
    "WIKIREQUEST.info = {};",
    `WIKIREQUEST.info.domain = ${scriptString(validated.domain)};`,
    `WIKIREQUEST.info.siteId = ${validated.siteId};`,
    `WIKIREQUEST.info.siteUnixName = ${scriptString(validated.siteUnixName)};`,
    `WIKIREQUEST.info.categoryId = ${validated.categoryId};`,
    `WIKIREQUEST.info.requestPageName = ${scriptString(validated.requestPageName)};`,
    `WIKIREQUEST.info.lang = ${scriptString(validated.lang)};`,
    `WIKIREQUEST.info.pageUnixName = ${scriptString(validated.pageUnixName)};`,
    `WIKIREQUEST.info.pageId = ${validated.pageId};`
  ].join("\n")
}

export const injectWikidotRequestInfo = (
  html: string,
  info: ReturnType<typeof buildWikidotRequestInfo> | undefined,
  siteLocale: string | undefined = undefined,
  wikidotDocument = false
) => {
  return transformWikidotSsrHtml(html, {
    info,
    siteLocale,
    wikidotDocument
  })
}

export const transformWikidotSsrHtml = (
  html: string,
  {
    info,
    siteLocale,
    wikidotDocument = false,
    printerFriendly = false,
    comparePane = false
  }: {
    info: ReturnType<typeof buildWikidotRequestInfo> | undefined
    siteLocale?: string
    wikidotDocument?: boolean
    printerFriendly?: boolean
    comparePane?: boolean
  }
) => {
  const locale = siteLocale
    ? htmlAttribute(requireString(siteLocale, "site locale", 64))
    : undefined
  const root = locale
    ? wikidotDocument
      ? `<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="${locale}" lang="${locale}">`
      : `<html lang="${locale}">`
    : undefined
  const templateScript = REQUEST_INFO_TEMPLATE_SCRIPT.exec(html)
  const hasComparePaneScript =
    comparePane &&
    !html.includes('<script src="/-/compare-pane-bridge.js" defer></script>')
  const replacements: { start: number; end: number; value: string }[] = []

  if (root) {
    const start = html.indexOf('<html lang="en">')
    if (start >= 0) {
      replacements.push({
        start,
        end: start + '<html lang="en">'.length,
        value: root
      })
    }
  }

  const languageMarker = html.indexOf(WIKIDOT_DOCUMENT_LANGUAGE_MARKER)
  if (languageMarker >= 0) {
    replacements.push({
      start: languageMarker,
      end: languageMarker + WIKIDOT_DOCUMENT_LANGUAGE_MARKER.length,
      value:
        wikidotDocument && locale
          ? `<meta http-equiv="content-language" content="${locale}"/>`
          : ""
    })
  }

  if (templateScript) {
    const markerStart =
      templateScript.index + templateScript[0].indexOf(WIKIDOT_REQUEST_INFO_MARKER)
    replacements.push({
      start: markerStart,
      end: markerStart + WIKIDOT_REQUEST_INFO_MARKER.length,
      value: serializeWikidotRequestInfo(info)
    })
  }

  if (printerFriendly) {
    const bodyStart = html.indexOf('<body id="html-body"')
    if (bodyStart >= 0) {
      const bodyTagEnd = bodyStart + '<body id="html-body"'.length
      replacements.push({
        start: bodyStart,
        end: bodyTagEnd,
        value: '<body id="html-body" class="print-body"'
      })
    }
  }

  if (hasComparePaneScript) {
    const bodyEnd = html.indexOf("</body>")
    if (bodyEnd >= 0) {
      replacements.push({
        start: bodyEnd,
        end: bodyEnd,
        value: '<script src="/-/compare-pane-bridge.js" defer></script>\n  '
      })
    }
  }

  if (replacements.length === 0) return html
  replacements.sort((left, right) => left.start - right.start)
  const output: string[] = []
  let cursor = 0
  for (const replacement of replacements) {
    output.push(html.slice(cursor, replacement.start), replacement.value)
    cursor = replacement.end
  }
  output.push(html.slice(cursor))
  return output.join("")
}
