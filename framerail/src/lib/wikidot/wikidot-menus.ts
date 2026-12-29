import type { Action } from "svelte/action"

const wrapMenuItemText = (item: Element, internallyMoved?: Set<Node>) => {
  const first = item.firstChild
  if (first?.nodeType !== Node.TEXT_NODE) return
  const link = document.createElement("a")
  internallyMoved?.add(link)
  internallyMoved?.add(first)
  item.insertBefore(link, first)
  link.append(first)
  // eslint-disable-next-line no-script-url -- fixMenuList's exact inert href.
  link.href = "javascript:;"
}

export const wrapWikidotMenuListText = (root: Element) => {
  for (const item of root.getElementsByTagName("li")) {
    wrapMenuItemText(item)
  }
}

const wrapAddedMenuListText = (
  root: Element,
  added: Node,
  internallyMoved: Set<Node>
) => {
  if (added instanceof Element) {
    if (added.tagName === "LI") wrapMenuItemText(added, internallyMoved)
    for (const item of added.getElementsByTagName("li")) {
      wrapMenuItemText(item, internallyMoved)
    }
    return
  }

  if (added.nodeType !== Node.TEXT_NODE) return
  const item = added.parentElement
  if (item?.tagName === "LI" && item !== root && root.contains(item)) {
    wrapMenuItemText(item, internallyMoved)
  }
}

const eventElement = (event: Event): Element | null => {
  if (event.target instanceof Element) return event.target
  return event.target instanceof Node ? event.target.parentElement : null
}

export const wikidotMenu: Action<Element, { list?: boolean } | undefined> = (
  root,
  options
) => {
  const list = options?.list ?? false
  const controller = new AbortController()
  const setHover = (event: Event, hovered: boolean) => {
    for (
      let item = eventElement(event);
      item && item !== root;
      item = item.parentElement
    ) {
      if (item.tagName === "LI") item.classList.toggle("sfhover", hovered)
    }
  }

  root.addEventListener("mouseover", (event) => setHover(event, true), {
    signal: controller.signal
  })
  root.addEventListener("mouseout", (event) => setHover(event, false), {
    signal: controller.signal
  })

  let observer: MutationObserver | null = null
  if (list) {
    wrapWikidotMenuListText(root)
    let internallyMoved = new Set<Node>()
    observer = new MutationObserver((records) => {
      const completed = internallyMoved
      internallyMoved = new Set()
      for (const record of records) {
        for (const added of record.addedNodes) {
          if (!completed.has(added)) wrapAddedMenuListText(root, added, internallyMoved)
        }
      }
    })
    observer.observe(root, { childList: true, subtree: true })
  }

  return {
    destroy() {
      observer?.disconnect()
      controller.abort()
    }
  }
}
