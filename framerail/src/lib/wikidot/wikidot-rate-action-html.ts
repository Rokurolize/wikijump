/* eslint-disable no-script-url -- Wikidot fixture markup uses javascript:; no-op links that parity requires */
import {
  rateActionOnclick,
  validRateAction,
  type RateBrowserAction
} from "./wikidot-rate-action-shared.ts"

const RATE_ANCHOR_TAG = /<a\b(?:[^>"']|"[^"]*"|'[^']*')*>/giu
const HTML_ONCLICK_ATTRIBUTE =
  /\sonclick(?=\s|=|>)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/iu
const HTML_HREF_ATTRIBUTE =
  /\shref(?=\s|=|>)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/iu
const HTML_ONCLICK_WITH_VALUE =
  /\sonclick(?=\s|=|>)(?:\s*=\s*)(?:"[^"]*"|'[^']*'|[^\s>]+)/iu
const HTML_HREF_WITH_VALUE = /\shref(?=\s|=|>)(?:\s*=\s*)(?:"[^"]*"|'[^']*'|[^\s>]+)/iu

const readFixedHtmlAttribute = (tag: string, pattern: RegExp): string | null => {
  const match = pattern.exec(tag)
  return match ? (match[1] ?? match[2] ?? match[3] ?? "") : null
}

const setHtmlAttribute = (
  tag: string,
  name: "onclick" | "href",
  value: string
): string => {
  const attribute = {
    onclick: HTML_ONCLICK_WITH_VALUE,
    href: HTML_HREF_WITH_VALUE
  }[name]
  if (attribute.test(tag)) {
    return tag.replace(attribute, ` ${name}="${value}"`)
  }
  return tag.replace(/\s*\/?>$/u, (end) => ` ${name}="${value}"${end}`)
}

const removeHtmlAttribute = (tag: string, name: "onclick" | "href"): string =>
  tag.replace(name === "onclick" ? HTML_ONCLICK_ATTRIBUTE : HTML_HREF_ATTRIBUTE, "")

export const materializeWikidotRateActionHtml = (
  html: string | null | undefined,
  actions: RateBrowserAction[]
): string | null | undefined => {
  if (typeof html !== "string" || !Array.isArray(actions) || actions.length === 0) {
    return html
  }
  if (actions.some((action) => !validRateAction(action))) return html

  const matches = [...html.matchAll(RATE_ANCHOR_TAG)]
  const rateAnchors = matches.filter((match) => {
    const tag = match[0]
    const handler = readFixedHtmlAttribute(tag, HTML_ONCLICK_ATTRIBUTE)
    return (
      readFixedHtmlAttribute(tag, HTML_HREF_ATTRIBUTE) === "javascript:;" &&
      handler !== null &&
      /^WIKIDOT\.modules\.PageRateWidgetModule\.listeners\.(?:rate\(event, -?[0-9]+\)|cancelVote\(event\))$/u.test(
        handler
      )
    )
  })
  if (
    rateAnchors.length !== actions.length ||
    rateAnchors.some(
      (match, index) =>
        readFixedHtmlAttribute(match[0], HTML_ONCLICK_ATTRIBUTE) !==
        rateActionOnclick(actions[index])
    )
  ) {
    return html
  }

  let actionIndex = 0
  return html.replace(RATE_ANCHOR_TAG, (tag) => {
    const handler = readFixedHtmlAttribute(tag, HTML_ONCLICK_ATTRIBUTE)
    if (
      actionIndex >= actions.length ||
      readFixedHtmlAttribute(tag, HTML_HREF_ATTRIBUTE) !== "javascript:;" ||
      handler !== rateActionOnclick(actions[actionIndex])
    ) {
      return tag
    }
    const index = actionIndex++
    const withHref = setHtmlAttribute(
      removeHtmlAttribute(removeHtmlAttribute(tag, "onclick"), "href"),
      "href",
      "#"
    )
    return withHref.replace(
      /\s*\/?>(?=$)/u,
      (end) => ` data-wikijump-rate-action-index="${index}"${end}`
    )
  })
}
