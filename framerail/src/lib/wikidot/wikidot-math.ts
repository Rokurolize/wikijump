import { MATHJAX_SCRIPT_PATH } from "./mathjax-assets.ts"
import { createWikidotHovertip } from "./wikidot-hovertips.ts"

const MATH_SELECTOR = ".math-equation, .math-inline"
const MATH_HELP_URL = "https://www.wikidot.com/doc:math"
const MATH_ERROR_TEXT =
  "The equation has not been processed correctly. Click to learn more."

interface MathJaxHub {
  Queue(...callbacks: unknown[]): void
}

type MathJaxWindow = Window & { MathJax?: unknown }

/** The configuration live Wikidot passes to `MathJax.Hub.Config`. */
export const WIKIDOT_MATHJAX_CONFIG = {
  showProcessingMessages: false,
  jax: ["input/TeX", "output/HTML-CSS"],
  extensions: ["tex2jax.js", "MathMenu.js", "MathZoom.js", "Safe.js"],
  TeX: {
    extensions: [
      "AMSmath.js",
      "AMSsymbols.js",
      "noUndefined.js",
      "boldsymbol.js",
      "mathchoice.js",
      "unicode.js"
    ]
  },
  tex2jax: {
    inlineMath: [
      ["$", "$"],
      ["\\(", "\\)"]
    ],
    skipTags: ["body"],
    processEnvironments: true
  },
  "HTML-CSS": {
    styles: { ".MathJax_Display": { margin: "0.5em 0" } }
  }
}

const loadingHubs = new WeakMap<Document, Promise<MathJaxHub>>()

function loadMathJax(document: Document): Promise<MathJaxHub> {
  const existing = loadingHubs.get(document)
  if (existing) return existing

  const loading = new Promise<MathJaxHub>((resolve, reject) => {
    const window = document.defaultView as MathJaxWindow
    // MathJax reads a pre-set global as its configuration. Wikidot's way, code
    // inside the script element, is evaluated and so blocked by the CSP.
    window.MathJax = WIKIDOT_MATHJAX_CONFIG
    const script = document.createElement("script")
    script.src = MATHJAX_SCRIPT_PATH
    script.addEventListener("load", () =>
      resolve((window.MathJax as { Hub: MathJaxHub }).Hub)
    )
    script.addEventListener("error", () => {
      script.remove()
      loadingHubs.delete(document)
      reject(new Error("MathJax failed to load"))
    })
    document.head.append(script)
  })
  loadingHubs.set(document, loading)
  return loading
}

function reveal(element: HTMLElement) {
  if (getComputedStyle(element).display !== "none") return
  element.style.display = element.tagName === "SPAN" ? "inline" : "block"
}

/**
 * Adds Wikidot's "?" help link to math that MathJax rejected. An undefined
 * command only turns red: Wikidot's test for that case never matches it.
 */
function linkMathError(element: HTMLElement): (() => void) | undefined {
  const isRejected = [".merror", ".MathJax_Error"].some(
    (selector) => element.querySelectorAll(selector).length === 1
  )
  if (!isRejected) return

  const link = element.ownerDocument.createElement("a")
  link.href = MATH_HELP_URL
  link.target = "_blank"
  link.textContent = "?"
  if (element.classList.contains("math-equation")) {
    link.className = "math-equation-error"
    element.querySelector(".MathJax_Display, .MathJax_Error")?.append(link)
  } else {
    link.className = "inline-math-error"
    element.after(link)
  }
  const hovertip = createWikidotHovertip(link, [MATH_ERROR_TEXT], { centered: false })
  return () => {
    hovertip.remove()
    link.remove()
  }
}

/**
 * Typesets Wikidot math, including math inserted later, loading MathJax
 * only once the document contains some.
 */
export function installWikidotMath(document: Document): () => void {
  const seen = new WeakSet<HTMLElement>()
  const errorLinks = new Map<HTMLElement, () => void>()
  let disposed = false

  const linkError = (element: HTMLElement) => {
    if (disposed || !element.isConnected) return
    const unlink = linkMathError(element)
    if (unlink) errorLinks.set(element, unlink)
  }

  const typeset = async (element: HTMLElement) => {
    try {
      const hub = await loadMathJax(document)
      if (disposed || !element.isConnected) return
      hub.Queue(["Typeset", hub, element], [reveal, element], [linkError, element])
    } catch {
      // Without MathJax the reader still gets the TeX source.
      reveal(element)
    }
  }

  const sweep = () => {
    for (const [element, unlink] of errorLinks) {
      if (element.isConnected) continue
      errorLinks.delete(element)
      unlink()
    }
    for (const element of document.querySelectorAll<HTMLElement>(MATH_SELECTOR)) {
      if (seen.has(element)) continue
      seen.add(element)
      void typeset(element)
    }
  }

  sweep()
  const observer = new MutationObserver(sweep)
  observer.observe(document.documentElement, { childList: true, subtree: true })
  return () => {
    disposed = true
    observer.disconnect()
    for (const unlink of errorLinks.values()) unlink()
  }
}
