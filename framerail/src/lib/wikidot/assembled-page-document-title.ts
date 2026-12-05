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
 *
 * Www.wikidot.com user-information titles measured the same day are also
 * separate. A found user is `Wikidot.com: {display name}` (`Wikidot.com:
 * The Administrator` for the-administrator). A missing user is `User
 * Information - Wikidot - Free and Pro Wiki Hosting`. Those titles do not
 * apply to article routes, forum routes, or native user pages.
 */
export const ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES = new Set([
  "/(app)",
  "/(app)/[slug]/[...extra]"
])

const FORUM_START_ROUTE = "/(app)/forum/start/[...extra]"
const FORUM_CATEGORY_ROUTE = "/(app)/forum/c-[category=id]/[...name]"
const FORUM_THREAD_ROUTE = "/(app)/forum/t-[thread=id]/[...name]"
const USER_INFO_ROUTE = "/(app)/user[x+3a]info/[target]"
const MISSING_USER_INFO_DOCUMENT_TITLE =
  "User Information - Wikidot - Free and Pro Wiki Hosting"

const storedForumTitle = (title: string | null | undefined) =>
  typeof title === "string" && title !== "" ? title : null

const storedDisplayName = (name: string | null | undefined) =>
  typeof name === "string" && name !== "" ? name : null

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

const userInfoDocumentTitle = (
  routeId: string | null | undefined,
  displayName: string | null | undefined
) => {
  if (routeId !== USER_INFO_ROUTE) return null
  const name = storedDisplayName(displayName)
  return name === null ? MISSING_USER_INFO_DOCUMENT_TITLE : `Wikidot.com: ${name}`
}

export const userInfoDisplayNameFromPageData = (
  routeId: string | null | undefined,
  pageData: unknown
): string | null => {
  if (routeId !== USER_INFO_ROUTE) return null
  if (!pageData || typeof pageData !== "object") return null
  const data = pageData as { view?: unknown; user?: { name?: unknown } | null }
  if (data.view !== "user_found") return null
  return storedDisplayName(typeof data.user?.name === "string" ? data.user.name : null)
}

export const assembledPageDocumentTitle = ({
  routeId,
  pageTitle,
  siteName,
  importedWikidot,
  manageSiteTakeover,
  forumCategoryTitle,
  forumThreadTitle,
  userInfoDisplayName,
  pageError = false
}: {
  routeId: string | null | undefined
  pageTitle: string | null | undefined
  siteName: string
  importedWikidot: boolean
  manageSiteTakeover: boolean
  forumCategoryTitle?: string | null
  forumThreadTitle?: string | null
  userInfoDisplayName?: string | null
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
    const userInfoTitle = userInfoDocumentTitle(routeId, userInfoDisplayName)
    if (userInfoTitle !== null) return userInfoTitle
  }
  if (!pageTitle || !ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES.has(routeId ?? "")) {
    return siteName
  }
  const separator = importedWikidot ? " - " : " | "
  return `${pageTitle}${separator}${siteName}`
}
