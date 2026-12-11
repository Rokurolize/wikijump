import type { FixtureRpcRequest } from "./context.ts"
import { fixtureState, pageById, requestContextHeaders } from "./context.ts"
import { pages } from "./data.ts"
import {
  canBypassFilters,
  pageFilterMatches,
  recordContentFlagReview,
  recordFilterAudit
} from "./filter-match.ts"
import { renderFixtureWikitext } from "./render-fixture.ts"
import { sendRpcError } from "./response.ts"

const rustLines = (text: string): string[] => {
  const lines: string[] = []
  let start = 0
  for (let index = 0; index < text.length; index += 1) {
    if (text[index] !== "\n") continue
    lines.push(text.slice(start, text[index - 1] === "\r" ? index - 1 : index))
    start = index + 1
  }
  if (start < text.length) lines.push(text.slice(start))
  return lines
}

const headingLevel = (line: string): number | null => {
  let pluses = 0
  while (pluses < line.length && line[pluses] === "+") pluses += 1
  if (pluses === 0 || pluses > 6) return null
  let rest = line.slice(pluses)
  if (rest.startsWith("*")) rest = rest.slice(1)
  return rest === "" || rest.startsWith(" ") ? pluses : null
}

const spliceSection = (
  wikitext: string,
  sectionIndex: number,
  replacement: string
): string | null => {
  if (sectionIndex < 0) return null
  const trailingNewline = wikitext.endsWith("\n")
  const lines = rustLines(wikitext)
  const headings = lines.flatMap((line, index) => {
    const level = headingLevel(line)
    return level === null ? [] : [{ index, level }]
  })
  const heading = headings[sectionIndex]
  if (!heading) return null
  const end =
    headings.slice(sectionIndex + 1).find((other) => other.level <= heading.level)
      ?.index ?? lines.length
  const spliced = [
    ...lines.slice(0, heading.index),
    ...rustLines(replacement),
    ...lines.slice(end)
  ].join("\n")
  return trailingNewline && spliced !== "" ? `${spliced}\n` : spliced
}

const appendWikitext = (wikitext: string, addition: string): string => {
  if (addition === "") return wikitext
  if (wikitext === "") return addition
  return wikitext.endsWith("\n") ? `${wikitext}${addition}` : `${wikitext}\n${addition}`
}

