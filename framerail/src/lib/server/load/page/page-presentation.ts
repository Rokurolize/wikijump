import defaults from "../../../defaults.ts"

import { editorLabelKeys } from "../../../wikidot/editor-labels.ts"
import {
  buildWikidotPageActionLabels,
  selectWikidotPageRating,
  wikidotPageActionVisibility,
  wikidotPageDiscussHref
} from "../../../wikidot/wikidot-page-actions.ts"
import { buildWikidotPageInfoParts } from "../../../wikidot/wikidot-page-info.ts"
import { buildWikidotPageWatchLabel } from "../../../wikidot/wikidot-page-watch.ts"
import { toIntlLocales } from "../../../wikidot/wikidot-locale.ts"

import type { PageView } from "../../deepwell/views.ts"
import type { TranslateKeys } from "../../../types.ts"

interface PageTranslationContext {
  licenseName: string
  licenseUrl: string
  locales: string[]
  now?: number
}

interface WikidotPagePresentationContext {
  hasSession: boolean
  siteLocale: string
  now?: number
  combinedRating?: number | null
}

const staticBasePageTranslateKeys: TranslateKeys = {
  ...defaults.translateKeys,
  ...Object.fromEntries(Object.values(editorLabelKeys).map((key) => [key, {}])),
  "save": {},
  "cancel": {},
  "preview": {},
  "title": {},
  "alt-title": {},
  "tags": {},
  "wiki-page-revision-comments": {},
  "wiki-page-append-content": {},
  "wiki-page-layout": {},
  "wiki-page-layout.default": {},
  "wiki-page-layout.wikidot": {},
  "wiki-page-layout.wikijump": {},
  "wiki-page-meta-tag-name": {},
  "wiki-page-meta-tag-content": {},
  "footer-license-unless": {}
}

