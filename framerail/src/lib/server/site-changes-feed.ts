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

function itemXml(
  origin: string,
  guidOrigin: string,
  item: WikidotSiteChangesFeedItem
): string {
  const pageUrl = `${origin}/${item.slug}`
  const escapedPageUrl = escapeXml(pageUrl)
  const guid = `${guidOrigin}/${item.slug}#revision-${item.revision_id}`
  const revisionLabel = item.is_new_page ? "new" : `rev. ${item.revision_number}`
  const changedAt = formatWikidotSiteChangesFeedDate(new Date(item.created_at))
  const description = [
    `Page: <a href="${escapedPageUrl}">${escapeHtmlText(item.title)}</a>`,
    `Current revision number: ${revisionLabel}`,
    `Date changed: ${changedAt}`,
    `Change type: ${escapeHtmlText(item.change_type)}`,
    `By: ${escapeHtmlText(item.user_name)}`,
    `Page content preview: ${item.body_html}`
  ].join("<br/>")
  const title = `"${item.title}" - ${item.change_type} change`

  return [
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
  ].join("\n")
}

export function buildWikidotSiteChangesFeedXml(
  requestUrl: string,
  output: WikidotSiteChangesFeedOutput,
  now = new Date()
): string {
  const requestOrigin = new URL(requestUrl)
  const origin = requestOrigin.origin
  requestOrigin.protocol = "http:"
  const guidOrigin = requestOrigin.origin
  const items = output.items.map((item) => itemXml(origin, guidOrigin, item)).join("\n")
  return [
    '<?xml version="1.0" encoding="UTF-8" ?>',
    '<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:wikidot="http://www.wikidot.com/rss-namespace">',
    "",
    "\t<channel>",
    `\t\t<title>Recent page changes from site "${escapeXml(output.site_name)}" (a Wikidot site)</title>`,
    `\t\t<link>${escapeXml(origin)}</link>`,
    `\t\t<lastBuildDate>${formatWikidotSiteChangesFeedDate(now)}</lastBuildDate>`,
    ...(items ? [items] : []),
    "\t</channel>",
    "</rss>"
  ].join("\n")
}
