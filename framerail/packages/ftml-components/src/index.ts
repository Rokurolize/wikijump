import { installWjLatex, WjLatexElement } from "../../../src/lib/dom/wj-latex"
import { installWjTabs, WjTabsElement } from "../../../src/lib/dom/wj-tabs"

export { installWjLatex, installWjTabs, WjLatexElement, WjTabsElement }

export function registerFtmlComponents() {
  installWjTabs()
  installWjLatex()
}