const staticFoundPageTranslateKeys: TranslateKeys = {
  "edit": {},
  "delete": {},
  "history": {},
  "move": {},
  "view": {},
  "vote": {},
  "layout": {},
  "parents": {},
  "options": {},
  "confirm": {},
  "share": {},
  "share.copied": {},
  "share.failed": {},
  "wiki-page-revision": {},
  "wiki-page-last-edit": {},
  "wiki-page-content-warning": {},
  "wiki-page-content-warning-dismiss": {},
  "wiki-page-module-ban-search-member": {},
  "wiki-page-module-ban-search-guest": {},
  "wiki-page-module-ban-search-banned": {},
  "wiki-page-module-ban-search-unavailable": {},
  "wiki-page-module-ban-search-rate-limited": {},
  "wiki-page-module-ban-search-sign-in": {},
  "wiki-page-module-ban-search-invalid": {},
  "wiki-page-attributions": {},
  "wiki-page-attribution-kind.author": {},
  "wiki-page-attribution-kind.rewrite": {},
  "wiki-page-attribution-kind.translator": {},
  "wiki-page-attribution-kind.maintainer": {},
  "wiki-page-revision-history": {},
  "wiki-page-revision-diff": {},
  "wiki-page-revision-diff.from": {},
  "wiki-page-revision-diff.to": {},
  "wiki-page-revision-diff.compare": {},
  "wiki-page-revision-diff.swap": {},
  "wiki-page-revision-diff.loading": {},
  "wiki-page-revision-diff.no-changes": {},
  "wiki-page-revision-diff.unavailable": {},
  "wiki-page-revision-diff.show-unchanged": { count: "{count}" },
  "wiki-page-revision-diff.show-full": {},
  "wiki-page-revision-diff.show-changes-only": {},
  "wiki-page-revision-view-unavailable": {},
  "wiki-page-revision-banner.title": {},
  "wiki-page-revision-banner.page": {},
  "wiki-page-revision-banner.close": {},
  "wiki-page-revision-number": {},
  "wiki-page-revision-created-at": {},
  "wiki-page-revision-user": {},
  "wiki-page-revision-rollback": {},
  "wiki-page-revision-edit-comment": {},
  "wiki-page-revision-type": {},
  "wiki-page-revision-type.create": {},
  "wiki-page-revision-type.regular": {},
  "wiki-page-revision-type.move": {},
  "wiki-page-revision-type.delete": {},
  "wiki-page-revision-type.rollback": {},
  "wiki-page-revision-type.undelete": {},
  "wiki-page-revision-type.undo": {},
  "wiki-page-vote": {},
  "wiki-page-vote.list": {},
  "wiki-page-vote.set": {},
  "wiki-page-vote.remove": {},
  "wiki-page-vote.score": {},
  "wiki-page-vote.description": {},
  "wiki-page-vote.like": {},
  "wiki-page-vote.dislike": {},
  "wiki-page-vote.cancel": {},
  "wiki-page-vote.who-rated": {},
  "wiki-page-vote.user": {},
  "files": {},
  "upload": {},
  "restore": {},
  "wiki-page-file": {},
  "wiki-page-file-no-files": {},
  "wiki-page-file-delete.confirmation": {},
  "wiki-page-file-delete.filename": {},
  "wiki-page-file-delete.page": {},
  "wiki-page-file-delete.confirm": {},
  "wiki-page-file-upload.select": {},
  "wiki-page-file-upload.name": {},
  "wiki-page-file.name": {},
  "wiki-page-file.created-at": {},
  "wiki-page-file.updated-at": {},
  "wiki-page-file.mime": {},
  "wiki-page-file.size": {},
  "wiki-page-file.page": {},
  "wiki-page-file-list.edit-description": {},
  "wiki-page-file-info.description": {},
  "wiki-page-file-info.no-description": {},
  "wiki-page-file-description": {},
  "wiki-page-file-description.label": {},
  "wiki-page-file-description.placeholder": {},
  "wiki-page-file-description.toast": {},
  "wiki-page-file-move-destination-page": {},
  "wiki-page-file-revision-type": {},
  "wiki-page-file-revision-type.create": {},
  "wiki-page-file-revision-type.regular": {},
  "wiki-page-file-revision-type.move": {},
  "wiki-page-file-revision-type.delete": {},
  "wiki-page-file-revision-type.rollback": {},
  "wiki-page-file-revision-type.undelete": {},
  "wiki-page-file-revision-type.undo": {},
  "wiki-page-file-history": {},
  "wiki-page-file-restore.new-page": {},
  "wiki-page-file-restore.new-name": {},
  "wiki-page-file-mirror-readonly.title": {},
  "wiki-page-file-mirror-readonly.lead-in": {},
  "wiki-page-file-mirror-readonly.message": {},
  "wiki-page-file-mirror-readonly.extra-message": {},
  "wiki-page-action-append": {},
  "wiki-page-action-edit-sections": {},
  "wiki-page-action-edit-meta": {},
  "wiki-page-action-watchers": {},
  "wiki-page-watchers-unimported": {},
  "wiki-page-action-backlinks": {},
  "wiki-page-action-lock": {},
  "wiki-page-action-rename-move": {},
  "wiki-page-lock": {},
  "wiki-page-lock.permission-only": {},
  "wiki-page-lock.author-or-permission-only": {},
  "wiki-page-lock.permission-only-text": {},
  "wiki-page-lock.author-or-permission-only-text": {},
  "wiki-page-lock.reason": {},
  "wiki-page-lock.expires-at": {},
  "wiki-page-lock.override": {},
  "wiki-page-lock.history": {},
  "wiki-page-lock.history-type": {},
  "wiki-page-lock.history-user": {},
  "wiki-page-lock.history-reason": {},
  "wiki-page-lock.history-created": {},
  "wiki-page-lock.history-expires": {},
  "wiki-page-lock.history-status": {},
  "wiki-page-lock.history-active": {},
  "wiki-page-lock.history-expired": {},
  "wiki-page-lock.history-removed": {},
  "wiki-page-lock.history-overridden": {},
  "wiki-page-lock.history-none": {},
  "wiki-page-lock.remove": {},
  "wiki-page-lock.license": {},
  "wiki-page-lock.license-status-inherited": {},
  "wiki-page-lock.license-status-custom": {},
  "wiki-page-lock.license-inherit": {},
  "wiki-page-lock.license-select": {},
  "wiki-page-lock.license-other": {},
  "wiki-page-lock.license-characters-left": { count: 300 },
  "wiki-page-lock.license-save": {},
  "wiki-page-lock.restrictions": {},
  "wiki-page-lock.restrictions-source": {},
  "wiki-page-lock.restrictions-history": {},
  "wiki-page-lock.restrictions-note": {},
  "wiki-page-lock.restrictions-save": {},
  "wiki-page-hold": {},
  "wiki-page-hold.active": {},
  "wiki-page-hold.reason": {},
  "wiki-page-hold.creator": {},
  "wiki-page-hold.created-at": {},
  "wiki-page-hold.place": {},
  "wiki-page-hold.lift": {},
  "wiki-page-hold.none": {},
  "wiki-page-hold.reason-placeholder": {},
  "wiki-page-hold.history": {},
  "wiki-page-hold.history-status": {},
  "wiki-page-hold.history-user": {},
  "wiki-page-hold.history-created": {},
  "wiki-page-hold.history-lifted": {},
  "wiki-page-hold.history-reason": {},
  "wiki-page-hold.history-status-active": {},
  "wiki-page-hold.history-status-lifted": {},
  "wiki-page-hold.toast-create": {},
  "wiki-page-hold.toast-lift": {},
  "wiki-page-edit": {},
  "wiki-page-parent": {},
  "children": {},
  "wiki-page-children": {},
  "wiki-page-children.no-children": {},
  "wiki-page-delete": {},
  "wiki-page-delete.consensus": {},
  "wiki-page-delete.approvals": {},
  "wiki-page-delete.request": {},
  "wiki-page-delete.approve": {},
  "wiki-page-delete.withdraw": {},
  "wiki-page-delete.reject": {},
  "wiki-page-delete.ready": {},
  "wiki-page-delete.override": {},
  "wiki-page-delete.refresh": {},
  "wiki-page-delete.failed": {},
  "wiki-page-delete.message": {},
  "wiki-page-move": {},
  "wiki-page-move.new-slug": {},
  "wiki-page-no-render": {},
  "wiki-page-no-title": {},
  "wiki-page-source": {},
  "wiki-page-view-source": {}
}

