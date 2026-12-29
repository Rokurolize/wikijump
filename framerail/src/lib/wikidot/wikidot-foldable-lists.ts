/* eslint-disable no-script-url -- Preserve the source-compatible foldable link value. */
export function wikidotFoldableLists(node: HTMLElement): { destroy: () => void } {
  const containerSelector = "div.foldable-list-container"
  const controlSelector = ".creditButton, .fader, .close-credits"
  const dialogSelector = "#credit-view, #u-credit-view, .modalcontainer"
  const controller = new AbortController()
  const containers = new WeakSet<Element>()
  const originalDisplays = new WeakMap<Element, string>()
  const pendingFocus = new Map<Element, () => void>()
  const cancelFocus = (owner: Element) => pendingFocus.get(owner)?.()
  const focusRevealedDialog = (owner: Element) => {
    cancelFocus(owner)
    const close = owner.querySelector<HTMLElement>(".close-credits")
    if (!close) return
    const cleanup = () => {
      cancelAnimationFrame(frame)
      owner.removeEventListener("transitionend", attempt)
      owner.removeEventListener("animationend", attempt)
      pendingFocus.delete(owner)
    }
    const attempt = () => {
      if (
        controller.signal.aborted ||
        !node.contains(owner) ||
        !owner.classList.contains("unfolded")
      ) {
        cleanup()
        return
      }
      if (
        getComputedStyle(close).visibility !== "visible" ||
        close.getClientRects().length === 0
      ) {
        return
      }
      if (!close.closest(".modalcontainer")?.contains(document.activeElement)) {
        close.focus()
      }
      cleanup()
    }
    pendingFocus.set(owner, cleanup)
    owner.addEventListener("transitionend", attempt)
    owner.addEventListener("animationend", attempt)
    const frame = requestAnimationFrame(attempt)
  }
  const initializeFoldableList = (list: HTMLUListElement) => {
    if (originalDisplays.has(list)) return
    let parent = list.parentElement
    while (parent && !parent.classList.contains("foldable-list-container")) {
      if (parent.tagName === "LI") break
      parent = parent.parentElement
    }
    if (parent?.tagName !== "LI") return
    originalDisplays.set(list, list.style.display)
    if (!parent.classList.contains("folded") && !parent.classList.contains("unfolded")) {
      parent.classList.add("folded")
    }
    list.style.display = parent.classList.contains("unfolded")
      ? (originalDisplays.get(list) ?? "")
      : "none"
    const first = parent.firstChild
    if (first && !(first instanceof HTMLAnchorElement)) {
      const link = document.createElement("a")
      link.href = "javascript:;"
      parent.insertBefore(link, first)
      link.append(first)
    }
  }
  const configureDialog = (dialog: Element, dialogOwner: Element) => {
    dialog.setAttribute("role", "dialog")
    dialog.setAttribute("aria-modal", "true")
    dialog.setAttribute(
      "aria-hidden",
      String(!dialogOwner.classList.contains("unfolded"))
    )
  }
  const configureControl = (control: Element) => {
    control.setAttribute("role", "button")
    control.setAttribute("tabindex", "0")
    control.setAttribute(
      "aria-label",
      control.classList.contains("creditButton") ? "Info" : "Close Info"
    )
  }
  const configureCreditExpanded = (control: Element, dialogOwner: Element) => {
    control.setAttribute(
      "aria-expanded",
      String(dialogOwner.classList.contains("unfolded"))
    )
  }
  const revealCurrentPageLink = (link: HTMLAnchorElement) => {
    const target = link.href.replace(/^[a-z]*:\/\/[^/]+\/([^/]+).*/, "/$1")
    if (target !== window.location.pathname) return
    let parent = link.parentElement
    while (parent && !parent.classList.contains("foldable-list-container")) {
      if (parent.tagName === "LI" && parent.classList.contains("folded")) {
        parent.classList.replace("folded", "unfolded")
        const list = parent.querySelector("ul")
        if (list) list.style.display = originalDisplays.get(list) ?? ""
      }
      parent = parent.parentElement
    }
  }
  const forEachMatching = (
    root: Element,
    selector: string,
    apply: (element: Element) => void
  ) => {
    if (root.matches(selector)) apply(root)
    if (root.childElementCount === 0) return
    for (const element of root.querySelectorAll(selector)) apply(element)
  }

  const initialize = (targets?: Iterable<Element>) => {
    for (const container of targets ?? node.querySelectorAll(containerSelector)) {
      let owner = container.parentElement
      while (owner && owner.tagName !== "LI") owner = owner.parentElement
      const dialogOwner = container.closest("li")
      const dialog = dialogOwner?.querySelector(
        "#credit-view, #u-credit-view, .modalcontainer"
      )
      // Only a list that actually carries the dialog this container
      // controls is the item's foldable content (the credit panel list).
      // Other lists inside the item are authored structure, such as the
      // colmod placeholder list: Wikidot leaves them untouched, with no
      // inserted toggle anchor and no inline display.
      const ownedList = owner?.querySelector("ul")
      if (ownedList && dialog && ownedList.contains(dialog)) {
        initializeFoldableList(ownedList)
      }
      for (const list of container.querySelectorAll("ul")) {
        initializeFoldableList(list)
      }
      if (dialog && dialogOwner) configureDialog(dialog, dialogOwner)
      for (const control of container.matches(controlSelector)
        ? [container]
        : container.querySelectorAll(controlSelector)) {
        configureControl(control)
      }
      if (dialogOwner) {
        for (const control of dialogOwner.querySelectorAll(".creditButton")) {
          configureCreditExpanded(control, dialogOwner)
        }
      }
      for (const link of container.querySelectorAll("a")) {
        revealCurrentPageLink(link)
      }
      if (containers.has(container)) continue
      containers.add(container)
      container.addEventListener(
        "click",
        (event) => {
          let target =
            event.target instanceof Element
              ? event.target
              : (event.target as Element | null)?.parentElement
          if (!target) return
          cancelFocus(target)
          const infoAction = target.closest(".creditButton, .fader, .close-credits")
          if (
            target.tagName === "A" &&
            (target as HTMLAnchorElement).href !== "#" &&
            (target as HTMLAnchorElement).href !== "javascript:;" &&
            !infoAction
          ) {
            return
          }
          while (
            target &&
            (target.tagName !== "LI" ||
              (!target.classList.contains("folded") &&
                !target.classList.contains("unfolded")))
          ) {
            target = target.parentElement
          }
          if (!target) return
          const list = target.querySelector("ul")
          const folded = target.classList.contains("folded")
          target.classList.replace(
            folded ? "folded" : "unfolded",
            folded ? "unfolded" : "folded"
          )
          if (list) {
            list.style.display = folded ? (originalDisplays.get(list) ?? "") : "none"
          }
          const dialog = target.querySelector(
            "#credit-view, #u-credit-view, .modalcontainer"
          )
          if (dialog) dialog.setAttribute("aria-hidden", String(!folded))
          for (const control of target.querySelectorAll(".creditButton")) {
            control.setAttribute("aria-expanded", String(folded))
          }
          if (folded) {
            focusRevealedDialog(target)
          } else if (
            event.target instanceof Element &&
            event.target.closest(".fader, .close-credits")
          ) {
            target.querySelector<HTMLElement>(".creditButton")?.focus()
          }
          event.preventDefault()
        },
        { signal: controller.signal }
      )
    }
  }
  const initializeAddedContent = (container: Element, added: Element) => {
    forEachMatching(added, "ul", (list) =>
      initializeFoldableList(list as HTMLUListElement)
    )
    const dialogOwner = container.closest("li")
    let addedDialog: Element | null = null
    forEachMatching(added, dialogSelector, (dialog) => {
      addedDialog ??= dialog
    })
    const dialog = addedDialog ? dialogOwner?.querySelector(dialogSelector) : null
    if (dialog && dialogOwner) configureDialog(dialog, dialogOwner)
    if (!container.matches(controlSelector)) {
      forEachMatching(added, controlSelector, configureControl)
    }
    if (dialogOwner) {
      forEachMatching(added, ".creditButton", (control) =>
        configureCreditExpanded(control, dialogOwner)
      )
    }
    forEachMatching(added, "a", (link) =>
      revealCurrentPageLink(link as HTMLAnchorElement)
    )
  }

  const initializeChanged = (records: MutationRecord[]) => {
    const targets = new Set<Element>()
    const targetContainer = (container: Element) => {
      if (node.contains(container)) targets.add(container)
    }
    const reconcile = (element: Element) => {
      const enclosing = element.closest(containerSelector)
      if (enclosing && node.contains(enclosing)) {
        targetContainer(enclosing)
        return
      }
      const owner = element.closest("li")
      if (!owner || !node.contains(owner)) return
      for (const container of owner.querySelectorAll(containerSelector)) {
        targetContainer(container)
      }
    }

    for (const record of records) {
      const targetElement =
        record.target instanceof Element ? record.target : record.target.parentElement
      for (const added of record.addedNodes) {
        if (!(added instanceof Element)) {
          if (targetElement) reconcile(targetElement)
          continue
        }

        let addedContainer = false
        forEachMatching(added, containerSelector, (container) => {
          addedContainer = true
          targetContainer(container)
        })
        const enclosing = added.parentElement?.closest(containerSelector)
        if (enclosing && node.contains(enclosing)) {
          initializeAddedContent(enclosing, added)
        } else if (!addedContainer) {
          const location = targetElement ?? added.parentElement
          if (location) reconcile(location)
        }
      }
      if (record.removedNodes.length > 0 && targetElement) reconcile(targetElement)
    }
    if (targets.size > 0) initialize(targets)
  }

  initialize()
  const observer = new MutationObserver(initializeChanged)
  observer.observe(node, { childList: true, subtree: true })

  const keydown = (event: KeyboardEvent) => {
    const target = event.target instanceof Element ? event.target : null
    const control = target?.closest(".creditButton, .fader, .close-credits")
    if (control) {
      control.setAttribute("role", "button")
      control.setAttribute("tabindex", "0")
      control.setAttribute(
        "aria-label",
        control.classList.contains("creditButton") ? "Info" : "Close Info"
      )
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault()
        ;(control as HTMLElement).click()
        return
      }
    }

    const dialog = target?.closest(".modalcontainer")
    if (!dialog) return
    const owner = dialog.closest("li.folded, li.unfolded")
    if (!owner) return
    if (event.key === "Escape") {
      event.preventDefault()
      cancelFocus(owner)
      const opener = owner.querySelector<HTMLElement>(".creditButton")
      const list = owner.querySelector("ul")
      owner.classList.replace("unfolded", "folded")
      if (list) list.style.display = "none"
      const panel = dialog.closest("#credit-view, #u-credit-view") ?? dialog
      panel.setAttribute("aria-hidden", "true")
      opener?.setAttribute("aria-expanded", "false")
      opener?.focus()
      return
    }
    if (event.key !== "Tab") return
    const focusable = [
      ...dialog.querySelectorAll<HTMLElement>(
        'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
      )
    ].filter((element) => element.getAttribute("aria-hidden") !== "true")
    if (focusable.length === 0) {
      event.preventDefault()
      dialog.querySelector<HTMLElement>(".close-credits")?.focus()
      return
    }
    const first = focusable[0]
    const last = focusable.at(-1) as HTMLElement
    if (
      event.shiftKey &&
      (document.activeElement === first || !dialog.contains(document.activeElement))
    ) {
      event.preventDefault()
      last.focus()
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault()
      first.focus()
    }
  }
  node.addEventListener("keydown", keydown, { signal: controller.signal })
  return {
    destroy() {
      observer.disconnect()
      for (const cancel of pendingFocus.values()) cancel()
      controller.abort()
    }
  }
}
