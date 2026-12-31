import type { LegacyActionParameters } from "./wikidot-legacy-actions.ts"
import type {
  MembershipActionRuntime,
  MembershipBrowserAction
} from "./wikidot-membership-actions.ts"
import type { SiteChangesActionParameters } from "./wikidot-site-changes.ts"

export type MembershipActionParameters = {
  actions: MembershipBrowserAction[]
  runtime: MembershipActionRuntime
}

export type WikidotPageContentBehaviorParameters = {
  legacy: LegacyActionParameters
  membership: MembershipActionParameters
  siteChanges: SiteChangesActionParameters
}

type BehaviorResult = {
  destroy?: () => void
}

type ParameterizedBehavior<Parameters, Result extends BehaviorResult> = (
  node: HTMLElement,
  parameters: Parameters
) => Result

type SimpleBehavior<Result extends BehaviorResult> = (node: HTMLElement) => Result

export type WikidotPageContentBehaviorActions = {
  gallery: SimpleBehavior<BehaviorResult>
  legacy: ParameterizedBehavior<
    LegacyActionParameters,
    BehaviorResult & { update: (parameters: LegacyActionParameters) => void }
  >
  membership: ParameterizedBehavior<
    MembershipActionParameters,
    BehaviorResult & { update: (parameters: MembershipActionParameters) => void }
  >
  siteChanges: ParameterizedBehavior<
    SiteChangesActionParameters,
    BehaviorResult & { update: (parameters: SiteChangesActionParameters) => void }
  >
  tabviews: SimpleBehavior<BehaviorResult>
  foldableLists: SimpleBehavior<BehaviorResult>
  collapsibles: SimpleBehavior<BehaviorResult>
  toc: SimpleBehavior<BehaviorResult>
  footnotes: SimpleBehavior<BehaviorResult>
}

export const createWikidotPageContentBehaviorInstaller = (
  actions: WikidotPageContentBehaviorActions
) => {
  return (node: HTMLElement, parameters: WikidotPageContentBehaviorParameters) => {
    const gallery = actions.gallery(node)
    const legacy = actions.legacy(node, parameters.legacy)
    const siteChanges = actions.siteChanges(node, parameters.siteChanges)
    const membership = actions.membership(node, parameters.membership)
    const tabviews = actions.tabviews(node)
    const foldableLists = actions.foldableLists(node)
    const collapsibles = actions.collapsibles(node)
    const toc = actions.toc(node)
    const footnotes = actions.footnotes(node)

    return {
      update(next: WikidotPageContentBehaviorParameters) {
        legacy.update(next.legacy)
        siteChanges.update(next.siteChanges)
        membership.update(next.membership)
      },
      destroy() {
        gallery.destroy?.()
        legacy.destroy?.()
        siteChanges.destroy?.()
        membership.destroy?.()
        tabviews.destroy?.()
        foldableLists.destroy?.()
        collapsibles.destroy?.()
        toc.destroy?.()
        footnotes.destroy?.()
      }
    }
  }
}
