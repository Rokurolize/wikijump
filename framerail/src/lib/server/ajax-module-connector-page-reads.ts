import { karmaBadgeSrc } from "../karma-pro-badges.ts"
import { wikidotFileSize } from "../wikidot-file-contract.ts"
import {
  wikidotHistoryActionTitles,
  wikidotHistoryHeaders,
  wikidotRevisionDate,
  wikidotRevisionFlags,
  wikidotRevisionSourceHtml
} from "../wikidot-history-contract.ts"

const HTML_SPECIAL_CHARACTER = /[&<>"]/

const escapeHtml = (value: string) =>
  value.search(HTML_SPECIAL_CHARACTER) === -1
    ? value
    : value
        .replaceAll("&", "&amp;")
        .replaceAll("<", "&lt;")
        .replaceAll(">", "&gt;")
        .replaceAll('"', "&quot;")

export const renderWikidotViewSource = (wikitext: string) =>
  `<h1>Page Source</h1>\n\n<div class="page-source">\n\t${escapeHtml(wikitext)}\n</div>\n`

export const renderWikidotForumPostSource = (content: string | null) =>
  content === null
    ? '<div class="wj-forum-post-source-unavailable">Source unavailable for this imported post</div>'
    : `<textarea class="wj-forum-post-source" readonly rows="12" cols="80">${escapeHtml(content)}</textarea>`

const escapeApostrophes = (escapedHtml: string) => escapedHtml.replaceAll("'", "&#39;")

const escapeHtmlAttribute = (value: string) => escapeApostrophes(escapeHtml(value))

const escapeJavascriptSingleQuotedString = (value: string) =>
  value
    .replaceAll("\\", "\\\\")
    .replaceAll("'", "\\'")
    .replaceAll("\r", "\\r")
    .replaceAll("\n", "\\n")
    .replaceAll("<", "\\x3c")

export const renderWikidotEditMeta = (
  tags: { name: string; content: string; all_pages: boolean }[]
) => {
  const renderRow = ({
    name,
    content,
    all_pages: allPages
  }: {
    name: string
    content: string
    all_pages: boolean
  }) => {
    const deleteArguments = `'${escapeJavascriptSingleQuotedString(name)}'${allPages ? ", true" : ""}`
    return `<div>\n\t\t\t\t<a href="javascript:;" style="margin-right: 2em"\n\t\t\t\t\tonclick="WIKIDOT.modules.EditMetaModule.listeners.deleteTag(event, ${escapeHtml(deleteArguments)})">remove</a>\n\t\t\t\t&lt;meta name="${escapeHtml(name)}" content="${escapeHtml(content)}"/&gt;${allPages ? " (all pages)\t\t\t</div>\n\t\t\t\t" : "\n\t\t\t</div>\n\t\t"}`
  }
  let globalRows = ""
  let pageRows = ""
  for (const tag of tags) {
    if (tag.all_pages) {
      globalRows += `\t\t\t\t\t${renderRow(tag)}`
    } else {
      pageRows += `\t\t\t${renderRow(tag)}`
    }
  }

  return `<h1>Meta tags for the page</h1>

<p>
\tUsing the interface below you can edit special HTML &lt;meta&gt; tags for the page.</p>


\t<h2>Current meta tags:</h2>
\t
\t<div style="padding-left:3em;">
${globalRows}${pageRows}\t</div>

<p id="edit-meta-addbutton">
\t<a href="javascript:;" onclick="WIKIDOT.modules.EditMetaModule.listeners.add(event)" class="btn btn-primary"><i class="icon-plus"></i> Add a new meta tag</a>
</p>

<div id="edit-meta-newtag" style="display:none;">

\t<h2>Add a new meta tag</h2>
\t<form id="edit-meta-newtag-form" onsubmit="return false">
\t\t<table style="margin: 0 auto;">
\t\t\t<tr>
\t\t\t\t<td>
\t\t\t\t\t&lt;meta&nbsp;&nbsp;&nbsp;name="
\t\t\t\t</td>
\t\t\t\t<td>
\t\t\t\t\t<input name="metaName" type="text" class="text" size="20"/>
\t\t\t\t</td>
\t\t\t\t<td>
\t\t\t\t\t"&nbsp;&nbsp;&nbsp;content="
\t\t\t\t</td>
\t\t\t\t<td>
\t\t\t\t\t<input name="metaContent" type="text" class="text" size="30"/>
\t\t\t\t</td>
\t\t\t\t<td>
\t\t\t\t\t" /&gt;
\t\t\t\t</td>
\t\t\t</tr>
\t\t</table>
\t\t<div style="text-align: center; padding: 1em;">
\t\t\t<a href="javascript:;" class="button btn btn-danger btn-small btn-sm" onclick="WIKIDOT.modules.EditMetaModule.utils.reload(event)">Cancel</a>
\t\t\t<a href="javascript:;" class="button btn btn-primary btn-small btn-sm" onclick="WIKIDOT.modules.EditMetaModule.listeners.save(event, true)"><i class"icon-plus"></i> Add to All Pages</a>
\t\t\t<a href="javascript:;" class="button btn btn-primary btn-small btn-sm" onclick="WIKIDOT.modules.EditMetaModule.listeners.save(event)"><i class"icon-plus"></i> Add to This Page</a>
\t\t</div>
\t</form>
</div>

<p>
    Adding a meta tag with the name already used will effectively replace the existing entry.  <br/><br/>  Meta entries added to a page override global meta information added to all pages.</p>`
}

export interface WikidotWhoRatedVote {
  user_id: number
  user: {
    "user-id": number
    "user-name": string
    "user-slug": string
  } | null
  value: number
}

export const renderWikidotWhoRated = (votes: WikidotWhoRatedVote[]) => {
  let rows = ""
  for (const { user, user_id: deletedUserId, value } of votes) {
    if (value !== 1 && value !== -1) {
      throw new TypeError("WhoRated supports only observed plus/minus vote values")
    }
    const sign = value === 1 ? "+" : "-"
    if (user === null) {
      // Deleted source account: live Wikidot renders the shared
      // default avatar with the "(account deleted)" placeholder,
      // keyed by the raw user ID (captured live, issue #2205).
      rows += `<span class="printuser deleted" data-id="${deletedUserId}"><img class="small" src="https://www.wikidot.com/common--images/avatars/default/a16.png" alt=""/>(account deleted)</span>\n        <span style="color:#777">\n                    ${sign}              </span><br/>`
      continue
    }
    const userId = user["user-id"]
    const userSlug = escapeHtmlAttribute(user["user-slug"])
    const userName = escapeHtml(user["user-name"])
    rows += `<span class="printuser avatarhover"><a href="https://www.wikidot.com/user:info/${userSlug}" onclick="WIKIDOT.page.listeners.userInfo(${userId}); return false;">${userName}</a></span>\n        <span style="color:#777">\n                    ${sign}              </span><br/>`
  }
  return `<h2>Users who rated:</h2>\n\n<div style="-moz-column-count:3">${rows}</div>`
}

export const renderWikidotWhoRatedUnavailable = () =>
  `<h2>Users who rated:</h2>\n\n<p class="who-rated-unavailable">The voter list for this imported page is unavailable because its historical votes were not imported.</p>`

export interface WikidotHistoryRevision {
  revision_id: number
  revision_type: string
  revision_number: number
  timeline_number?: number
  history_kind?: "page" | "file"
  history_row_id?: string
  history_action_revision_id?: number | null
  created_at: string
  user_id: number
  author: null | {
    "user-id": number
    "user-slug": string
    "user-name": string
    "user-karma": number
    "user-avatar-data": string
    "user-profile-url": string
  }
  changes: string[]
  comments: string | null
  slug?: string | null
  wikitext: string | null
  compiled_body_html: string | null
}

interface WikidotHistoryLabels {
  flags: Map<string, { html: string; title: string }>
  headerCells: string
  rollback: string
  source: string
  view: string
}

const historyLabelsByTitles = new Map<object, WikidotHistoryLabels>()

const wikidotHistoryLabels = (locale: string): WikidotHistoryLabels => {
  const titles = wikidotHistoryActionTitles(locale)
  let labels = historyLabelsByTitles.get(titles)
  if (!labels) {
    labels = {
      flags: new Map(),
      headerCells: wikidotHistoryHeaders(locale)
        .map((header) => `<td>${header ? escapeHtml(header) : "&nbsp;"}</td>`)
        .join(""),
      rollback: escapeHtmlAttribute(titles.rollback),
      source: escapeHtmlAttribute(titles.source),
      view: escapeHtmlAttribute(titles.view)
    }
    historyLabelsByTitles.set(titles, labels)
  }
  return labels
}

const renderWikidotRevisionFlags = (
  revision: WikidotHistoryRevision,
  locale: string,
  labels: WikidotHistoryLabels
) => {
  let html = ""
  for (const { code, title } of wikidotRevisionFlags(revision, locale)) {
    let flag = labels.flags.get(code)
    if (flag?.title !== title) {
      flag = {
        html: `<span class="spantip" title="${escapeHtmlAttribute(title)}">${code}</span>`,
        title
      }
      labels.flags.set(code, flag)
    }
    html += html ? ` ${flag.html}` : flag.html
  }
  return html
}

const renderWikidotRevisionAuthor = (revision: WikidotHistoryRevision) => {
  if (!revision.author) {
    return `<span class="printuser deleted" data-id="${revision.user_id}"></span>`
  }
  const userName = escapeHtml(revision.author["user-name"])
  const profileUrl = escapeHtmlAttribute(
    revision.author["user-profile-url"].replace(/^http:/u, "https:")
  )
  const avatarData = revision.author["user-avatar-data"]
  const karmaBadge = karmaBadgeSrc(revision.author["user-karma"])
  const avatar = avatarData
    ? `<a href="${profileUrl}"><img class="small" src="${escapeHtmlAttribute(avatarData.replace(/^http:/u, "https:"))}" alt="${escapeApostrophes(userName)}" style="background-image:url(${karmaBadge})"/></a>`
    : ""
  return `<span class="printuser avatarhover">${avatar}<a href="${profileUrl}">${userName}</a></span>`
}

export const renderWikidotPageRevisionList = (
  revisions: WikidotHistoryRevision[],
  locale = "en"
) => {
  const labels = wikidotHistoryLabels(locale)
  let rows = ""
  for (const [index, revision] of revisions.entries()) {
    const revisionId = revision.revision_id
    const actionRevisionId = revision.history_action_revision_id ?? revisionId
    const rowId = escapeHtmlAttribute(revision.history_row_id ?? String(revisionId))
    const displayedRevisionNumber = revision.timeline_number ?? revision.revision_number
    const fromChecked = index === 1 ? ' checked="checked"' : ""
    const toChecked = index === 0 ? ' checked="checked"' : ""
    const date = wikidotRevisionDate(revision.created_at)
    const rollback =
      index > 0 && revision.history_kind !== "file"
        ? ` <a title="${labels.rollback}" href="javascript:;" onclick="WIKIDOT.modules.PageHistoryModule.listeners.revert(event,${revisionId})">R</a>`
        : ""
    rows += `<tr id="revision-row-${rowId}"><td>${displayedRevisionNumber}.</td><td style="width: 5em"><input id="${rowId}" type="radio" name="from" value="${revisionId}"${fromChecked} /><input id="${rowId}" type="radio" name="to" value="${revisionId}"${toChecked} /></td><td>${renderWikidotRevisionFlags(revision, locale, labels)}</td><td style="width: 5em" class="optionstd"><a title="${labels.view}" href="javascript:;" onclick="showVersion(${actionRevisionId})">V</a> <a title="${labels.source}" href="javascript:;" onclick="showSource(${actionRevisionId})">S</a>${rollback}</td><td style="width: 15em">${renderWikidotRevisionAuthor(revision)}</td><td style="padding: 0 0.5em; width: 7em;">${date ? `<span class="${date.className}">${date.text}</span>` : ""}</td><td style="font-size: 90%">${escapeHtml(revision.comments ?? "")}</td></tr>`
  }
  return `<table class="page-history"><tr>${labels.headerCells}</tr>${rows}</table>`
}

export const renderWikidotPageRevisionSource = (revision: WikidotHistoryRevision) => {
  const displayedRevisionNumber = revision.timeline_number ?? revision.revision_number
  const source = wikidotRevisionSourceHtml(revision.wikitext ?? "")
  return `<h2>Page source for revision no. ${displayedRevisionNumber}</h2>\n${source}`
}

const VERSION_CREATED_ODATE_FORMAT =
  "format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%7Cagohover"

const renderVersionCreatedOdate = (createdAt: string) => {
  const date = wikidotRevisionDate(createdAt)
  if (!date) return ""
  return `<span class="odate time_${date.timestamp} ${VERSION_CREATED_ODATE_FORMAT}">${date.text}</span>`
}

const renderVersionPrintuser = (revision: WikidotHistoryRevision) => {
  if (!revision.author) {
    return `<span class="printuser deleted" data-id="${revision.user_id}"></span>`
  }
  const userId = revision.author["user-id"]
  const userName = escapeHtml(revision.author["user-name"])
  const profileUrl = escapeHtmlAttribute(
    revision.author["user-profile-url"].replace(/^http:/u, "https:")
  )
  const linkInner = `href="${profileUrl}" onclick="WIKIDOT.page.listeners.userInfo(${userId}); return false;" `
  const avatarData = revision.author["user-avatar-data"]
  const karmaBadge = karmaBadgeSrc(revision.author["user-karma"])
  const avatar = avatarData
    ? `<a ${linkInner} ><img class="small" src="${escapeHtmlAttribute(avatarData.replace(/^http:/u, "https:"))}" alt="${escapeApostrophes(userName)}" style="background-image:url(${karmaBadge})"/></a>`
    : ""
  return `<span class="printuser avatarhover">${avatar}<a ${linkInner}>${userName}</a></span>`
}

export const renderWikidotPageRevisionVersion = (revision: WikidotHistoryRevision) => {
  const displayedRevisionNumber = revision.timeline_number ?? revision.revision_number
  const created = renderVersionCreatedOdate(revision.created_at)
  const comment = revision.comments
    ? `\t\t<div style="margin: 4px 0">\n\t\t\t<em>${escapeHtml(revision.comments)}</em>\n\t\t</div>\n`
    : ""
  return `<div id="page-version-info">
\t\t<table>
\t\t\t<tr>
\t\t\t\t<td>
\t\t\t\t\tRevision no.:
\t\t\t\t</td>
\t\t\t\t<td>\t
\t\t\t\t\t${displayedRevisionNumber}
\t\t\t\t</td>
\t\t\t</tr>
\t\t\t<tr>
\t\t\t\t<td>Date created:</td>
\t\t\t\t<td>
\t\t\t\t\t${created}
\t\t\t\t</td>
\t\t\t</tr>
\t\t\t<tr>
\t\t\t\t<td>By:</td>
\t\t\t\t<td>
\t\t\t\t\t${renderVersionPrintuser(revision)}
\t\t\t\t</td>
\t\t\t</tr>
\t\t\t<tr>
\t\t\t\t<td>
\t\t\t\t\tPage name:
\t\t\t\t</td>
\t\t\t\t<td>\t
\t\t\t\t\t${escapeHtml(revision.slug ?? "")}
\t\t\t\t</td>
\t\t\t</tr>
\t\t</table>
${comment}\t\t\t\t<a href="javascript:void(0)" onclick="OZONE.visuals.scrollTo('action-area')">Down to versions</a>
\t\t| <a href="javascript:void(0)" onclick="document.getElementById('page-version-info').style.display='none'">Close this box</a>
\t</div>\n\n\n\n${revision.compiled_body_html ?? ""}`
}

export type WikidotPageFileListItem = {
  file_id: number
  name: string
  mime: string
  size: number
  content_type_label?: string | null
  content_type_description?: string | null
}

export type WikidotPageFilesRenderOptions = {
  pageId?: number
  totalCount?: number
  totalBytes?: number
}

const storedDescriptor = (value: string | null | undefined) => {
  const text = value?.trim()
  return text ? text : null
}

const filesPageIdMarkup = (pageId: number | undefined) =>
  typeof pageId === "number" && Number.isSafeInteger(pageId)
    ? `\n<div id="files-page-id" style="display: none">${pageId}</div>`
    : ""

const fileModuleActions = (pageId: number | undefined) =>
  `<div style="margin-top:1em; text-align: center; font-size: 120%;">
<a href="javascript:;" id="show-upload-button" class="btn btn-large btn-lg btn-primary">Upload a file from your computer</a>${" "}
</div>
<div id="file-action-area">
</div>

<div style="display: none" id="file-options-template">
  <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.renameFile(event)" class="btn btn-default btn-sm btn-small">Rename</a>
  <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.moveFile(event)" class="btn btn-default btn-sm btn-small">Move</a>
  <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.deleteFile(event)" class="btn btn-danger btn-sm btn-small">Delete</a>
</div>${filesPageIdMarkup(pageId)}`

const renderFileListRow = (encodedPageSlug: string, file: WikidotPageFileListItem) => {
  const label = escapeHtml(storedDescriptor(file.content_type_label) ?? file.mime)
  const description = storedDescriptor(file.content_type_description)
  const title = description === null ? label : escapeHtml(description)
  const href = `/local--files/${encodedPageSlug}/${encodeURIComponent(file.name)}`
  return `\t\t\t\t\t<tr id="file-row-${file.file_id}">
\t\t\t\t<td>
\t\t\t\t\t<a href="${href}">${escapeHtml(file.name)}</a>
\t\t\t\t</td>
\t\t\t\t<td>
\t\t\t\t\t<span title="${title}">${label}</span>
\t\t\t\t</td>
\t\t\t\t<td>
\t\t\t\t\t${wikidotFileSize(file.size)}
\t\t\t\t</td>
\t\t\t\t<td>
          <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.fileMoreInfo(event, ${file.file_id})" class="btn btn-info btn-sm btn-small"><i class='icon-info'></i> Info</a>
          <a href="javascript:;" onclick="toggleFileOptions(${file.file_id})" class="btn btn-primary btn-sm btn-small"><i class="icon-plus"></i> Options</a>
\t\t\t\t</td>\t\t\t\t
\t\t\t</tr>
`
}

export const renderWikidotPageFiles = (
  pageSlug: string,
  files: WikidotPageFileListItem[],
  options: WikidotPageFilesRenderOptions = {}
) => {
  const totalCount = options.totalCount ?? files.length
  const totalBytes = options.totalBytes ?? files.reduce((sum, file) => sum + file.size, 0)
  if (totalCount === 0) {
    return `<h1>Files</h1>\n\n\t<p>\n\t\tNo files attached to this page\t\t\n\t</p>\n\n${fileModuleActions(options.pageId)}`
  }

  let rows = ""
  if (files.length > 0) {
    const encodedPageSlug = encodeURIComponent(pageSlug)
    for (const file of files) rows += renderFileListRow(encodedPageSlug, file)
  }
  return `<h1>Files</h1>

\t<p>
\t\tTotal files: ${totalCount}
\t\t<br/>
\t\tTotal size: ${wikidotFileSize(totalBytes)}
\t</p>

\t<table class="table table-striped table-hover page-files">
\t\t<thead>
\t\t  <tr>
\t\t\t  <th>File name</th>
\t\t\t  <th>File type</th>
\t\t\t  <th>Size</th>
\t\t\t  <th></th>
\t\t  </tr>
\t\t</thead>

    <tbody>
${rows}</tbody>
\t</table>

<div style="text-align: center">

</div>

${fileModuleActions(options.pageId)}`
}
