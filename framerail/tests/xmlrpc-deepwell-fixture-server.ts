import { createServer } from "node:http"
import type { IncomingMessage, ServerResponse } from "node:http"

import {
  createAuthenticatedUser,
  fixtureState,
  resetRequestGroups
} from "./xmlrpc-deepwell-fixture/context.ts"
import { pages, parentBySlug } from "./xmlrpc-deepwell-fixture/data.ts"
import { resetContacts } from "./xmlrpc-deepwell-fixture/contact-handler.ts"
import { dispatchFixtureRpc } from "./xmlrpc-deepwell-fixture/dispatch.ts"
import { sendRpcError } from "./xmlrpc-deepwell-fixture/response.ts"

const PORT = Number(process.env.PLAYWRIGHT_FIXTURE_PORT ?? "42747")
const initialPages = structuredClone(pages)
const initialParents = structuredClone(parentBySlug)
const initialPageWorkflowProbe = structuredClone(pages["page-workflow-probe"])
const initialPageWorkflowFiles = Object.fromEntries(
  Object.entries(fixtureState.filesByPageId[3000340] ?? {}).map(([name, file]) => [
    name,
    { ...file, content: Buffer.from(file.content) }
  ])
)

const sendJson = (response: ServerResponse, value: unknown) => {
  response
    .writeHead(200, { "content-type": "application/json" })
    .end(JSON.stringify(value))
}

const handleUpload = (request: IncomingMessage, response: ServerResponse) => {
  if (request.method !== "PUT" || !request.url?.startsWith("/upload/")) return false

  const pendingBlobId = decodeURIComponent(request.url.slice("/upload/".length))
  const chunks: Buffer[] = []
  request.on("data", (chunk) => chunks.push(Buffer.from(chunk)))
  request.on("end", () => {
    if (request.headers.host !== `127.0.0.1:${PORT}`) {
      response.writeHead(400).end("Unexpected signed upload Host")
      return
    }
    fixtureState.pendingUploads[pendingBlobId] = Buffer.concat(chunks)
    response.writeHead(200).end()
  })
  return true
}

