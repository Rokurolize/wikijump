import { preloadData } from "$app/navigation"

import { isArticleDataPreloadAnchor } from "$lib/article-preload"

const HOVER_INTENT_DELAY_MS = 150

function findAnchor(target: EventTarget | null): HTMLAnchorElement | null {
  if (!(target instanceof Element)) return null
  const anchor = target.closest("a[href]")
  return anchor instanceof HTMLAnchorElement ? anchor : null
}

export function installArticleDataPreload(
  root: Document | HTMLElement = document
): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined
  let pendingAnchor: HTMLAnchorElement | null = null
  const preloaded = new Set<string>()

  const clearPending = () => {
    if (timer !== undefined) {
      clearTimeout(timer)
      timer = undefined
    }
    pendingAnchor = null
  }

  const schedule = (anchor: HTMLAnchorElement) => {
    if (pendingAnchor === anchor) return
    clearPending()
    pendingAnchor = anchor

    const href = anchor.href
    if (!href || preloaded.has(href)) return
    if (anchor.closest('[data-sveltekit-reload]:not([data-sveltekit-reload="off"])')) {
      return
    }
    if (!isArticleDataPreloadAnchor(anchor, window.location.origin)) return

    timer = setTimeout(() => {
      timer = undefined
      if (pendingAnchor !== anchor) return
      if (!anchor.isConnected) return
      if (!isArticleDataPreloadAnchor(anchor, window.location.origin)) return
      preloaded.add(href)
      void preloadData(href).catch(() => {
        // Preload is a best-effort hint; navigation still works without it.
        preloaded.delete(href)
      })
    }, HOVER_INTENT_DELAY_MS)
  }

  const onPointerOver = (event: Event) => {
    const pointerEvent = event as PointerEvent
    if (pointerEvent.pointerType && pointerEvent.pointerType !== "mouse") return

    const anchor = findAnchor(event.target)
    if (!anchor) {
      clearPending()
      return
    }
    schedule(anchor)
  }

  const onPointerOut = (event: Event) => {
    const pointerEvent = event as PointerEvent
    if (pointerEvent.pointerType && pointerEvent.pointerType !== "mouse") return

    const anchor = findAnchor(event.target)
    if (!anchor) return
    if (anchor !== pendingAnchor) return

    const related = pointerEvent.relatedTarget
    if (related instanceof Node && anchor.contains(related)) return
    clearPending()
  }

  const onPointerDown = (event: Event) => {
    const pointerEvent = event as PointerEvent
    if (pointerEvent.pointerType && pointerEvent.pointerType !== "mouse") {
      clearPending()
    }
  }

  root.addEventListener("pointerover", onPointerOver)
  root.addEventListener("pointerout", onPointerOut)
  root.addEventListener("pointerdown", onPointerDown)

  return () => {
    clearPending()
    root.removeEventListener("pointerover", onPointerOver)
    root.removeEventListener("pointerout", onPointerOut)
    root.removeEventListener("pointerdown", onPointerDown)
  }
}
