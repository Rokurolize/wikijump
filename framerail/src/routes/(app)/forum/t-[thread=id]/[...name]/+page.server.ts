import {
  forumThreadBacklinks,
  wikidotForumModule,
  type ForumThreadBacklinkEntry
} from "$lib/server/deepwell/forum"
import { translate } from "$lib/server/deepwell/translate"
import { loadForumThreadRoute } from "$lib/server/forum-routes"
import { loadSiteInfo } from "$lib/server/load/site-info"
import { getRequestContext } from "$lib/server/request-context"

import type { PageServerLoad } from "./$types"

const loadBacklinks = async (
  siteId: number | undefined,
  forumThreadId: number | null,
  locals: App.Locals
): Promise<ForumThreadBacklinkEntry[]> => {
  if (
    typeof forumThreadId !== "number" ||
    !Number.isSafeInteger(forumThreadId) ||
    !siteId
  ) {
    return []
  }
  try {
    const response = await forumThreadBacklinks(
      siteId,
      forumThreadId,
      getRequestContext(locals)
    )
    return response.pages
  } catch {
    return []
  }
}

export const load: PageServerLoad = async (event) => {
  const [data, parent] = await Promise.all([
    loadForumThreadRoute(event, { loadSiteInfo, wikidotForumModule }),
    event.parent()
  ])
  const [internationalization, backlinks] = await Promise.all([
    translate(parent.locales, { "forum-post-permalink-copied": {} }),
    loadBacklinks(parent.site?.site_id, data.forumThreadId, event.locals)
  ])
  return { ...data, backlinks, internationalization }
}
