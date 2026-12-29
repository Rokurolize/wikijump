function tocControl(node: HTMLElement, target: EventTarget | null) {
  if (!(target instanceof Element)) return null

  const link = target.closest<HTMLAnchorElement>("#toc-action-bar a")
  if (!link || !node.contains(link)) return null

  const toc = link.closest<HTMLElement>("div#toc")
  const controls = toc
    ? Array.from(toc.querySelectorAll<HTMLAnchorElement>("#toc-action-bar a"))
    : []
  const action = controls[0] === link ? "fold" : controls[1] === link ? "unfold" : null
  const list = toc?.querySelector<HTMLElement>("#toc-list")
  if (!action || controls.length !== 2 || !toc || !list) return null

  return { action, controls, list }
}

const TOC_LEGACY_CONTROL_SELECTOR = 'div#toc-action-bar a[onclick*="foldToc"]'

function initializeTocControls(node: HTMLElement) {
  for (const link of node.querySelectorAll<HTMLAnchorElement>(
    TOC_LEGACY_CONTROL_SELECTOR
  )) {
    link.removeAttribute("onclick")
  }
}

function initializeAddedTocControls(added: Element) {
  if (added.matches(TOC_LEGACY_CONTROL_SELECTOR)) added.removeAttribute("onclick")
  if (added.childElementCount === 0) return
  for (const link of added.querySelectorAll<HTMLAnchorElement>(
    TOC_LEGACY_CONTROL_SELECTOR
  )) {
    link.removeAttribute("onclick")
  }
}

export function wikidotToc(node: HTMLElement) {
  const controller = new AbortController()

  const initialize = () => initializeTocControls(node)
  initialize()

  node.addEventListener(
    "click",
    (event) => {
      const control = tocControl(node, event.target)
      if (!control) return

      const folding = control.action === "fold"
      control.list.style.display = folding ? "none" : "block"
      control.controls[0].style.display = folding ? "none" : ""
      control.controls[1].style.display = folding ? "" : "none"
      event.preventDefault()
    },
    { signal: controller.signal }
  )

  const observer = new MutationObserver((records) => {
    for (const record of records) {
      for (const added of record.addedNodes) {
        if (added instanceof Element) initializeAddedTocControls(added)
      }
    }
  })
  observer.observe(node, { childList: true, subtree: true })

  return {
    destroy() {
      observer.disconnect()
      controller.abort()
    }
  }
}
