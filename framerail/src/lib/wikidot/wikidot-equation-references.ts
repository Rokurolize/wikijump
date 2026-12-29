import { createWikidotHovertip } from "./wikidot-hovertips.ts"
import type { WikidotHovertip } from "./wikidot-hovertips.ts"

function typesetEquation(reference: HTMLElement): Element | null {
  const equation = reference.ownerDocument.getElementById(
    `equation-${reference.textContent}`
  )
  const displays = equation?.querySelectorAll(".MathJax_Display") ?? []
  return displays.length === 1 ? displays[0] : null
}

/**
 * Previews an equation while the pointer is over a reference to it. As on
 * Wikidot, the preview is a copy taken on the first hover after the equation
 * was typeset.
 */
export function installWikidotEquationPreviews(document: Document): () => void {
  const hovertips = new Map<HTMLElement, WikidotHovertip>()

  const preview = (event: MouseEvent) => {
    const reference = (event.target as Element).closest<HTMLElement>("a.eref")
    if (!reference || hovertips.has(reference)) return
    const equation = typesetEquation(reference)
    if (!equation) return

    const content = [...equation.childNodes].map((node) => node.cloneNode(true))
    const hovertip = createWikidotHovertip(reference, content, { centered: true })
    hovertips.set(reference, hovertip)
    hovertip.show(event)
  }
  document.addEventListener("mouseover", preview)

  const observer = new MutationObserver(() => {
    for (const [reference, hovertip] of hovertips) {
      if (reference.isConnected) continue
      hovertips.delete(reference)
      hovertip.remove()
    }
  })
  observer.observe(document.documentElement, { childList: true, subtree: true })

  return () => {
    observer.disconnect()
    document.removeEventListener("mouseover", preview)
    for (const hovertip of hovertips.values()) hovertip.remove()
  }
}
