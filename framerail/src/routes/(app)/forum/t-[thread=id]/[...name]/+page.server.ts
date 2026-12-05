import { wikidotForumModule } from "$lib/server/deepwell/forum"
import { translate } from "$lib/server/deepwell/translate"
import { loadForumThreadRoute } from "$lib/server/forum-routes"
import { loadSiteInfo } from "$lib/server/load/site-info"

import type { PageServerLoad } from "./$types"

export const load: PageServerLoad = async (event) => {
  const [data, parent] = await Promise.all([
    loadForumThreadRoute(event, { loadSiteInfo, wikidotForumModule }),
    event.parent()
  ])
  const internationalization = await translate(parent.locales, {
    "forum-post-permalink-copied": {}
  })
  return { ...data, internationalization }
}
