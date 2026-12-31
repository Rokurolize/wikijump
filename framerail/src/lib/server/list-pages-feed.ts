import { escapeFeedXmlCdata, escapeFeedXmlText as escapeXml } from "./feed-xml.ts"

const FEED_PATH_PREFIX = "/feed/pages/"
const FEED_WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const
const FEED_MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec"
] as const
const MAX_FEED_PATH_BYTES = 64 * 1024
const MAX_FEED_PATH_PAIRS = 100
const MAX_FEED_SELECTOR_BYTES = 8 * 1024

const FEED_SELECTOR_KEYS = [
  "pagetype",
  "category",
  "tags",
  "parent",
  "created_by",
  "rating",
  "range",
  "limit",
  "rssLimit",
  "offset",
  "order"
] as const

export interface WikidotListPagesFeedSelectors {
  pagetype?: string
  category?: string
  tags?: string
  parent?: string
  created_by?: string
  rating?: string
  range?: string
  limit?: string
  rssLimit?: string
  offset?: string
  order?: string
}

export interface ParsedWikidotListPagesFeedPath {
  title: string
  description: string
  home: string | null
  selectors: WikidotListPagesFeedSelectors
}

export interface WikidotListPagesFeedItem {
  slug: string
  title: string
  created_at: string
  body_html: string
  created_by_html: string
}

export interface WikidotListPagesFeedOutput {
  items: WikidotListPagesFeedItem[]
}

export class InvalidWikidotListPagesFeedPath extends Error {}

function decodeFeedPathSegment(segment: string): string {
  try {
    return decodeURIComponent(segment.replaceAll("+", " "))
  } catch {
    throw new InvalidWikidotListPagesFeedPath(
      "Malformed percent escape in Wikidot ListPages feed path"
    )
  }
}

export function parseWikidotListPagesFeedPath(
  requestUrl: string | URL
): ParsedWikidotListPagesFeedPath | null {
  const pathname = (requestUrl instanceof URL ? requestUrl : new URL(requestUrl)).pathname
  if (!pathname.startsWith(FEED_PATH_PREFIX)) return null

  const encodedPath = pathname.slice(FEED_PATH_PREFIX.length)
  if (Buffer.byteLength(encodedPath, "utf8") > MAX_FEED_PATH_BYTES) {
    throw new InvalidWikidotListPagesFeedPath("Wikidot ListPages feed path is too long")
  }

  const segments = encodedPath.split("/")
  if (Math.ceil(segments.length / 2) > MAX_FEED_PATH_PAIRS) {
    throw new InvalidWikidotListPagesFeedPath(
      "Wikidot ListPages feed path has too many arguments"
    )
  }

  const values = new Map<string, string>()
  for (let index = 0; index < segments.length; index += 2) {
    const key = decodeFeedPathSegment(segments[index] ?? "")
    const value = decodeFeedPathSegment(segments[index + 1] ?? "")
    values.set(key, value)
  }

  const selectors: WikidotListPagesFeedSelectors = {}
  for (const key of FEED_SELECTOR_KEYS) {
    const value = values.get(key)
    if (value !== undefined && value !== "") selectors[key] = value
  }

  const home = values.get("h")
  return {
    title: values.get("t") ?? "",
    description: values.get("d") ?? "",
    home: home ? home : null,
    selectors
  }
}

export function wikidotListPagesFeedSelectorError(
  selectors: WikidotListPagesFeedSelectors
): string | null {
  for (const value of Object.values(selectors)) {
    if (Buffer.byteLength(value, "utf8") > MAX_FEED_SELECTOR_BYTES) {
      return "Wikidot ListPages feed selector is too long (maximum 8192 bytes)."
    }
  }
  if (
    selectors.pagetype !== undefined &&
    !["*", "hidden", "normal"].includes(selectors.pagetype)
  ) {
    return "Invalid pagetype attribute."
  }
  if (
    selectors.rating !== undefined &&
    !/^(?:>=|<=|<>|>|<|=)?-?\d+$/.test(selectors.rating.trim())
  ) {
    return "Invalid rating argument."
  }
  if (selectors.range !== undefined && selectors.range !== ".") {
    return "Invalid range argument."
  }
  if (selectors.limit !== undefined && !/^\d+$/.test(selectors.limit.trim())) {
    return "Invalid limit argument."
  }
  if (selectors.rssLimit !== undefined && !/^\d+$/.test(selectors.rssLimit.trim())) {
    return "Invalid limit argument."
  }
  if (selectors.offset !== undefined && !/^\d+$/.test(selectors.offset.trim())) {
    return "Invalid offset argument."
  }
  return null
}

