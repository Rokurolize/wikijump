const MATH_BLOCK_SELECTOR = ".wj-math, .math-equation, .math-inline"
const MATH_SOURCE_SELECTOR = '.wj-math-source, script[type^="math/tex"]'

function containingMathBlock(node: Node | null): Element | null {
  const element = node instanceof Element ? node : (node?.parentElement ?? null)
  return element?.closest(MATH_BLOCK_SELECTOR) ?? null
}

function boundaryMathBlock(
  container: Node,
  offset: number,
  atEnd: boolean
): Element | null {
  if (container.nodeType === Node.ELEMENT_NODE) {
    const index = atEnd ? offset - 1 : offset
    const child = container.childNodes[index]
    if (child) return containingMathBlock(child)
  }
  return containingMathBlock(container)
}

function mathSourceForRange(range: Range): string | null {
  if (range.collapsed) return null

  const startBlock = boundaryMathBlock(range.startContainer, range.startOffset, false)
  if (!startBlock) return null
  const endBlock = boundaryMathBlock(range.endContainer, range.endOffset, true)
  if (endBlock !== startBlock) return null

  const sources = [...startBlock.querySelectorAll(MATH_SOURCE_SELECTOR)]
  if (sources.length === 0) return null
  return sources.map((source) => source.textContent ?? "").join(" ")
}

export function installWikidotMathCopy(doc: Document): () => void {
  const handleCopy = (event: ClipboardEvent) => {
    const selection = doc.getSelection()
    if (!selection) return
    if (selection.rangeCount !== 1) return

    const source = mathSourceForRange(selection.getRangeAt(0))
    const clipboard = event.clipboardData
    if (source === null || !clipboard) return

    clipboard.setData("text/plain", source)
    event.preventDefault()
  }

  doc.addEventListener("copy", handleCopy)
  return () => doc.removeEventListener("copy", handleCopy)
}