const unavailablePageTranslateKeys: TranslateKeys = {
  "restore": {},
  "wiki-page-restore": {},
  "wiki-page-restore.select": {},
  "wiki-page-create": {},
  "wiki-page-deleted": {
    datetime: "{$datetime}"
  }
}

const PAGE_LAST_EDIT_FORMAT_OPTIONS = {
  year: "numeric",
  month: "numeric",
  day: "numeric",
  hour: "numeric",
  minute: "numeric",
  second: "numeric"
} as const satisfies Intl.DateTimeFormatOptions
const MAX_PAGE_LAST_EDIT_FORMATTERS = 32
const pageLastEditFormatters = new Map<string, Intl.DateTimeFormat>()

const pageLastEditFormatter = (locales: string[]): Intl.DateTimeFormat => {
  const intlLocales = toIntlLocales(locales)
  const cacheKey = JSON.stringify([process.env.TZ ?? null, intlLocales])
  const cached = pageLastEditFormatters.get(cacheKey)
  if (cached) {
    pageLastEditFormatters.delete(cacheKey)
    pageLastEditFormatters.set(cacheKey, cached)
    return cached
  }

  const formatter = new Intl.DateTimeFormat(intlLocales, PAGE_LAST_EDIT_FORMAT_OPTIONS)
  if (pageLastEditFormatters.size >= MAX_PAGE_LAST_EDIT_FORMATTERS) {
    const oldestKey = pageLastEditFormatters.keys().next().value
    if (oldestKey !== undefined) pageLastEditFormatters.delete(oldestKey)
  }
  pageLastEditFormatters.set(cacheKey, formatter)
  return formatter
}

