/**
 * The site root and the default page's slug are one assembled page. Live
 * Wikidot uses one document title for both URLs: the stored page title
 * joined to the site name when that title is non-empty (`Main - SCP
 * Foundation` on scp-wiki `/` and `/main`, 2026-12-06), and the site name
 * alone when the stored title is empty (`SCP財団` on scp-jp `/` and `/main`
 * the same day).
 *
 * Forum document titles measured the same day on scp-wiki are separate
 * phrases. Start and hidden are `Forum Categories - {site}`. An existing
 * category is `Forum Category - {site} {category title}` (site name, then
 * one space, then the stored category name). A missing category is `Forum
 * Category - {site}`. An existing thread is `{thread title} - {site}`. A
 * missing thread is `Thread - {site}`.
 */
export const ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES = new Set([
  "/(app)",
  "/(app)/[slug]/[...extra]"
])

const FORUM_START_ROUTE = "/(app)/forum/start/[...extra]"
const FORUM_CATEGORY_ROUTE = "/(app)/forum/c-[category=id]/[...name]"
const FORUM_THREAD_ROUTE = "/(app)/forum/t-[thread=id]/[...name]"

const storedForumTitle = (title: string | null | undefined) =>
  typeof title === "string" && title !== "" ? title : null

const forumDocumentTitle = (
  routeId: string | null | undefined,
  siteName: string,
  forumCategoryTitle: string | null | undefined,
  forumThreadTitle: string | null | undefined
) => {
  if (routeId === FORUM_START_ROUTE) return `Forum Categories - ${siteName}`
  if (routeId === FORUM_CATEGORY_ROUTE) {
    const categoryTitle = storedForumTitle(forumCategoryTitle)
    return categoryTitle
      ? `Forum Category - ${siteName} ${categoryTitle}`
      : `Forum Category - ${siteName}`
  }
  if (routeId === FORUM_THREAD_ROUTE) {
    const threadTitle = storedForumTitle(forumThreadTitle)
    return threadTitle ? `${threadTitle} - ${siteName}` : `Thread - ${siteName}`
  }
  return null
}

export const assembledPageDocumentTitle = ({
  routeId,
  pageTitle,
  siteName,
  importedWikidot,
  manageSiteTakeover,
  forumCategoryTitle,
  forumThreadTitle,
  pageError = false
}: {
  routeId: string | null | undefined
  pageTitle: string | null | undefined
  siteName: string
  importedWikidot: boolean
  manageSiteTakeover: boolean
  forumCategoryTitle?: string | null
  forumThreadTitle?: string | null
  pageError?: boolean
}): string => {
  if (manageSiteTakeover) return siteName
  if (!pageError) {
    const forumTitle = forumDocumentTitle(
      routeId,
      siteName,
      forumCategoryTitle,
      forumThreadTitle
    )
    if (forumTitle !== null) return forumTitle
  }
  if (!pageTitle || !ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES.has(routeId ?? "")) {
    return siteName
  }
  const separator = importedWikidot ? " - " : " | "
  return `${pageTitle}${separator}${siteName}`
}
