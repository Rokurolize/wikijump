import type { installWikidotCategories } from "./wikidot-categories.ts"
import type { installWikidotHovertips } from "./wikidot-hovertips.ts"
import type { installWikidotMathCopy } from "./wikidot-math-copy.ts"
import type { installWikidotNewPageHelper } from "./wikidot-new-page-helper.ts"
import type { installWikidotOdates } from "./wikidot-odates.ts"
import type { installWikidotTimers } from "./wikidot-timers.ts"

export type WikidotDocumentBehaviorParameters = {
  window: Window & typeof globalThis
  document: Document
  importedWikidot: boolean
  notifyError: (message: string) => void
}

export type WikidotDocumentBehaviorActions = {
  categories: typeof installWikidotCategories
  newPageHelper: typeof installWikidotNewPageHelper
  hovertips: typeof installWikidotHovertips
  odates: typeof installWikidotOdates
  timers: typeof installWikidotTimers
  mathCopy: typeof installWikidotMathCopy
}

export const createWikidotDocumentBehaviorInstaller = (
  actions: WikidotDocumentBehaviorActions
) => {
  return (parameters: WikidotDocumentBehaviorParameters) => {
    const cleanups = [
      actions.categories(parameters.window),
      actions.newPageHelper(parameters.window, parameters.notifyError),
      parameters.importedWikidot ? actions.hovertips(parameters.document) : undefined,
      // Odate spans occur in rendered wikitext on every site, not only in
      // imported Wikidot layouts; as with OZONE, the rewrite to the span's
      // declared format in the viewer's timezone has to run everywhere,
      // otherwise the server-rendered UTC fallback text stays visible.
      actions.odates(parameters.document),
      actions.timers(parameters.document),
      // Math source lives in rendered article content on every layout, including
      // native surfaces that render user-generated wikitext.
      actions.mathCopy(parameters.document)
    ]
    return () => {
      for (const cleanup of cleanups) cleanup?.()
    }
  }
}
