import { createWikidotHovertip } from "./wikidot-hovertips.ts"
import type { WikidotHovertip } from "./wikidot-hovertips.ts"

interface ReferenceKind {
  selector: string
  number: (referenceId: string) => string
  definitionPrefix: string
  /** What Wikidot cuts from the definition's HTML before showing it. */
  marker: RegExp
  className: string
  partPrefix: string
  heading: (number: string) => string
  footer: string
}

const REFERENCE_KINDS: readonly ReferenceKind[] = [
  {
    selector: "a.footnoteref",
    number: (id) => id.replace(/^footnoteref-/u, ""),
    definitionPrefix: "footnote-",
    marker: /<a.*?<\/a>\. /u,
    className: "footnote",
    partPrefix: "f",
    heading: (number) => `Footnote ${number}.`,
    footer: "(click to scroll to footnotes)"
  },
  {
    selector: "a.bibcite",
    number: (id) => id.replace(/bibcite-/u, "").replace(/-[0-9]+a$/u, ""),
    definitionPrefix: "bibitem-",
    marker: /^\s*[0-9]+\.\s*/u,
    className: "reference",
    partPrefix: "r",
    // Wikidot previews prefix the number with an id of their own, as in "876121-1".
    heading: (number) => `Reference ${number.replace(/^[0-9]+-/u, "")}.`,
    footer: "(click to scroll to bibliography)"
  }
]

const WIDTH_LIMIT = 0.7

/**
 * Finds the definition nearest to its reference. FTML numbers every render
 * from 1, so forum posts and an edit preview repeat each other's ids.
 */
function findDefinition(reference: Element, id: string): Element | null {
  const selector = `#${CSS.escape(id)}`
  for (let scope = reference.parentElement; scope; scope = scope.parentElement) {
    const definition = scope.querySelector(selector)
    if (definition) return definition
  }
  return null
}

function buildPreview(kind: ReferenceKind, number: string, definition: Element) {
  const document = definition.ownerDocument
  const preview = document.createElement("div")
  preview.className = kind.className
  const appendPart = (name: string) => {
    const part = document.createElement("div")
    part.className = `${kind.partPrefix}-${name}`
    preview.append(part)
    return part
  }
  appendPart("heading").textContent = kind.heading(number)
  appendPart("content").innerHTML = definition.innerHTML.replace(kind.marker, "")
  appendPart("footer").textContent = kind.footer
  return preview
}

/** Shows the footnote or bibliography entry while its number is hovered. */
export function installWikidotReferencePreviews(document: Document): () => void {
  const hovertips = new Map<HTMLElement, WikidotHovertip>()

  const attach = () => {
    for (const kind of REFERENCE_KINDS) {
      for (const reference of document.querySelectorAll<HTMLElement>(kind.selector)) {
        if (hovertips.has(reference) || reference.closest("#odialog-hovertips")) continue
        const number = kind.number(reference.id)
        const definition = findDefinition(reference, kind.definitionPrefix + number)
        // Wikidot's script throws here, so no later reference gets a preview.
        if (!definition) return
        hovertips.set(
          reference,
          createWikidotHovertip(reference, [buildPreview(kind, number, definition)], {
            centered: true,
            widthLimit: WIDTH_LIMIT
          })
        )
      }
    }
  }

  const sweep = () => {
    for (const [reference, hovertip] of hovertips) {
      if (reference.isConnected) continue
      hovertips.delete(reference)
      hovertip.remove()
    }
    attach()
  }

  sweep()
  const observer = new MutationObserver(sweep)
  observer.observe(document.documentElement, { childList: true, subtree: true })

  return () => {
    observer.disconnect()
    for (const hovertip of hovertips.values()) hovertip.remove()
  }
}