const handleDiagnosticRequest = (request: IncomingMessage, response: ServerResponse) => {
  const url = new URL(request.url ?? "/", `http://127.0.0.1:${PORT}`)

  if (request.method === "GET" && url.pathname === "/report-items") {
    sendJson(
      response,
      fixtureState.moderationReviewItems.filter((item) => item.item_type === "report")
    )
    return true
  }
  if (request.method === "POST" && url.pathname === "/reset-reports") {
    fixtureState.moderationReviewItems = fixtureState.moderationReviewItems.filter(
      (item) => item.item_type !== "report"
    )
    sendJson(response, { reset: true })
    return true
  }
  if (request.method === "POST" && url.pathname === "/reset-contacts") {
    resetContacts()
    sendJson(response, { reset: true })
    return true
  }
  if (request.method === "POST" && url.pathname === "/reset-authenticated-profile") {
    fixtureState.authenticatedUser = createAuthenticatedUser()
    sendJson(response, { reset: true })
    return true
  }
  if (request.method === "POST" && url.pathname === "/set-authenticated-email-verified") {
    const verified = url.searchParams.get("verified") === "1"
    fixtureState.authenticatedUser.email_verified_at = verified
      ? "2026-01-01T00:00:00Z"
      : null
    sendJson(response, { verified })
    return true
  }
  if (request.method === "POST" && url.pathname === "/reset-page-workflow-probe") {
    Object.assign(pages["page-workflow-probe"], structuredClone(initialPageWorkflowProbe))
    fixtureState.filesByPageId[3000340] = Object.fromEntries(
      Object.entries(initialPageWorkflowFiles).map(([name, file]) => [
        name,
        { ...file, content: Buffer.from(file.content) }
      ])
    )
    sendJson(response, { reset: true })
    return true
  }
  if (request.method === "POST" && url.pathname === "/hold-page-edit-lock") {
    const slug = url.searchParams.get("slug")
    if (!slug || !pages[slug]) {
      response.writeHead(400).end("Unknown page slug")
      return true
    }
    const lockId = fixtureState.counters.nextEditLockId++
    fixtureState.editLocks[slug] = {
      lock_id: lockId,
      secret: `fixture-edit-lock-secret-${lockId}`,
      user_id: Number(url.searchParams.get("user_id") ?? "456"),
      mode: "page",
      section_index: null,
      base_revision_id: pages[slug].revision_id
    }
    sendJson(response, { held: true, lock_id: lockId })
    return true
  }
  if (request.method === "POST" && url.pathname === "/clear-page-edit-locks") {
    fixtureState.editLocks = {}
    sendJson(response, { cleared: true })
    return true
  }
  if (request.method === "POST" && url.pathname === "/set-properties-failure") {
    const step = url.searchParams.get("step")
    if (step !== "content" && step !== "parent" && step !== "theme") {
      response.writeHead(400).end("Unknown failure step")
      return true
    }
    fixtureState.propertiesFailure = {
      step,
      code: Number(url.searchParams.get("code") ?? "4000")
    }
    sendJson(response, { armed: step })
    return true
  }
  if (request.method === "POST" && url.pathname === "/clear-properties-failure") {
    fixtureState.propertiesFailure = null
    sendJson(response, { cleared: true })
    return true
  }
  if (request.method === "GET" && url.pathname === "/fixture-page-properties") {
    const slug = url.searchParams.get("slug")
    const page = slug ? pages[slug] : undefined
    if (!page) {
      response.writeHead(404).end("Unknown page slug")
      return true
    }
    const parent = parentBySlug[page.slug]
    sendJson(response, {
      slug: page.slug,
      title: page.title,
      tags: page.tags,
      wikitext: page.wikitext,
      parent: Array.isArray(parent) ? parent : parent ? [parent] : [],
      theme: {
        type: page.theme_kind ?? "inherit",
        id: page.theme_builtin_id ?? null,
        url: page.theme_external_url ?? null,
        css: page.theme_custom_css ?? null
      }
    })
    return true
  }
  if (request.method === "POST" && url.pathname === "/reset-fixture-page") {
    const slug = url.searchParams.get("slug")
    if (!slug) {
      response.writeHead(400).end("Missing page slug")
      return true
    }
    if (initialPages[slug]) {
      pages[slug] = structuredClone(initialPages[slug])
    } else {
      delete pages[slug]
    }
    if (initialParents[slug]) {
      parentBySlug[slug] = structuredClone(initialParents[slug])
    } else {
      delete parentBySlug[slug]
    }
    for (const [key, draft] of Object.entries(fixtureState.pageDrafts)) {
      if (draft.slug === slug) delete fixtureState.pageDrafts[key]
    }
    sendJson(response, { reset: true })
    return true
  }

  if (request.method === "POST" && url.pathname === "/save-fixture-page") {
    const slug = url.searchParams.get("slug")
    const wikitext = url.searchParams.get("wikitext")
    if (!slug || !pages[slug] || wikitext === null) {
      response.writeHead(400).end("Unknown page slug")
      return true
    }
    pages[slug].wikitext = wikitext
    pages[slug].revision_id = fixtureState.counters.nextRevisionId++
    pages[slug].page_revision_count += 1
    sendJson(response, { saved: true, revision_id: pages[slug].revision_id })
    return true
  }
  if (request.method === "POST" && url.pathname === "/seed-page-draft") {
    const slug = url.searchParams.get("slug")
    if (!slug) {
      response.writeHead(400).end("Missing page slug")
      return true
    }
    const pageId = pages[slug]?.page_id ?? null
    const key = [6000005, 123, pageId === null ? `slug:${slug}` : `page:${pageId}`].join(
      ":"
    )
    fixtureState.pageDrafts[key] = {
      site_id: 6000005,
      user_id: 123,
      page_id: pageId,
      slug,
      title: url.searchParams.get("title") ?? "",
      wikitext: url.searchParams.get("wikitext") ?? "",
      comments: url.searchParams.get("comments") ?? ""
    }
    sendJson(response, { seeded: true })
    return true
  }
  if (request.method === "POST" && url.pathname === "/clear-page-drafts") {
    fixtureState.pageDrafts = {}
    sendJson(response, { cleared: true })
    return true
  }
  if (request.method === "GET" && url.pathname === "/fixture-page-draft") {
    const slug = url.searchParams.get("slug")
    if (!slug) {
      response.writeHead(400).end("Missing page slug")
      return true
    }
    const pageId = pages[slug]?.page_id ?? null
    const key = [6000005, 123, pageId === null ? `slug:${slug}` : `page:${pageId}`].join(
      ":"
    )
    sendJson(response, fixtureState.pageDrafts[key] ?? null)
    return true
  }
  if (request.method === "GET" && url.pathname === "/fixture-page-source") {
    const slug = url.searchParams.get("slug")
    if (!slug || !pages[slug]) {
      response.writeHead(404).end("Unknown page slug")
      return true
    }
    sendJson(response, { wikitext: pages[slug].wikitext })
    return true
  }
  if (request.method !== "GET") return false
  if (request.url === "/last-page-tags-request") {
    sendJson(response, fixtureState.lastPageTagsSelectRequest)
    return true
  }
  if (request.url === "/last-page-select-request") {
    sendJson(response, fixtureState.lastPageSelectParams)
    return true
  }
  if (request.url === "/last-page-read-requests") {
    const snapshot = structuredClone(fixtureState.pageReadRequests)
    resetRequestGroups(fixtureState.pageReadRequests)
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/page-revision-diff-requests") {
    sendJson(response, fixtureState.pageReadRequests.pageRevisionDiff)
    return true
  }
  if (url.pathname === "/release-page-revision-diff") {
    const release = fixtureState.pendingPageRevisionDiffResponse
    fixtureState.pendingPageRevisionDiffResponse = null
    release?.(url.searchParams.get("outcome") === "success" ? "success" : "failure")
    sendJson(response, { released: release !== null })
    return true
  }
  if (request.url === "/last-article-read-requests") {
    const snapshot = structuredClone(fixtureState.articleReadRequests)
    resetRequestGroups(fixtureState.articleReadRequests)
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/last-forum-module-requests") {
    const snapshot = structuredClone(fixtureState.forumModuleRequests)
    fixtureState.forumModuleRequests.length = 0
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/last-page-preview-requests") {
    const snapshot = structuredClone(fixtureState.pagePreviewRequests)
    fixtureState.pagePreviewRequests.length = 0
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/last-page-write-requests") {
    const snapshot = structuredClone(fixtureState.pageWriteRequests)
    resetRequestGroups(fixtureState.pageWriteRequests)
    sendJson(response, snapshot)
    return true
  }
  if (url.pathname === "/set-registration-challenge-required") {
    fixtureState.registrationChallengeRequired = url.searchParams.get("value") === "1"
    fixtureState.registrationChallenges = {}
    fixtureState.registrationProofs = {}
    fixtureState.nextUserCreateError = null
    sendJson(response, {
      registrationChallengeRequired: fixtureState.registrationChallengeRequired
    })
    return true
  }
  if (url.pathname === "/expire-registration-challenge") {
    const token = url.searchParams.get("token") ?? ""
    const challenge = fixtureState.registrationChallenges[token]
    if (challenge) challenge.expired = true
    sendJson(response, { expired: Boolean(challenge) })
    return true
  }
  if (url.pathname === "/set-next-user-create-error") {
    fixtureState.nextUserCreateError = {
      code: Number(url.searchParams.get("code") ?? "1203"),
      message: url.searchParams.get("message") ?? "fixture user_create failure"
    }
    sendJson(response, { armed: true })
    return true
  }
  if (request.url === "/last-user-create-requests") {
    const snapshot = fixtureState.userCreateRequests.slice()
    fixtureState.userCreateRequests.length = 0
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/last-email-verify-issue-requests") {
    const snapshot = fixtureState.emailVerifyIssueRequests.slice()
    fixtureState.emailVerifyIssueRequests.length = 0
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/last-site-create-requests") {
    const snapshot = fixtureState.siteCreateRequests.slice()
    fixtureState.siteCreateRequests.length = 0
    fixtureState.lastCreatedSiteSlug = null
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/filter-audit-events") {
    const snapshot = fixtureState.filterAuditEvents.slice()
    fixtureState.filterAuditEvents.length = 0
    sendJson(response, snapshot)
    return true
  }
  if (request.url === "/last-file-requests") {
    const snapshot = structuredClone(fixtureState.fileRequests)
    resetRequestGroups(fixtureState.fileRequests)
    sendJson(response, snapshot)
    return true
  }
  return false
}

