function directChildWithClass(parent: Element, className: string): HTMLElement | null {
  const child = Array.from(parent.children).find((element) =>
    element.classList.contains(className)
  )
  return child instanceof HTMLElement ? child : null
}

function activateCollapsible(link: HTMLAnchorElement): boolean {
  const root = link.closest<HTMLElement>("div.collapsible-block")
  if (!root) return false

  const folded = directChildWithClass(root, "collapsible-block-folded")
  const unfolded = directChildWithClass(root, "collapsible-block-unfolded")
  if (!folded || !unfolded) return false

  if (folded.contains(link)) {
    folded.style.display = "none"
    unfolded.style.display = "block"
    return true
  }

  const hideControl = link.closest<HTMLElement>(".collapsible-block-unfolded-link")
  if (!hideControl || !unfolded.contains(hideControl)) return false

  folded.style.display = "block"
  unfolded.style.display = "none"
  return true
}

function accordionControl(node: HTMLElement, target: EventTarget | null) {
  if (!(target instanceof Element)) return null

  const link = target.closest<HTMLAnchorElement>(
    'a.accordion-toggle[data-toggle="collapse"]'
  )
  if (!link || !node.contains(link)) return null

  const href = link.getAttribute("href")
  if (!href?.startsWith("#")) return null

  try {
    const panel = node.querySelector(href)
    return panel instanceof HTMLElement ? { link, panel } : null
  } catch {
    return null
  }
}

function activateAccordion(control: {
  link: HTMLAnchorElement
  panel: HTMLElement
}): boolean {
  const expanded = control.panel.classList.toggle("in")
  control.link.setAttribute("aria-expanded", String(expanded))
  return true
}

const COLLAPSE_SCOPE_SELECTOR =
  "wj-body, .wj-body-shell, .forum-post-body, .forum-post, #page-content"

function setCollapsibleOpen(root: HTMLElement, open: boolean): void {
  if (root instanceof HTMLDetailsElement) {
    root.open = open
    return
  }
  const folded = directChildWithClass(root, "collapsible-block-folded")
  const unfolded = directChildWithClass(root, "collapsible-block-unfolded")
  if (!folded || !unfolded) return
  folded.style.display = open ? "none" : "block"
  unfolded.style.display = open ? "block" : "none"
}

function isCollapsibleOpen(root: HTMLElement): boolean {
  if (root instanceof HTMLDetailsElement) return root.open
  const unfolded = directChildWithClass(root, "collapsible-block-unfolded")
  if (!unfolded) return false
  return unfolded.style.display !== "none"
}

function collapseAllButton(node: HTMLElement, target: EventTarget | null) {
  if (!(target instanceof Element)) return null
  const button = target.closest<HTMLButtonElement>("button[data-wj-collapse-action]")
  return button && node.contains(button) ? button : null
}

function activateCollapseAll(node: HTMLElement, button: HTMLButtonElement): boolean {
  const action = button.dataset.wjCollapseAction
  if (action !== "collapse" && action !== "expand" && action !== "toggle") {
    return false
  }

  // Scope strictly to the nearest body/forum-post container so separate
  // forum posts or embedded contexts never bleed into each other (#3244).
  const scope = button.closest<HTMLElement>(COLLAPSE_SCOPE_SELECTOR) ?? node
  const collapsibles = Array.from(
    scope.querySelectorAll<HTMLElement>(
      "div.collapsible-block, details.collapsible-block, details.wj-collapsible"
    )
  )

  let shouldOpen: boolean
  if (action === "expand") {
    shouldOpen = true
  } else if (action === "collapse") {
    shouldOpen = false
  } else {
    const anyOpen = collapsibles.some((el) => isCollapsibleOpen(el))
    shouldOpen = !anyOpen
  }

  for (const el of collapsibles) {
    setCollapsibleOpen(el, shouldOpen)
  }

  if (action === "toggle") {
    const nextText = shouldOpen
      ? button.dataset.wjCollapseText
      : button.dataset.wjExpandText
    if (nextText) button.textContent = nextText
  }

  return true
}

function collapsibleLink(node: HTMLElement, target: EventTarget | null) {
  if (!(target instanceof Element)) return null

  const link = target.closest<HTMLAnchorElement>("a.collapsible-block-link")
  return link && node.contains(link) ? link : null
}

export function wikidotCollapsibles(node: HTMLElement) {
  const controller = new AbortController()

  node.addEventListener(
    "click",
    (event) => {
      if (event.defaultPrevented) return

      const bulkButton = collapseAllButton(node, event.target)
      if (bulkButton && activateCollapseAll(node, bulkButton)) {
        event.preventDefault()
        return
      }

      const accordion = accordionControl(node, event.target)
      if (accordion && activateAccordion(accordion)) {
        event.preventDefault()
        return
      }

      const link = collapsibleLink(node, event.target)
      if (!link || !activateCollapsible(link)) return

      event.preventDefault()
    },
    { signal: controller.signal }
  )

  node.addEventListener(
    "keydown",
    (event) => {
      if (event.defaultPrevented) return

      const accordion = accordionControl(node, event.target)
      if (
        accordion &&
        (event.key === " " || event.key === "Spacebar" || event.key === "Enter")
      ) {
        if (activateAccordion(accordion)) event.preventDefault()
        return
      }

      if (event.key !== " " && event.key !== "Spacebar") return

      const link = collapsibleLink(node, event.target)
      if (!link || !activateCollapsible(link)) return

      event.preventDefault()
    },
    { signal: controller.signal }
  )

  return {
    destroy() {
      controller.abort()
    }
  }
}
