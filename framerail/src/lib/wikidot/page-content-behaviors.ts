import type { WikidotPageContentBehaviorParameters } from "./page-content-behaviors-installer.ts"

type RuntimeModule = typeof import("./page-content-behaviors-runtime.ts")
type BehaviorHandle = ReturnType<RuntimeModule["installWikidotPageContentBehaviors"]>

export type { WikidotPageContentBehaviorParameters } from "./page-content-behaviors-installer.ts"

export const loadWikidotPageContentBehaviors = (): Promise<RuntimeModule> =>
  import("./page-content-behaviors-runtime.ts")

export const createDeferredWikidotPageContentBehaviors = (
  load: () => Promise<RuntimeModule> = loadWikidotPageContentBehaviors
) => {
  return (node: HTMLElement, parameters: WikidotPageContentBehaviorParameters) => {
    let currentParameters = parameters
    let handle: BehaviorHandle | undefined
    let destroyed = false
    void load().then((module) => {
      if (!destroyed) {
        handle = module.installWikidotPageContentBehaviors(node, currentParameters)
      }
    })

    return {
      update(next: WikidotPageContentBehaviorParameters) {
        currentParameters = next
        handle?.update(next)
      },
      destroy() {
        destroyed = true
        handle?.destroy()
      }
    }
  }
}

export const wikidotPageContentBehaviors = createDeferredWikidotPageContentBehaviors()
