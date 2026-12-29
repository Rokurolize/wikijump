function directChildWithClass(parent: Element, className: string): Element | null {
  return (
    Array.from(parent.children).find((child) => child.classList.contains(className)) ??
    null
  )
}

function activateTab(link: HTMLAnchorElement): boolean {
  const item = link.parentElement
  const tabList = item?.parentElement
  const tabView = tabList?.parentElement

  if (
    item?.tagName !== "LI" ||
    tabList?.tagName !== "UL" ||
    !tabList.classList.contains("yui-nav") ||
    !tabView?.classList.contains("yui-navset")
  ) {
    return false
  }

  const items = Array.from(tabList.children).filter((child) => child.tagName === "LI")
  const selectedIndex = items.indexOf(item)
  const content = directChildWithClass(tabView, "yui-content")
  const panels = content ? Array.from(content.children) : []

  if (selectedIndex < 0 || selectedIndex >= panels.length) {
    return false
  }

  for (const [index, tabItem] of items.entries()) {
    const selected = index === selectedIndex
    tabItem.classList.toggle("selected", selected)
    if (selected) tabItem.setAttribute("title", "active")
    else tabItem.removeAttribute("title")
  }

  for (const [index, panel] of panels.entries()) {
    if (panel instanceof HTMLElement) {
      panel.style.display = index === selectedIndex ? "block" : "none"
    }
  }

  return true
}

export function wikidotTabviews(node: HTMLElement) {
  const controller = new AbortController()
  let cancelled = false
  let observer: MutationObserver | null = null
  let readyTimeout: number | null = null

  const activateTabView = (tabView: Element) => {
    tabView.classList.add("yui-navset-top")
    tabView
      .querySelector<HTMLElement>(":scope > .yui-nav > li.selected")
      ?.setAttribute("title", "active")
  }

  const activateInitialTabviews = () => {
    for (const tabView of node.querySelectorAll<HTMLElement>(".yui-navset")) {
      activateTabView(tabView)
    }
  }

  const activateChangedTabviews = (records: MutationRecord[]) => {
    const changed = new Set<Element>()
    const collect = (element: Element) => {
      const enclosing = element.closest(".yui-navset")
      if (enclosing && enclosing !== node && node.contains(enclosing)) {
        changed.add(enclosing)
      }
      for (const tabView of element.querySelectorAll(".yui-navset")) {
        if (node.contains(tabView)) changed.add(tabView)
      }
    }
    for (const record of records) {
      if (record.removedNodes.length > 0 && record.target instanceof Element) {
        collect(record.target)
      }
      for (const added of record.addedNodes) {
        if (added instanceof Element) collect(added)
      }
    }
    for (const tabView of changed) activateTabView(tabView)
  }

  const activateWhenWikidotReady = () => {
    readyTimeout = null
    if (cancelled) return
    if (document.readyState === "loading") {
      readyTimeout = window.setTimeout(activateWhenWikidotReady, 200)
      return
    }
    if (!document.body || !document.getElementById("dummy-ondomready-block")) return

    activateInitialTabviews()
    if (!observer) {
      observer = new MutationObserver(activateChangedTabviews)
      observer.observe(node, { childList: true, subtree: true })
    }
  }

  activateWhenWikidotReady()

  node.addEventListener(
    "click",
    (event) => {
      if (!(event.target instanceof Element)) return

      const link = event.target.closest<HTMLAnchorElement>(
        ".yui-navset > .yui-nav > li > a"
      )
      if (!link || !node.contains(link) || !activateTab(link)) return

      event.preventDefault()
    },
    { signal: controller.signal }
  )

  return {
    destroy() {
      cancelled = true
      if (readyTimeout !== null) window.clearTimeout(readyTimeout)
      observer?.disconnect()
      controller.abort()
    }
  }
}