export function formatWikidotFeedDate(value: Date): string {
  const day = value.getUTCDate().toString().padStart(2, "0")
  const hours = value.getUTCHours().toString().padStart(2, "0")
  const minutes = value.getUTCMinutes().toString().padStart(2, "0")
  const seconds = value.getUTCSeconds().toString().padStart(2, "0")
  return `${FEED_WEEKDAYS[value.getUTCDay()]}, ${day} ${FEED_MONTHS[value.getUTCMonth()]} ${value.getUTCFullYear()} ${hours}:${minutes}:${seconds} +0000`
}

function appendFeedItemXml(
  output: string[],
  origin: string,
  guidOrigin: string,
  item: WikidotListPagesFeedItem
): void {
  const pageUrl = `${origin}/${item.slug}`
  const guidUrl = `${guidOrigin}/${item.slug}`
  const author = `<p>by ${item.created_by_html}</p>`
  const content = `${item.body_html}\n${author}`
  output.push(
    "\t\t<item>",
    `\t\t\t<guid>${escapeXml(guidUrl)}</guid>`,
    `\t\t\t<title>${escapeXml(item.title)}</title>`,
    `\t\t\t<link>${escapeXml(pageUrl)}</link>`,
    `\t\t\t<description>${escapeXml(content)}</description>`,
    `\t\t\t<pubDate>${formatWikidotFeedDate(new Date(item.created_at))}</pubDate>`,
    "\t\t\t\t\t\t\t\t\t\t\t\t<content:encoded>",
    "\t\t\t\t\t<![CDATA[",
    `\t\t\t\t\t\t ${escapeFeedXmlCdata(content)} `,
    "\t\t\t\t \t]]>",
    "\t\t\t\t</content:encoded>",
    "\t\t</item>"
  )
}

export function buildWikidotListPagesFeedXml(
  requestUrl: string | URL,
  path: ParsedWikidotListPagesFeedPath,
  output: WikidotListPagesFeedOutput,
  now = new Date()
): string {
  const requestOrigin =
    requestUrl instanceof URL ? new URL(requestUrl.origin) : new URL(requestUrl)
  const origin = requestOrigin.origin
  // Legacy Wikidot GUIDs keep the http:// scheme while navigational links use
  // the request origin, matching the forum and site-changes feed serializers.
  let guidOrigin = origin
  if (requestOrigin.protocol !== "http:") {
    requestOrigin.protocol = "http:"
    guidOrigin = requestOrigin.origin
  }
  const xml = [
    '<?xml version="1.0" encoding="UTF-8" ?>',
    '<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:wikidot="http://www.wikidot.com/rss-namespace">',
    "",
    "\t<channel>",
    `\t\t<title>${escapeXml(path.title)}</title>`,
    `\t\t<link>${escapeXml(path.home ?? origin)}</link>`,
    `\t\t<description>${escapeXml(path.description)}</description>`,
    "\t\t<copyright></copyright>",
    `\t\t<lastBuildDate>${formatWikidotFeedDate(now)}</lastBuildDate>`
  ]
  for (const item of output.items) appendFeedItemXml(xml, origin, guidOrigin, item)
  xml.push("\t</channel>", "</rss>")
  return xml.join("\n")
}

export function wikidotListPagesFeedErrorBody(message: string): string {
  return (
    "A nasty error has occurred. If the problem repeats, please fill " +
    `(if possible) a bug report.<br/><br/>${escapeXml(message)}`
  )
}

export const WIKIDOT_LIST_PAGES_FEED_HEADERS = {
  "cache-control": "no-cache, must-revalidate",
  "content-type": "text/xml;charset=utf-8",
  expires: "Mon, 26 Jul 1997 05:00:00 GMT"
} as const
