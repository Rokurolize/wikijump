import { createWikidotPageContentBehaviorInstaller } from "./page-content-behaviors-installer.ts"
import { wikidotCollapsibles } from "./wikidot-collapsibles.ts"
import { wikidotFoldableLists } from "./wikidot-foldable-lists.ts"
import { wikidotFootnotes } from "./wikidot-footnotes.ts"
import { wikidotGalleryLightbox } from "./wikidot-gallery-lightbox.ts"
import { wikidotLegacyActions } from "./wikidot-legacy-actions.ts"
import { wikidotMembershipActions } from "./wikidot-membership-actions.ts"
import { wikidotSiteChanges } from "./wikidot-site-changes.ts"
import { wikidotTabviews } from "./wikidot-tabviews.ts"
import { wikidotToc } from "./wikidot-toc.ts"

export const installWikidotPageContentBehaviors =
  createWikidotPageContentBehaviorInstaller({
    gallery: wikidotGalleryLightbox,
    legacy: wikidotLegacyActions,
    membership: wikidotMembershipActions,
    siteChanges: wikidotSiteChanges,
    tabviews: wikidotTabviews,
    foldableLists: wikidotFoldableLists,
    collapsibles: wikidotCollapsibles,
    toc: wikidotToc,
    footnotes: wikidotFootnotes
  })
