import { MATHJAX_SCRIPT_PATH } from "./mathjax-assets.ts"

const MATH_SELECTOR = ".math-equation, .math-inline"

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
 * Typesets Wikidot math, including math inserted later, loading MathJax
 * only once the document contains some.
 */
export function installWikidotMath(document: Document): () => void {
  const seen = new WeakSet<HTMLElement>()
  let disposed = false

  const typeset = async (element: HTMLElement) => {
    try {
      const hub = await loadMathJax(document)
      if (disposed || !element.isConnected) return
      hub.Queue(["Typeset", hub, element], [reveal, element])
    } catch {
      // Without MathJax the reader still gets the TeX source.
      reveal(element)
    }
  }

  const sweep = () => {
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
  }
}