const handleJsonRpc = (request: IncomingMessage, response: ServerResponse) => {
  if (request.method !== "POST" || request.url !== "/jsonrpc") return false

  let body = ""
  request.setEncoding("utf8")
  request.on("data", (chunk) => {
    body += chunk
  })
  request.on("end", () => {
    let rpcRequest
    try {
      rpcRequest = JSON.parse(body)
    } catch {
      sendRpcError(response, null, -32700, "Parse error")
      return
    }

    if (
      typeof rpcRequest !== "object" ||
      rpcRequest === null ||
      Array.isArray(rpcRequest) ||
      typeof rpcRequest.method !== "string"
    ) {
      sendRpcError(response, null, -32600, "Invalid Request")
      return
    }

    dispatchFixtureRpc({ rpcRequest, request, response, port: PORT })
  })
  return true
}

const server = createServer((request, response) => {
  if (handleUpload(request, response)) return
  if (handleDiagnosticRequest(request, response)) return
  if (handleJsonRpc(request, response)) return
  response.writeHead(404).end()
})

server.on("connect", (_request, socket) => {
  socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
})

server.listen(PORT, "127.0.0.1", () => {
  console.log(`XML-RPC Deepwell fixture listening on 127.0.0.1:${PORT}`)
})

process.on("SIGTERM", () => {
  server.close(() => process.exit(0))
})

process.on("SIGINT", () => {
  server.close(() => process.exit(0))
})
