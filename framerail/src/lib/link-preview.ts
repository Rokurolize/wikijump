import {
  extractPreviewSlugFromHref,
  isLinkPreviewEligible,
  type PagePreviewSummary
} from "./page-preview"
import { positionFloatingCard } from "./user-info-tooltip"

export interface InstallLinkPreviewsOptions {
  showDelayMs?: number
  hideDelayMs?: number
  maxCacheEntries?: number
  endpoint?: string
  fetchImpl?: typeof fetch
}

export function installLinkPreviews(
  root: Document | HTMLElement = document,
  options: InstallLinkPreviewsOptions = {}
): () => void {
  const doc = root instanceof Document ? root : root.ownerDocument
  const win = doc?.defaultView
  const body = doc?.body
  if (!doc || !win || !body) return () => {}

  const showDelayMs = options.showDelayMs ?? 300
  const hideDelayMs = options.hideDelayMs ?? 150
  const maxCacheEntries = options.maxCacheEntries ?? 50
  const endpoint = options.endpoint ?? "/-/page-preview"
  const fetchImpl = options.fetchImpl ?? win.fetch.bind(win)

  const cache = new Map<string, PagePreviewSummary | null>()
  let card: HTMLDivElement | null = null
  let activeAnchor: HTMLAnchorElement | null = null
  let showTimer: ReturnType<typeof setTimeout> | undefined
  let hideTimer: ReturnType<typeof setTimeout> | undefined
  let controller: AbortController | null = null

  const remember = (slug: string, summary: PagePreviewSummary | null) => {
    if (cache.size >= maxCacheEntries) {
      const oldestKey = cache.keys().next().value
      if (oldestKey !== undefined) cache.delete(oldestKey)
    }
    cache.set(slug, summary)
  }

  const clearPending = () => {
    if (showTimer !== undefined) {
      clearTimeout(showTimer)
      showTimer = undefined
    }
    if (hideTimer !== undefined) {
      clearTimeout(hideTimer)
      hideTimer = undefined
    }
    if (controller) {
      controller.abort()
      controller = null
    }
  }

  const hideCard = () => {
    clearPending()
    activeAnchor = null
    if (card) {
      card.hidden = true
      card.replaceChildren()
    }
  }

  const ensureCard = (): HTMLDivElement => {
    if (card?.isConnected) return card
    card = doc.createElement("div")
    card.className = "wj-link-preview"
    card.setAttribute("role", "tooltip")
    card.hidden = true
    card.addEventListener("pointerenter", () => {
      if (hideTimer !== undefined) {
        clearTimeout(hideTimer)
        hideTimer = undefined
      }
    })
    card.addEventListener("pointerleave", () => {
      scheduleHide()
    })
    body.appendChild(card)
    return card
  }

  const renderCard = (anchor: HTMLAnchorElement, summary: PagePreviewSummary) => {
    const element = ensureCard()
    element.replaceChildren()

    if (summary.thumbnail) {
      const media = doc.createElement("div")
      media.className = "wj-link-preview-media"
      const img = doc.createElement("img")
      img.src = summary.thumbnail.src
      img.alt = summary.thumbnail.alt
      img.loading = "lazy"
      media.appendChild(img)
      element.appendChild(media)
    }

    const bodyEl = doc.createElement("div")
    bodyEl.className = "wj-link-preview-body"
    const titleEl = doc.createElement("strong")
    titleEl.className = "wj-link-preview-title"
    titleEl.textContent = summary.title
    bodyEl.appendChild(titleEl)

    if (summary.excerpt) {
      const excerptEl = doc.createElement("p")
      excerptEl.className = "wj-link-preview-excerpt"
      excerptEl.textContent = summary.excerpt
      bodyEl.appendChild(excerptEl)
    }
    element.appendChild(bodyEl)
    element.hidden = false

    const anchorRect = anchor.getBoundingClientRect()
    const cardRect = element.getBoundingClientRect()
    const pos = positionFloatingCard(
      anchorRect,
      { width: cardRect.width || 300, height: cardRect.height || 140 },
      {
        width: win.innerWidth,
        height: win.innerHeight,
        scrollX: win.scrollX,
        scrollY: win.scrollY
      }
    )
    element.style.left = `${pos.left}px`
    element.style.top = `${pos.top}px`
  }

  const fetchAndRender = async (anchor: HTMLAnchorElement, slug: string) => {
    if (cache.has(slug)) {
      const cached = cache.get(slug)
      if (cached && activeAnchor === anchor && anchor.isConnected) {
        renderCard(anchor, cached)
      }
      return
    }

    controller?.abort()
    const nextController = new AbortController()
    controller = nextController

    try {
      const response = await fetchImpl(`${endpoint}?slug=${encodeURIComponent(slug)}`, {
        headers: { Accept: "application/json" },
        signal: nextController.signal
      })
      if (!response.ok) {
        remember(slug, null)
        return
      }
      const summary = (await response.json()) as PagePreviewSummary
      if (!summary || typeof summary.title !== "string") {
        remember(slug, null)
        return
      }
      remember(slug, summary)
      if (activeAnchor === anchor && anchor.isConnected) {
        renderCard(anchor, summary)
      }
    } catch {
      // Best-effort preview; ignore aborted or transient network failures.
    }
  }

  const scheduleShow = (anchor: HTMLAnchorElement) => {
    if (!isLinkPreviewEligible(anchor, win.location.origin)) return
    const slug = extractPreviewSlugFromHref(
      anchor.getAttribute("href"),
      win.location.origin
    )
    if (!slug) return

    if (hideTimer !== undefined) {
      clearTimeout(hideTimer)
      hideTimer = undefined
    }
    if (activeAnchor === anchor && card && !card.hidden) return
    if (showTimer !== undefined) clearTimeout(showTimer)

    activeAnchor = anchor
    showTimer = setTimeout(() => {
      showTimer = undefined
      if (activeAnchor !== anchor || !anchor.isConnected) return
      void fetchAndRender(anchor, slug)
    }, showDelayMs)
  }

  const scheduleHide = () => {
    if (showTimer !== undefined) {
      clearTimeout(showTimer)
      showTimer = undefined
    }
    if (hideTimer !== undefined) clearTimeout(hideTimer)
    hideTimer = setTimeout(() => {
      hideCard()
    }, hideDelayMs)
  }

  const findAnchor = (target: EventTarget | null): HTMLAnchorElement | null => {
    if (!(target instanceof Element)) return null
    const anchor = target.closest("a[href]")
    return anchor instanceof HTMLAnchorElement ? anchor : null
  }

  const onPointerOver = (event: Event) => {
    const pointer = event as PointerEvent
    if (pointer.pointerType && pointer.pointerType !== "mouse") return
    const anchor = findAnchor(event.target)
    if (!anchor) return
    scheduleShow(anchor)
  }

  const onPointerOut = (event: Event) => {
    if (!activeAnchor) return
    const anchor = findAnchor(event.target)
    if (anchor !== activeAnchor) return
    const related = (event as PointerEvent).relatedTarget
    if (
      related instanceof Node &&
      (anchor.contains(related) || card?.contains(related))
    ) {
      return
    }
    scheduleHide()
  }

  const onFocusIn = (event: Event) => {
    const anchor = findAnchor(event.target)
    if (!anchor) return
    scheduleShow(anchor)
  }

  const onFocusOut = (event: Event) => {
    if (!activeAnchor) return
    const related = (event as FocusEvent).relatedTarget
    if (
      related instanceof Node &&
      (activeAnchor.contains(related) || card?.contains(related))
    ) {
      return
    }
    scheduleHide()
  }

  const onKeyDown = (event: Event) => {
    if ((event as KeyboardEvent).key === "Escape") {
      hideCard()
    }
  }

  root.addEventListener("pointerover", onPointerOver)
  root.addEventListener("pointerout", onPointerOut)
  root.addEventListener("focusin", onFocusIn)
  root.addEventListener("focusout", onFocusOut)
  doc.addEventListener("keydown", onKeyDown)

  return () => {
    hideCard()
    root.removeEventListener("pointerover", onPointerOver)
    root.removeEventListener("pointerout", onPointerOut)
    root.removeEventListener("focusin", onFocusIn)
    root.removeEventListener("focusout", onFocusOut)
    doc.removeEventListener("keydown", onKeyDown)
    card?.remove()
    card = null
  }
}
