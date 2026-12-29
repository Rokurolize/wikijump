const LEGACY_SCROLL_HANDLER =
  /^\s*WIKIDOT\.page\.utils\.scrollToReference\s*\(\s*(['"])([^'"]+)\1\s*\)\s*;?\s*$/u
const REFERENCE_TARGET_ID = /^(?:footnote(?:ref)?|bibitem|equation)-[A-Za-z0-9_-]+$/u
const FOOTNOTE_DEF_ID = /^footnote-[A-Za-z0-9_-]+$/u

export interface WikidotFootnotesOptions {
  /**
   * When true, clicking a footnote reference toggles a persistent
   * interactive popover instead of immediately jumping.
   */
  persistentPopover?: boolean
}

export class PersistentFootnoteState {
  private readonly pinned = new Set<string>()

  toggle(targetId: string): boolean {
    if (this.pinned.has(targetId)) {
      this.pinned.delete(targetId)
      return false
    }
    this.pinned.add(targetId)
    return true
  }

  open(targetId: string): void {
    this.pinned.add(targetId)
  }

  close(targetId: string): boolean {
    return this.pinned.delete(targetId)
  }

  closeAll(): void {
    this.pinned.clear()
  }

  isOpen(targetId: string): boolean {
    return this.pinned.has(targetId)
  }

  openIds(): string[] {
    return Array.from(this.pinned)
  }
}

export function isFootnoteDefinitionId(targetId: string): boolean {
  return FOOTNOTE_DEF_ID.test(targetId)
}

function buildFootnotePopoverElement(
  targetId: string,
  target: HTMLElement,
  onJump: () => void,
  onClose: () => void
): HTMLDivElement {
  const popover = document.createElement("div")
  popover.className = "wj-footnote-popover"
  popover.setAttribute("role", "dialog")
  popover.setAttribute("data-footnote-id", targetId)
  popover.style.cssText =
    "position:relative;display:inline-block;margin:0.35rem 0;padding:0.5rem 0.75rem;border:1px solid currentColor;border-radius:4px;background:var(--wj-surface,#fff);color:inherit;max-width:34rem;box-shadow:0 2px 8px rgba(0,0,0,0.18);z-index:20;"

  const content = document.createElement("span")
  content.className = "wj-footnote-popover-content"
  const clone = target.cloneNode(true) as HTMLElement
  const firstAnchor = clone.querySelector("a")
  if (firstAnchor?.getAttribute("href")?.startsWith(["javascript", ""].join(":"))) {
    firstAnchor.remove()
  }
  content.innerHTML = clone.innerHTML.replace(/^\s*\.\s*/u, "")

  const actions = document.createElement("span")
  actions.className = "wj-footnote-popover-actions"
  actions.style.cssText = "display:inline-flex;gap:0.4rem;margin-left:0.6rem;"

  const jumpBtn = document.createElement("button")
  jumpBtn.type = "button"
  jumpBtn.className = "wj-footnote-popover-jump"
  jumpBtn.textContent = "↓"
  jumpBtn.title = "Jump to footnote"
  jumpBtn.addEventListener("click", (event) => {
    event.preventDefault()
    event.stopPropagation()
    onJump()
  })

  const closeBtn = document.createElement("button")
  closeBtn.type = "button"
  closeBtn.className = "wj-footnote-popover-close"
  closeBtn.textContent = "×"
  closeBtn.title = "Close footnote"
  closeBtn.setAttribute("aria-label", "Close footnote")
  closeBtn.addEventListener("click", (event) => {
    event.preventDefault()
    event.stopPropagation()
    onClose()
  })

  actions.append(jumpBtn, closeBtn)
  popover.append(content, actions)
  return popover
}

export function legacyReferenceTargetId(onclick: string | null) {
  if (!onclick) return null

  const match = LEGACY_SCROLL_HANDLER.exec(onclick)
  const targetId = match?.[2]
  return targetId && REFERENCE_TARGET_ID.test(targetId) ? targetId : null
}

function legacyFootnoteTarget(link: HTMLAnchorElement) {
  return legacyReferenceTargetId(link.getAttribute("onclick"))
}

function initializeFootnoteLinks(
  node: HTMLElement,
  targets: WeakMap<HTMLAnchorElement, string>
) {
  for (const link of node.querySelectorAll<HTMLAnchorElement>("a[onclick]")) {
    const targetId = legacyFootnoteTarget(link)
    if (!targetId) continue

    targets.set(link, targetId)
    link.removeAttribute("onclick")
  }
}

function findFootnoteLink(
  node: HTMLElement,
  target: EventTarget | null,
  targets: WeakMap<HTMLAnchorElement, string>
) {
  if (!(target instanceof Element)) return null

  const link = target.closest<HTMLAnchorElement>("a")
  const targetId = link && node.contains(link) ? targets.get(link) : undefined
  return link && targetId ? { link, targetId } : null
}

function revealHiddenFootnoteTarget(node: HTMLElement, target: HTMLElement) {
  const ancestors: HTMLElement[] = []
  for (
    let parent = target.parentElement;
    parent && parent !== node;
    parent = parent.parentElement
  ) {
    ancestors.push(parent)
  }

  for (const ancestor of ancestors.reverse()) {
    if (ancestor.classList.contains("collapsible-block")) {
      const unfolded = Array.from(ancestor.children).find((child) =>
        child.classList.contains("collapsible-block-unfolded")
      )
      if (unfolded?.contains(target) && !target.getClientRects().length) {
        const folded = Array.from(ancestor.children).find((child) =>
          child.classList.contains("collapsible-block-folded")
        )
        folded?.querySelector<HTMLAnchorElement>("a.collapsible-block-link")?.click()
      }
    }

    if (ancestor.classList.contains("yui-content")) {
      const panels = Array.from(ancestor.children)
      const panel = panels.find((child) => child.contains(target))
      if (panel && !target.getClientRects().length) {
        const panelIndex = panels.indexOf(panel)
        const tabView = ancestor.closest<HTMLElement>(".yui-navset")
        const tabLinks = tabView?.querySelectorAll<HTMLAnchorElement>(
          ":scope > .yui-nav > li > a"
        )
        tabLinks?.[panelIndex]?.click()
      }
    }
  }

  return target.getClientRects().length > 0
}

function revealFootnoteTarget(target: HTMLElement) {
  const prefersReducedMotion = window.matchMedia(
    "(prefers-reduced-motion: reduce)"
  ).matches
  target.scrollIntoView({
    behavior: prefersReducedMotion ? "auto" : "smooth",
    block: "center"
  })

  if (prefersReducedMotion || typeof target.animate !== "function") return

  target.animate(
    [
      { outline: "0 solid transparent" },
      { outline: "3px solid rgba(255, 190, 0, 0.95)", offset: 0.15 },
      { outline: "3px solid transparent" }
    ],
    { duration: 1600, easing: "ease-out" }
  )
}

export function wikidotFootnotes(
  node: HTMLElement,
  options: WikidotFootnotesOptions = {}
) {
  const targets = new WeakMap<HTMLAnchorElement, string>()
  const popoverState = new PersistentFootnoteState()
  const openPopovers = new Map<
    string,
    { anchor: HTMLAnchorElement; popover: HTMLElement }
  >()
  const controller = new AbortController()
  const initialize = () => initializeFootnoteLinks(node, targets)

  const closePopover = (targetId: string) => {
    popoverState.close(targetId)
    const existing = openPopovers.get(targetId)
    if (existing) {
      existing.popover.remove()
      existing.anchor.setAttribute("aria-expanded", "false")
      openPopovers.delete(targetId)
    }
  }

  const togglePopover = (
    anchor: HTMLAnchorElement,
    targetId: string,
    target: HTMLElement
  ) => {
    if (popoverState.isOpen(targetId)) {
      closePopover(targetId)
      return
    }
    popoverState.open(targetId)
    anchor.setAttribute("aria-expanded", "true")
    const popover = buildFootnotePopoverElement(
      targetId,
      target,
      () => {
        if (revealHiddenFootnoteTarget(node, target)) revealFootnoteTarget(target)
      },
      () => closePopover(targetId)
    )
    const host = anchor.closest("sup") ?? anchor
    host.insertAdjacentElement("afterend", popover)
    openPopovers.set(targetId, { anchor, popover })
  }

  initialize()

  node.addEventListener(
    "click",
    (event) => {
      const footnoteLink = findFootnoteLink(node, event.target, targets)
      if (!footnoteLink) return

      event.preventDefault()
      const post = footnoteLink.link.closest(".post")
      const scopedPost = post && node.contains(post) ? (post as HTMLElement) : null
      const findInScope = (scope: HTMLElement): HTMLElement | null =>
        Array.from(scope.querySelectorAll<HTMLElement>("[id]")).find(
          (element) => element.id === footnoteLink.targetId
        ) ?? null
      const documentTarget =
        typeof node.ownerDocument?.getElementById === "function"
          ? node.ownerDocument.getElementById(footnoteLink.targetId)
          : null
      let target: HTMLElement | null
      if (scopedPost) {
        target =
          documentTarget && scopedPost.contains(documentTarget)
            ? (documentTarget as HTMLElement)
            : findInScope(scopedPost)
        if (!target && documentTarget && node.contains(documentTarget)) {
          target = documentTarget as HTMLElement
        }
      } else if (documentTarget && node.contains(documentTarget)) {
        target = documentTarget as HTMLElement
      } else {
        target = findInScope(node)
      }
      if (!target) return

      const wantPopover =
        isFootnoteDefinitionId(footnoteLink.targetId) &&
        (options.persistentPopover === true || event.shiftKey)
      if (wantPopover) {
        togglePopover(footnoteLink.link, footnoteLink.targetId, target)
        return
      }
      if (revealHiddenFootnoteTarget(node, target)) revealFootnoteTarget(target)
    },
    { signal: controller.signal }
  )

  node.ownerDocument?.addEventListener(
    "keydown",
    (event) => {
      if (event.key !== "Escape" || openPopovers.size === 0) return
      for (const targetId of popoverState.openIds()) {
        closePopover(targetId)
      }
    },
    { signal: controller.signal }
  )

  const observer = new MutationObserver(initialize)
  observer.observe(node, { childList: true, subtree: true })

  return {
    destroy() {
      for (const { popover } of openPopovers.values()) popover.remove()
      openPopovers.clear()
      popoverState.closeAll()
      observer.disconnect()
      controller.abort()
    }
  }
}