const formatPageLastEditDate = (updatedAt: number, locales: string[]): string => {
  const date = new Date(updatedAt)
  if (Number.isNaN(date.getTime())) return "Invalid Date"
  return pageLastEditFormatter(locales).format(date)
}

export const buildPageTranslateKeys = (
  response: PageView,
  { licenseName, licenseUrl, locales, now = Date.now() }: PageTranslationContext
): TranslateKeys => {
  const keys: TranslateKeys = {
    ...staticBasePageTranslateKeys,
    ...(response.type === "found"
      ? staticFoundPageTranslateKeys
      : unavailablePageTranslateKeys)
  }
  keys["footer-license-unless"] = {
    license: licenseName,
    "license_url": licenseUrl
  }

  if (response.type === "found") {
    const updatedAt = Date.parse(
      response.data.page.updated_at ?? response.data.page.created_at
    )
    const daysDiff = Math.floor((now - updatedAt) / 1000 / 86400)
    keys["wiki-page-revision"] = {
      revision: response.data.page_revision.revision_number
    }
    keys["wiki-page-last-edit"] = {
      date: formatPageLastEditDate(updatedAt, locales),
      days: daysDiff
    }
    keys["wiki-page-content-warning"] = {
      tags: (response.data.content_warning_matches?.warned_tags ?? []).join(", ")
    }
  }

  return keys
}

export const buildWikidotPagePresentation = (
  response: PageView,
  {
    hasSession,
    siteLocale,
    now = Date.now(),
    combinedRating = null
  }: WikidotPagePresentationContext
) => {
  if (response.type !== "found") {
    return {
      wikidot_page_info: null,
      wikidot_page_info_date: null,
      wikidot_page_actions: null,
      wikidot_page_watch: null
    }
  }

  const snapshot = response.data.wikidot_snapshot
  const imported = response.data.page.from_wikidot
  const revision = imported
    ? snapshot?.source_revision_count
    : response.data.page_revision.revision_number
  const updatedAt = imported
    ? snapshot?.source_updated_at
    : (response.data.page.updated_at ?? response.data.page.created_at)
  const wikidotPageInfoParts =
    revision !== undefined && updatedAt
      ? buildWikidotPageInfoParts({
          revision,
          updatedAt,
          now,
          locale: siteLocale
        })
      : null
  const wikidotPageInfo = wikidotPageInfoParts?.text ?? null
  const wikidotPageInfoDate = wikidotPageInfoParts?.date ?? null

  if (!imported) {
    return {
      wikidot_page_info: wikidotPageInfo,
      wikidot_page_info_date: wikidotPageInfoDate,
      wikidot_page_actions: null,
      wikidot_page_watch: null
    }
  }

  const sourceCommentCount = snapshot?.comments ?? null
  const { showRate, showDiscuss } = wikidotPageActionVisibility({
    sourceSite: snapshot?.source_site,
    ratingEnabled: response.data.page_rating.enabled,
    discussionEnabled: response.data.page_discussion.enabled,
    discussionThreadId: response.data.page.discussion_thread_id,
    sourceCommentCount
  })

  return {
    wikidot_page_info: wikidotPageInfo,
    wikidot_page_info_date: wikidotPageInfoDate,
    wikidot_page_actions: {
      ...buildWikidotPageActionLabels({
        rating: selectWikidotPageRating({
          combinedRating,
          importedRating: snapshot?.imported_rating ?? null
        }),
        comments: sourceCommentCount,
        locale: siteLocale,
        showRate,
        showDiscuss
      }),
      discussHref: wikidotPageDiscussHref({
        discussionThreadId: response.data.page.discussion_thread_id,
        pageSlug: response.data.page.slug
      })
    },
    wikidot_page_watch: buildWikidotPageWatchLabel({
      sourceSite: snapshot?.source_site,
      hasSession,
      locale: siteLocale
    })
  }
}