export const handlePageEditRpc = ({
  rpcRequest,
  request,
  response
}: {
  rpcRequest: FixtureRpcRequest
  request: import("node:http").IncomingMessage
  response: import("node:http").ServerResponse
}) => {
  if (
    rpcRequest.method !== "page_edit" ||
    rpcRequest.params.site_id !== 6000005 ||
    !(
      (typeof rpcRequest.params.page === "string" && pages[rpcRequest.params.page]) ||
      (typeof rpcRequest.params.page === "number" && pageById(rpcRequest.params.page))
    ) ||
    typeof rpcRequest.params.last_revision_id !== "number" ||
    typeof rpcRequest.params.revision_comments !== "string" ||
    typeof rpcRequest.params.user_id !== "number" ||
    typeof rpcRequest.params.ip_address !== "string" ||
    ![
      "fixture-session-token",
      "fixture-platform-session-token",
      "fixture-authenticated-session-token"
    ].includes(request.headers["x-deepwell-session-token"] as string) ||
    request.headers["x-deepwell-site-id"] !== "6000005" ||
    request.headers["x-deepwell-page"] !==
      (typeof rpcRequest.params.page === "string"
        ? rpcRequest.params.page
        : pageById(rpcRequest.params.page)?.slug)
  ) {
    return undefined
  }

  const page =
    typeof rpcRequest.params.page === "string"
      ? pages[rpcRequest.params.page]
      : pageById(rpcRequest.params.page)
  if (!page) return undefined
  const lease = rpcRequest.params.lease
  if (typeof rpcRequest.params.wikitext === "string" && lease) {
    const held = fixtureState.editLocks[page.slug]
    if (held && lease.mode === "page" && held.base_revision_id !== page.revision_id) {
      sendRpcError(
        response,
        rpcRequest.id,
        4303,
        "Fixture page changed after the edit lease was acquired"
      )
      return { responded: true }
    }
    if (
      !held ||
      lease.lock_id !== held.lock_id ||
      lease["lock_secret"] !== held.secret ||
      lease.mode !== held.mode
    ) {
      sendRpcError(
        response,
        rpcRequest.id,
        4304,
        "Fixture page edit requires a matching edit lease"
      )
      return { responded: true }
    }
    delete fixtureState.editLocks[page.slug]
  }

  const sessionToken = request.headers["x-deepwell-session-token"]
  if (rpcRequest.params.bypass_filter === true && !canBypassFilters(sessionToken)) {
    sendRpcError(response, rpcRequest.id, 3106, "Permission denied")
    return { responded: true }
  }
  const filterMatches = pageFilterMatches([
    rpcRequest.params.title,
    rpcRequest.params.alt_title,
    rpcRequest.params.wikitext
  ])
  const blockMatches = filterMatches.filter(
    (filter) => (filter.severity ?? "block") === "block"
  )
  const flagMatches = filterMatches.filter((filter) => filter.severity === "flag")
  if (blockMatches.length > 0 && rpcRequest.params.bypass_filter !== true) {
    recordFilterAudit("filter.violation", sessionToken, blockMatches, "title")
    sendRpcError(
      response,
      rpcRequest.id,
      5100,
      "The request violates a configured content filter"
    )
    return { responded: true }
  }
  if (blockMatches.length > 0) {
    recordFilterAudit("filter.override", sessionToken, blockMatches, "title")
  }

  const { counters, pageWriteRequests } = fixtureState
  pageWriteRequests.pageEdit.push({
    headers: requestContextHeaders(request),
    params: rpcRequest.params
  })
  if (fixtureState.propertiesFailure?.step === "content") {
    const failure = fixtureState.propertiesFailure
    fixtureState.propertiesFailure = null
    sendRpcError(
      response,
      rpcRequest.id,
      failure.code,
      "Fixture content property save failure"
    )
    return { responded: true }
  }
  if (typeof rpcRequest.params.wikitext === "string") {
    let effectiveWikitext = rpcRequest.params.wikitext
    if (lease?.mode === "append") {
      effectiveWikitext = appendWikitext(page.wikitext, rpcRequest.params.wikitext)
    } else if (lease?.mode === "section") {
      const spliced = spliceSection(
        page.wikitext,
        lease.section_index,
        rpcRequest.params.wikitext
      )
      if (spliced === null) {
        sendRpcError(response, rpcRequest.id, 4000, "Fixture section is unavailable")
        return { responded: true }
      }
      effectiveWikitext = spliced
    }
    const effectiveTags = Array.isArray(rpcRequest.params.tags)
      ? rpcRequest.params.tags
      : page.tags
    page.wikitext = effectiveWikitext
    page.compiled_body_html = renderFixtureWikitext(effectiveWikitext, effectiveTags)
  }
  if (typeof rpcRequest.params.title === "string") page.title = rpcRequest.params.title
  if (Array.isArray(rpcRequest.params.tags)) page.tags = rpcRequest.params.tags
  page.page_updated_at = "2026-06-29T00:01:00Z"
  page.revision_created_at = "2026-06-29T00:01:00Z"
  page.revision_user_id = rpcRequest.params.user_id
  page.revision_id = counters.nextRevisionId++
  page.page_revision_count += 1
  const contentFlags =
    rpcRequest.params.bypass_filter === true
      ? []
      : recordContentFlagReview(
          flagMatches,
          "page",
          String(page.page_id),
          String(rpcRequest.params.wikitext ?? "")
        )
  if (flagMatches.length > 0) {
    recordFilterAudit("filter.flag", sessionToken, flagMatches, "wikitext")
  }
  return {
    result: {
      revision_id: page.revision_id,
      revision_number: page.page_revision_count - 1,
      content_flags: contentFlags
    }
  }
}
