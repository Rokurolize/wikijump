import type { WikidotSiteToolsReport } from "./wikidot-site-tools.ts"

export type WikidotHashMagicPagePane =
  "files" | "history" | "edit-page" | "edit-tags" | "site-tools" | WikidotSiteToolsReport

const HASH_MAGIC_COMMAND = /#_(\w*)/u

const PANE_BY_COMMAND: Record<string, WikidotHashMagicPagePane> = {
  files: "files",
  history: "history",
  editpage: "edit-page",
  edittags: "edit-tags",
  sitetools: "site-tools",
  wantedpages: "wanted-pages",
  orphanedpages: "orphaned-pages",
  draftpages: "draft-pages"
}

export function resolveWikidotHashMagicPagePane(
  href: string
): WikidotHashMagicPagePane | null {
  const command = HASH_MAGIC_COMMAND.exec(href)?.[1]?.toLowerCase() ?? ""
  return PANE_BY_COMMAND[command] ?? null
}

export function resolveWikidotHashMagicSiteToolsReport(
  href: string
): WikidotSiteToolsReport | null {
  const target = resolveWikidotHashMagicPagePane(href)
  return target === "wanted-pages" ||
    target === "orphaned-pages" ||
    target === "draft-pages"
    ? target
    : null
}
