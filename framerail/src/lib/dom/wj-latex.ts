import { addElement } from "./custom-elements.ts"

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement === "undefined"
    ? (class {} as unknown as typeof HTMLElement)
    : HTMLElement

export type LatexDisplayMode = "inline" | "block"

export interface LatexRenderOptions {
  displayMode: boolean
  throwOnError: boolean
}

export interface LatexRenderer {
  render(tex: string, target: HTMLElement, options: LatexRenderOptions): void
}

let configuredRenderer: LatexRenderer | null = null

export function setLatexRenderer(renderer: LatexRenderer | null) {
  configuredRenderer = renderer
}

export function resolveLatexRenderer(): LatexRenderer | null {
  if (configuredRenderer) return configuredRenderer
  const globalKatex = (globalThis as { katex?: Partial<LatexRenderer> }).katex
  if (globalKatex && typeof globalKatex.render === "function") {
    return globalKatex as LatexRenderer
  }
  return null
}

export function normalizeLatexDisplay(value: string | null): LatexDisplayMode {
  if (value === null) return "inline"
  const normalized = value.trim().toLowerCase()
  return normalized === "" || normalized === "block" || normalized === "true"
    ? "block"
    : "inline"
}

export class WjLatexElement extends BaseHTMLElement {
  static tag = "wj-latex"
  static observedAttributes = ["latex", "display", "equation-id"]

  connectedCallback() {
    this.renderMath()
  }

  attributeChangedCallback() {
    if (this.isConnected) {
      this.renderMath()
    }
  }

  get displayMode(): LatexDisplayMode {
    return normalizeLatexDisplay(this.getAttribute("display"))
  }

  get latexSource(): string {
    const attr = this.getAttribute("latex")
    if (attr !== null) return attr.trim()
    const sourceNode = this.querySelector(".wj-math-source")
    if (sourceNode) return (sourceNode.textContent ?? "").trim()
    return (this.textContent ?? "").trim()
  }

  renderMath() {
    const mode = this.displayMode
    this.classList.add("wj-math")
    this.classList.toggle("wj-math-block", mode === "block")
    this.classList.toggle("wj-math-inline", mode === "inline")
    this.setAttribute("data-wj-math-display", mode)

    const source = this.latexSource
    if (source.length > 0 && !this.hasAttribute("aria-label")) {
      this.setAttribute("aria-label", source)
    }

    const equationId = this.getAttribute("equation-id")?.trim()
    if (equationId) {
      this.setAttribute("data-equation-id", equationId)
    }

    // Preserve server-rendered MathML produced by FTML when no custom client
    // renderer is explicitly configured.
    if (this.querySelector("math") && !configuredRenderer) {
      return
    }

    const renderer = resolveLatexRenderer()
    if (!renderer || source.length === 0) {
      return
    }

    let output = this.querySelector<HTMLElement>(".wj-latex-rendered")
    if (!output) {
      output = document.createElement(mode === "block" ? "div" : "span")
      output.className = "wj-latex-rendered"
      this.replaceChildren(output)
    }

    let sourceContainer = this.querySelector<HTMLElement>(".wj-math-source")
    if (!sourceContainer) {
      sourceContainer = document.createElement("span")
      sourceContainer.className = "wj-math-source"
      sourceContainer.hidden = true
      this.appendChild(sourceContainer)
    }
    sourceContainer.textContent = source

    try {
      renderer.render(source, output, {
        displayMode: mode === "block",
        throwOnError: false
      })
      this.setAttribute("data-wj-math-engine", "katex")
    } catch {
      output.textContent = source
      this.setAttribute("data-wj-math-engine", "fallback")
    }
  }
}

export function installWjLatex() {
  addElement(WjLatexElement)
}
