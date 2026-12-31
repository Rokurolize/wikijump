import { createWikidotDocumentBehaviorInstaller } from "./document-behaviors-installer.ts"
import { installWikidotCategories } from "./wikidot-categories.ts"
import { installWikidotHovertips } from "./wikidot-hovertips.ts"
import { installWikidotMathCopy } from "./wikidot-math-copy.ts"
import { installWikidotNewPageHelper } from "./wikidot-new-page-helper.ts"
import { installWikidotOdates } from "./wikidot-odates.ts"
import { installWikidotTimers } from "./wikidot-timers.ts"

export const installWikidotDocumentBehaviors = createWikidotDocumentBehaviorInstaller({
  categories: installWikidotCategories,
  newPageHelper: installWikidotNewPageHelper,
  hovertips: installWikidotHovertips,
  odates: installWikidotOdates,
  timers: installWikidotTimers,
  mathCopy: installWikidotMathCopy
})
