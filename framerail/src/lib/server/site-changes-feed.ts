import { escapeFeedXmlCdata, escapeFeedXmlText as escapeXml } from "./feed-xml.ts"
import { formatWikidotFeedDate } from "./list-pages-feed.ts"

export interface WikidotSiteChangesFeedItem {
  revision_id: number
  revision_number: number
  is_new_page: boolean
  is_file: boolean
  created_at: string
  slug: string
  title: string
  change_type: string
  user_id: number
  user_name: string
  body_html: string
}

export interface WikidotSiteChangesFeedOutput {
  site_name: string
  items: WikidotSiteChangesFeedItem[]
}

export const WIKIDOT_SITE_CHANGES_FEED_HEADERS = {
  "cache-control": "no-cache, must-revalidate",
  "content-type": "text/xml;charset=utf-8",
  expires: "Mon, 26 Jul 1997 05:00:00 GMT"
} as const

// The description is an HTML fragment carried inside XML. User-controlled
// plain-text fields (page title, user name, change type) must be escaped for
// the HTML layer before composition; the composed fragment is then escaped
// once more for XML by escapeXml at serialization. Without the inner escape,
// a page title containing markup becomes live HTML in feed consumers.
function escapeHtmlText(value: string): string {
  return escapeXml(value)
}

export function formatWikidotSiteChangesFeedDate(value: Date): string {
  return formatWikidotFeedDate(value)
}

function appendItemXml(
  lines: string[],
  origin: string,
  guidOrigin: string,
  item: WikidotSiteChangesFeedItem
): void {
  const pageUrl = `${origin}/${item.slug}`
  const escapedPageUrl = escapeXml(pageUrl)
  const guid = `${guidOrigin}/${item.slug}#revision-${item.revision_id}`
  const revisionLabel = item.is_new_page ? "new" : `rev. ${item.revision_number}`
  const changedAt = formatWikidotSiteChangesFeedDate(new Date(item.created_at))
  const description =
    `Page: <a href="${escapedPageUrl}">${escapeHtmlText(item.title)}</a>` +
    `<br/>Current revision number: ${revisionLabel}` +
    `<br/>Date changed: ${changedAt}` +
    `<br/>Change type: ${escapeHtmlText(item.change_type)}` +
    `<br/>By: ${escapeHtmlText(item.user_name)}` +
    `<br/>Page content preview: ${item.body_html}`
  const title = `"${item.title}" - ${item.change_type} change`

  lines.push(
    "\t\t<item>",
    `\t\t\t<guid>${escapeXml(guid)}</guid>`,
    `\t\t\t<title>${escapeXml(title)}</title>`,
    `\t\t\t<link>${escapedPageUrl}</link>`,
    `\t\t\t<description>${escapeXml(description)}</description>`,
    `\t\t\t<pubDate>${changedAt}</pubDate>`,
    "\t\t\t<content:encoded>",
    "\t\t\t\t<![CDATA[",
    `\t\t\t\t${escapeFeedXmlCdata(item.body_html)}`,
    "\t\t\t\t]]>",
    "\t\t\t</content:encoded>",
    "\t\t</item>"
  )
}

export function buildWikidotSiteChangesFeedXml(
  requestUrl: string,
  output: WikidotSiteChangesFeedOutput,
  now = new Date()
): string {
  const requestOrigin = new URL(requestUrl)
  const origin = requestOrigin.origin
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
    `\t\t<title>Recent page changes from site "${escapeXml(output.site_name)}" (a Wikidot site)</title>`,
    `\t\t<link>${escapeXml(origin)}</link>`,
    `\t\t<lastBuildDate>${formatWikidotSiteChangesFeedDate(now)}</lastBuildDate>`
  ]
  for (const item of output.items) appendItemXml(xml, origin, guidOrigin, item)
  xml.push("\t</channel>", "</rss>")
  return xml.join("\n")
}
