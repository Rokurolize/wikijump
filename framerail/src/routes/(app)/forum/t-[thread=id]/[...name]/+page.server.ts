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

export const load: PageServerLoad = async (event) => {
  const [data, parent] = await Promise.all([
    loadForumThreadRoute(event, { loadSiteInfo, wikidotForumModule }),
    event.parent()
  ])
  const internationalization = await translate(parent.locales, {
    "forum-post-permalink-copied": {}
  })
  let backlinks: ForumThreadBacklinkEntry[] = []
  if (
    typeof data.forumThreadId === "number" &&
    Number.isSafeInteger(data.forumThreadId) &&
    parent.site?.site_id
  ) {
    try {
      const response = await forumThreadBacklinks(
        parent.site.site_id,
        data.forumThreadId,
        getRequestContext(event.locals)
      )
      backlinks = response.pages
    } catch {
      backlinks = []
    }
  }
  return { ...data, backlinks, internationalization }
}
