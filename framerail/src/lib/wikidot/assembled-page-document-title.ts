/**
 * The site root and the default page's slug are one assembled page. Live
 * Wikidot uses one document title for both URLs: the stored page title
 * joined to the site name when that title is non-empty (`Main - SCP
 * Foundation` on scp-wiki `/` and `/main`, 2026-12-06), and the site name
 * alone when the stored title is empty (`SCP財団` on scp-jp `/` and `/main`
 * the same day).
 */
export const ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES = new Set([
  "/(app)",
  "/(app)/[slug]/[...extra]"
])

export const assembledPageDocumentTitle = ({
  routeId,
  pageTitle,
  siteName,
  importedWikidot,
  manageSiteTakeover
}: {
  routeId: string | null | undefined
  pageTitle: string | null | undefined
  siteName: string
  importedWikidot: boolean
  manageSiteTakeover: boolean
}): string => {
  if (manageSiteTakeover) return siteName
  if (!pageTitle || !ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES.has(routeId ?? "")) {
    return siteName
  }
  const separator = importedWikidot ? " - " : " | "
  return `${pageTitle}${separator}${siteName}`
}
