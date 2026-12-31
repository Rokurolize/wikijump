export type { WikidotHovertipTexts } from "./wikidot-hovertip-html.ts"
export {
  buildWikidotHovertipContainersHtml,
  wikidotHovertipTexts
} from "./wikidot-hovertip-html.ts"

const POINTER_GAP = 20

export const positionWikidotHovertip = (
  pointer: { pageX: number; pageY: number; clientX: number; clientY: number },
  tip: { width: number; height: number },
  viewport: { width: number; height: number },
  centered = true
): { left: number; top: number } => {
  let top = pointer.pageY
  if (
    viewport.height - pointer.clientY < tip.height + 2 * POINTER_GAP &&
    pointer.clientY > tip.height + 1.5 * POINTER_GAP
  ) {
    top -= tip.height + 1.5 * POINTER_GAP
  }
  top += POINTER_GAP
  if (!centered) {
    let left = pointer.pageX
    if (
      viewport.width - pointer.clientX < tip.width + 2 * POINTER_GAP &&
      pointer.clientX > tip.width + 1.5 * POINTER_GAP
    ) {
      left -= tip.width + 1.5 * POINTER_GAP
    }
    return { left: left + POINTER_GAP, top }
  }
  let left = pointer.clientX - tip.width * 0.5
  if (left + tip.width > viewport.width - POINTER_GAP) {
    left = viewport.width - tip.width - POINTER_GAP
  }
  if (left < POINTER_GAP) left = POINTER_GAP
  return { left, top }
}

function hovertipContainer(document: Document): HTMLElement {
  const existing = document.getElementById("odialog-hovertips")
  if (existing) return existing

  const container = document.createElement("div")
  container.id = "odialog-hovertips"
  container.style.position = "absolute"
  container.style.zIndex = "100"
  container.style.top = "0px"
  container.style.width = "100%"
  document.body.appendChild(container)
  return container
}

interface WikidotHovertipOptions {
  centered: boolean
  /** Widest the tip may be, as a share of the viewport's width. */
  widthLimit?: number
}

/** Shows `tip` while the pointer is over `control`. */
function bindWikidotHovertip(
  control: HTMLElement,
  tip: HTMLElement,
  { centered, widthLimit }: WikidotHovertipOptions
) {
  const document = control.ownerDocument
  const container = hovertipContainer(document)
  tip.style.position = "absolute"
  tip.style.display = "none"
  tip.style.border = "1px solid black"
  if (control.tagName.toLowerCase() !== "a") control.style.cursor = "help"
  container.appendChild(tip)

  const place = (left: number, top: number) => {
    const { scrollX, scrollY } = document.defaultView as Window
    const containerBox = container.getBoundingClientRect()
    tip.style.left = `${left - (containerBox.left + scrollX)}px`
    tip.style.top = `${top - (containerBox.top + scrollY)}px`
  }
  const move = (event: MouseEvent) => {
    const size = { width: tip.offsetWidth, height: tip.offsetHeight }
    const viewport = {
      width: document.documentElement.clientWidth,
      height: document.documentElement.clientHeight
    }
    // Wikidot places the tip by its size from before this limit applied.
    if (widthLimit && size.width > widthLimit * viewport.width) {
      tip.style.width = `${widthLimit * viewport.width}px`
    }
    const { left, top } = positionWikidotHovertip(event, size, viewport, centered)
    place(left, top)
  }
  const show = (event: MouseEvent) => {
    tip.style.display = "block"
    // An auto-width tip shrinks near the right edge, so measure it at the origin.
    place(0, 0)
    move(event)
  }
  const hide = () => {
    tip.style.display = "none"
  }
  control.addEventListener("mouseover", show)
  control.addEventListener("mousemove", move)
  control.addEventListener("mouseout", hide)
  return {
    show,
    release: () => {
      control.removeEventListener("mouseover", show)
      control.removeEventListener("mousemove", move)
      control.removeEventListener("mouseout", hide)
    }
  }
}

export interface WikidotHovertip {
  show: (event: MouseEvent) => void
  remove: () => void
}

/** Gives `control` its own tip, like Wikidot's `makeTip`. */
export function createWikidotHovertip(
  control: HTMLElement,
  content: readonly (Node | string)[],
  options: WikidotHovertipOptions
): WikidotHovertip {
  const tip = control.ownerDocument.createElement("div")
  tip.className = "hovertip "
  tip.style.width = "auto"
  tip.style.backgroundColor = "white"
  const body = control.ownerDocument.createElement("div")
  body.className = "content"
  body.append(...content)
  tip.append(body)
  const { show, release } = bindWikidotHovertip(control, tip, options)
  return {
    show,
    remove: () => {
      release()
      tip.remove()
    }
  }
}

export const installWikidotHovertips = (document: Document): (() => void) => {
  const window = document.defaultView
  const body = document.body
  if (!window || !body) return () => {}

  const container = hovertipContainer(document)
  const releases: (() => void)[] = []
  let pending = [...body.getElementsByTagName("div")].filter(
    (element) => element.id.endsWith("-hovertip") && element.parentElement !== container
  )

  const attach = (tip: HTMLElement) => {
    const control = document.getElementById(tip.id.replace(/-hovertip$/u, ""))
    if (!control || control === tip) return false

    if (!/hovertip/u.test(tip.className)) tip.className = `hovertip ${tip.className}`
    const hasContent = [...tip.getElementsByTagName("div")].some((element) =>
      element.classList.contains("content")
    )
    if (!hasContent) tip.innerHTML = `<div class="content">${tip.innerHTML}</div>`
    releases.push(bindWikidotHovertip(control, tip, { centered: true }).release)
    return true
  }

  const attachPending = () => {
    pending = pending.filter((tip) => !attach(tip))
  }
  attachPending()

  const observer = new window.MutationObserver(() => {
    if (pending.length) attachPending()
  })
  observer.observe(body, { childList: true, subtree: true })

  return () => {
    observer.disconnect()
    for (const release of releases) release()
  }
}
