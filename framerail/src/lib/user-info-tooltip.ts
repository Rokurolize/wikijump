export interface UserWidgetTarget {
  slug: string
  displayName: string
  profileHref: string
  avatarSrc: string | null
}

export interface UserTooltipLink {
  kind: "profile" | "message" | "contacts" | "block"
  label: string
  href: string
}

export interface FloatingPosition {
  left: number
  top: number
}

const USER_INFO_PATH_PATTERN = /^\/user:info\/([^/?#]+)/i
const NATIVE_USER_PATH_PATTERN = /^\/-\/user\/([^/?#]+)/i

export function extractUserSlugFromHref(href: string | null | undefined): string | null {
  if (!href) return null
  let pathname = href.trim()
  if (!pathname) return null

  try {
    if (/^https?:\/\//i.test(pathname)) {
      pathname = new URL(pathname).pathname
    } else if (pathname.startsWith("/")) {
      pathname = new URL(pathname, "https://wikijump.invalid").pathname
    } else {
      return null
    }
  } catch {
    return null
  }

  const match =
    USER_INFO_PATH_PATTERN.exec(pathname) ?? NATIVE_USER_PATH_PATTERN.exec(pathname)
  if (!match?.[1]) return null

  try {
    const decoded = decodeURIComponent(match[1]).trim()
    return decoded.length > 0 ? decoded : null
  } catch {
    return match[1].trim() || null
  }
}

export function extractUserWidgetTarget(
  element: Element | null
): UserWidgetTarget | null {
  if (!element) return null
  const widget = element.closest(".printuser")
  if (!widget || widget.classList.contains("deleted")) return null

  const links = [...widget.querySelectorAll("a[href]")]
  const textLink =
    links.find((link) => (link.textContent?.trim().length ?? 0) > 0) ?? links[0] ?? null
  const rawHref = textLink?.getAttribute("href") ?? null
  const slug =
    widget.getAttribute("data-user-slug")?.trim() || extractUserSlugFromHref(rawHref)
  if (!slug) return null

  const displayName = textLink?.textContent?.trim() || widget.textContent?.trim() || slug
  const avatarImg = widget.querySelector("img[src]")
  const avatarSrc = avatarImg?.getAttribute("src")?.trim() || null
  const profileHref = `/-/user/${encodeURIComponent(slug)}`

  return {
    slug,
    displayName,
    profileHref,
    avatarSrc
  }
}

export function buildUserTooltipLinks(target: UserWidgetTarget): UserTooltipLink[] {
  const encoded = encodeURIComponent(target.slug)
  return [
    {
      kind: "profile",
      label: "Profile",
      href: target.profileHref
    },
    {
      kind: "message",
      label: "Private message",
      href: `/-/messages/compose?to=${encoded}`
    },
    {
      kind: "contacts",
      label: "Contacts",
      href: "/-/contacts"
    },
    {
      kind: "block",
      label: "Block / manage",
      href: "/-/messages#site-blocks"
    }
  ]
}

const CARD_GAP_PX = 8
const VIEWPORT_MARGIN_PX = 12

export function positionFloatingCard(
  anchor: { left: number; top: number; bottom: number; width: number },
  card: { width: number; height: number },
  viewport: { width: number; height: number; scrollX: number; scrollY: number }
): FloatingPosition {
  const preferredTop = anchor.bottom + CARD_GAP_PX
  const fitsBelow = preferredTop + card.height <= viewport.height - VIEWPORT_MARGIN_PX
  const fitsAbove = anchor.top - CARD_GAP_PX - card.height >= VIEWPORT_MARGIN_PX
  const clientTop =
    fitsBelow || !fitsAbove
      ? Math.max(VIEWPORT_MARGIN_PX, preferredTop)
      : Math.max(VIEWPORT_MARGIN_PX, anchor.top - CARD_GAP_PX - card.height)

  const centeredLeft = anchor.left + anchor.width / 2 - card.width / 2
  const maxLeft = Math.max(
    VIEWPORT_MARGIN_PX,
    viewport.width - card.width - VIEWPORT_MARGIN_PX
  )
  const clientLeft = Math.min(Math.max(VIEWPORT_MARGIN_PX, centeredLeft), maxLeft)

  return {
    left: Math.round(clientLeft + viewport.scrollX),
    top: Math.round(clientTop + viewport.scrollY)
  }
}

export interface InstallUserInfoTooltipsOptions {
  showDelayMs?: number
  hideDelayMs?: number
}

export function installUserInfoTooltips(
  root: Document | HTMLElement = document,
  options: InstallUserInfoTooltipsOptions = {}
): () => void {
  const doc = root instanceof Document ? root : root.ownerDocument
  const win = doc?.defaultView
  const body = doc?.body
  if (!doc || !win || !body) return () => {}

  const showDelayMs = options.showDelayMs ?? 220
  const hideDelayMs = options.hideDelayMs ?? 180

  let card: HTMLDivElement | null = null
  let activeWidget: Element | null = null
  let showTimer: ReturnType<typeof setTimeout> | undefined
  let hideTimer: ReturnType<typeof setTimeout> | undefined

  const clearTimers = () => {
    if (showTimer !== undefined) {
      clearTimeout(showTimer)
      showTimer = undefined
    }
    if (hideTimer !== undefined) {
      clearTimeout(hideTimer)
      hideTimer = undefined
    }
  }

  const hideCard = () => {
    clearTimers()
    activeWidget = null
    if (card) {
      card.hidden = true
      card.replaceChildren()
    }
  }

  const ensureCard = (): HTMLDivElement => {
    if (card?.isConnected) return card
    card = doc.createElement("div")
    card.className = "wj-user-tooltip"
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
    card.addEventListener("focusin", () => {
      if (hideTimer !== undefined) {
        clearTimeout(hideTimer)
        hideTimer = undefined
      }
    })
    card.addEventListener("focusout", (event) => {
      const related = (event as FocusEvent).relatedTarget
      if (related instanceof Node && card?.contains(related)) return
      if (related instanceof Node && activeWidget?.contains(related)) return
      scheduleHide()
    })
    body.appendChild(card)
    return card
  }

  const renderCard = (widget: Element, target: UserWidgetTarget) => {
    const element = ensureCard()
    element.replaceChildren()

    const header = doc.createElement("div")
    header.className = "wj-user-tooltip-header"

    if (target.avatarSrc) {
      const img = doc.createElement("img")
      img.className = "wj-user-tooltip-avatar"
      img.src = target.avatarSrc
      img.alt = ""
      img.width = 32
      img.height = 32
      header.appendChild(img)
    }

    const identity = doc.createElement("div")
    identity.className = "wj-user-tooltip-identity"
    const nameEl = doc.createElement("strong")
    nameEl.className = "wj-user-tooltip-name"
    nameEl.textContent = target.displayName
    const slugEl = doc.createElement("span")
    slugEl.className = "wj-user-tooltip-slug"
    slugEl.textContent = `@${target.slug}`
    identity.append(nameEl, slugEl)
    header.appendChild(identity)

    const nav = doc.createElement("div")
    nav.className = "wj-user-tooltip-actions"
    for (const link of buildUserTooltipLinks(target)) {
      const anchor = doc.createElement("a")
      anchor.className = `wj-user-tooltip-link wj-user-tooltip-link-${link.kind}`
      anchor.href = link.href
      anchor.textContent = link.label
      nav.appendChild(anchor)
    }

    element.append(header, nav)
    element.hidden = false

    const anchorRect = widget.getBoundingClientRect()
    const cardRect = element.getBoundingClientRect()
    const pos = positionFloatingCard(
      anchorRect,
      { width: cardRect.width || 240, height: cardRect.height || 110 },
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

  const scheduleShow = (widget: Element, immediate = false) => {
    const target = extractUserWidgetTarget(widget)
    if (!target) return
    if (hideTimer !== undefined) {
      clearTimeout(hideTimer)
      hideTimer = undefined
    }
    if (activeWidget === widget && card && !card.hidden) return
    if (showTimer !== undefined) {
      clearTimeout(showTimer)
      showTimer = undefined
    }
    activeWidget = widget
    if (immediate) {
      renderCard(widget, target)
      return
    }
    showTimer = setTimeout(() => {
      showTimer = undefined
      if (activeWidget !== widget || !widget.isConnected) return
      renderCard(widget, target)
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

  const onPointerOver = (event: Event) => {
    const pointer = event as PointerEvent
    if (pointer.pointerType && pointer.pointerType !== "mouse") return
    if (!(event.target instanceof Element)) return
    const widget = event.target.closest(".printuser")
    if (!widget) return
    scheduleShow(widget, false)
  }

  const onPointerOut = (event: Event) => {
    if (!activeWidget || !(event.target instanceof Element)) return
    const widget = event.target.closest(".printuser")
    if (widget !== activeWidget) return
    const related = (event as PointerEvent).relatedTarget
    if (
      related instanceof Node &&
      (widget.contains(related) || card?.contains(related))
    ) {
      return
    }
    scheduleHide()
  }

  const onFocusIn = (event: Event) => {
    if (!(event.target instanceof Element)) return
    const widget = event.target.closest(".printuser")
    if (!widget) return
    scheduleShow(widget, true)
  }

  const onFocusOut = (event: Event) => {
    if (!activeWidget || !(event.target instanceof Element)) return
    const related = (event as FocusEvent).relatedTarget
    if (
      related instanceof Node &&
      (activeWidget.contains(related) || card?.contains(related))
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
