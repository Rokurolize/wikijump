import type { WikidotDocumentBehaviorParameters } from "./document-behaviors-installer.ts"

type RuntimeModule = typeof import("./document-behaviors-runtime.ts")

export type { WikidotDocumentBehaviorParameters } from "./document-behaviors-installer.ts"

export const loadWikidotDocumentBehaviors = (): Promise<RuntimeModule> =>
  import("./document-behaviors-runtime.ts")

export const createDeferredWikidotDocumentBehaviors = (
  load: () => Promise<RuntimeModule> = loadWikidotDocumentBehaviors
) => {
  return (parameters: WikidotDocumentBehaviorParameters) => {
    let cleanup: (() => void) | undefined
    let destroyed = false
    void load().then((module) => {
      if (!destroyed) cleanup = module.installWikidotDocumentBehaviors(parameters)
    })

    return () => {
      destroyed = true
      cleanup?.()
    }
  }
}

export const installDeferredWikidotDocumentBehaviors =
  createDeferredWikidotDocumentBehaviors()
