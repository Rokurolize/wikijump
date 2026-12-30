import Prism from "prismjs"

import { registerPrismWikitext } from "./prism-wikitext.ts"

const WIKIDOT_CODE_SELECTOR = ".code[data-wj-language], wj-code.wj-code"
const WIKIJUMP_LANGUAGE_CLASS_PREFIX = "wj-language-"
const MAX_HIGHLIGHT_CODE_UNITS = 100_000

type LanguageLoader = () => Promise<unknown>

const languageAliases: Record<string, string> = {
  "c#": "csharp",
  "c++": "cpp",
  cs: "csharp",
  dockerfile: "docker",
  dotnet: "csharp",
  html: "markup",
  js: "javascript",
  md: "markdown",
  py: "python",
  rb: "ruby",
  rss: "markup",
  sh: "bash",
  shell: "bash",
  svg: "markup",
  ts: "typescript",
  webmanifest: "json",
  wikidot: "wikitext",
  wikijump: "wikitext",
  xml: "markup",
  yml: "yaml"
}

const languageLoaders: Record<string, LanguageLoader> = {
  bash: () => import("prismjs/components/prism-bash.js"),
  c: () => import("prismjs/components/prism-c.js"),
  cpp: async () => {
    await languageLoaders.c()
    return import("prismjs/components/prism-cpp.js")
  },
  csharp: () => import("prismjs/components/prism-csharp.js"),
  diff: () => import("prismjs/components/prism-diff.js"),
  docker: () => import("prismjs/components/prism-docker.js"),
  go: () => import("prismjs/components/prism-go.js"),
  ini: () => import("prismjs/components/prism-ini.js"),
  java: () => import("prismjs/components/prism-java.js"),
  json: () => import("prismjs/components/prism-json.js"),
  jsx: () => import("prismjs/components/prism-jsx.js"),
  latex: () => import("prismjs/components/prism-latex.js"),
  less: () => import("prismjs/components/prism-less.js"),
  lua: () => import("prismjs/components/prism-lua.js"),
  markdown: () => import("prismjs/components/prism-markdown.js"),
  php: async () => {
    await import("prismjs/components/prism-markup-templating.js")
    return import("prismjs/components/prism-php.js")
  },
  powershell: () => import("prismjs/components/prism-powershell.js"),
  python: () => import("prismjs/components/prism-python.js"),
  ruby: () => import("prismjs/components/prism-ruby.js"),
  rust: () => import("prismjs/components/prism-rust.js"),
  scss: () => import("prismjs/components/prism-scss.js"),
  sql: () => import("prismjs/components/prism-sql.js"),
  toml: () => import("prismjs/components/prism-toml.js"),
  tsx: async () => {
    await Promise.all([languageLoaders.jsx(), languageLoaders.typescript()])
    return import("prismjs/components/prism-tsx.js")
  },
  typescript: () => import("prismjs/components/prism-typescript.js"),
  wikitext: async () => {
    registerPrismWikitext(Prism)
  },
  yaml: () => import("prismjs/components/prism-yaml.js")
}

interface HighlightState {
  html: string | null
  language: string
  source: string
}

const highlightStates = new WeakMap<HTMLElement, HighlightState>()
const highlightJobs = new WeakMap<HTMLElement, Promise<void>>()
const languageLoadJobs = new Map<string, Promise<boolean>>()

Prism.manual = true
Prism.hooks.add("wrap", (environment) => {
  environment.classes = environment.classes.map((className) => `wj-code-${className}`)
})

function canonicalLanguage(language: string): string {
  const normalized = language.trim().toLowerCase()
  return languageAliases[normalized] ?? normalized
}

function wikidotCodeLanguage(block: HTMLElement): string | undefined {
  const dataLanguage = block.dataset.wjLanguage?.trim()
  if (dataLanguage) return dataLanguage
  for (const className of block.classList) {
    if (className.startsWith(WIKIJUMP_LANGUAGE_CLASS_PREFIX)) {
      return className.slice(WIKIJUMP_LANGUAGE_CLASS_PREFIX.length)
    }
  }
  return undefined
}

async function loadLanguage(language: string): Promise<boolean> {
  if (Prism.languages[language]) return true
  const existingJob = languageLoadJobs.get(language)
  if (existingJob) return existingJob
  const loader = languageLoaders[language]
  if (!loader) return false

  const job = loader()
    .then(() => Boolean(Prism.languages[language]))
    .catch(() => false)
  languageLoadJobs.set(language, job)
  return job
}

export async function highlightWikidotCodeSource(
  source: string,
  requestedLanguage: string
): Promise<{ html: string; language: string } | null> {
  if (source.length > MAX_HIGHLIGHT_CODE_UNITS) return null
  const language = canonicalLanguage(requestedLanguage)
  if (["", "none", "plain", "plaintext", "raw", "text", "txt"].includes(language)) {
    return null
  }
  if (!(await loadLanguage(language))) return null
  const grammar = Prism.languages[language]
  if (!grammar || typeof grammar === "function") return null
  try {
    return { html: Prism.highlight(source, grammar, language), language }
  } catch {
    return null
  }
}

function isWikidotCodeBlock(element: Element): element is HTMLElement {
  return element.matches(WIKIDOT_CODE_SELECTOR)
}

export function replaceWikidotCodeHtml(code: HTMLElement, html: string): void {
  const parsed = new DOMParser().parseFromString(html, "text/html")
  code.replaceChildren(...Array.from(parsed.body.childNodes))
}

export function highlightWikidotCodeBlock(block: HTMLElement): Promise<void> {
  const currentJob = highlightJobs.get(block)
  if (currentJob) return currentJob

  const job = (async () => {
    for (;;) {
      const code = block.querySelector<HTMLElement>("pre > code")
      const requestedLanguage = wikidotCodeLanguage(block)
      if (!code || !requestedLanguage) return

      const source = code.textContent ?? ""
      const language = canonicalLanguage(requestedLanguage)
      const previous = highlightStates.get(block)
      if (previous?.language === language && previous.source === source) {
        if (previous.html !== null && code.innerHTML !== previous.html) {
          replaceWikidotCodeHtml(code, previous.html)
        }
        return
      }

      const highlighted = await highlightWikidotCodeSource(source, requestedLanguage)
      if (
        wikidotCodeLanguage(block) !== requestedLanguage ||
        block.querySelector("pre > code") !== code ||
        code.textContent !== source
      ) {
        continue
      }

      const html = highlighted?.html ?? null
      if (html !== null) replaceWikidotCodeHtml(code, html)
      highlightStates.set(block, { html, language, source })
      return
    }
  })().finally(() => highlightJobs.delete(block))

  highlightJobs.set(block, job)
  return job
}

export function highlightWikidotCodeBlocks(root: ParentNode): Promise<void[]> {
  const blocks = new Set<HTMLElement>()
  if (root instanceof Element && isWikidotCodeBlock(root)) blocks.add(root)
  root.querySelectorAll(WIKIDOT_CODE_SELECTOR).forEach((element) => {
    if (element instanceof HTMLElement) blocks.add(element)
  })
  return Promise.all(Array.from(blocks, (block) => highlightWikidotCodeBlock(block)))
}

const copyFeedbackTimers = new WeakMap<HTMLElement, number>()
const copyListenerStates = new WeakMap<
  Document,
  { count: number; click: (event: Event) => void; keydown: (event: Event) => void }
>()

function fallbackCopyText(text: string): void {
  const textarea = document.createElement("textarea")
  textarea.value = text
  textarea.style.position = "fixed"
  textarea.style.opacity = "0"
  document.body.append(textarea)
  textarea.select()
  const copied = document.execCommand("copy")
  textarea.remove()
  if (!copied) throw new Error("copy command failed")
}

function setCopyFeedback(button: HTMLElement, state: "copied" | "failed" | null): void {
  const previousTimer = copyFeedbackTimers.get(button)
  if (previousTimer !== undefined) window.clearTimeout(previousTimer)
  copyFeedbackTimers.delete(button)

  const status = button.querySelector<HTMLElement>(".wj-code-copy-status")
  button.classList.remove("wj-code-copy-copied", "wj-code-copy-failed")
  button.removeAttribute("data-copy-state")
  if (status) status.textContent = ""

  if (state === null) return
  button.classList.add(`wj-code-copy-${state}`)
  button.dataset.copyState = state
  if (status) status.textContent = state === "copied" ? "Copied" : "Copy failed"
  copyFeedbackTimers.set(
    button,
    window.setTimeout(() => setCopyFeedback(button, null), 2_000)
  )
}

function clearCopyFeedback(button: HTMLElement): void {
  const timer = copyFeedbackTimers.get(button)
  if (timer !== undefined) window.clearTimeout(timer)
  copyFeedbackTimers.delete(button)
  button.classList.remove("wj-code-copy-copied", "wj-code-copy-failed")
  button.removeAttribute("data-copy-state")
  const status = button.querySelector<HTMLElement>(".wj-code-copy-status")
  if (status) status.textContent = ""
}

export async function copyWikijumpCodeBlock(button: HTMLElement): Promise<boolean> {
  const block = button.closest("wj-code")
  const code = block?.querySelector<HTMLElement>("pre > code")
  if (!code) return false

  try {
    const text = code.textContent ?? ""
    if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(text)
    else fallbackCopyText(text)
    setCopyFeedback(button, "copied")
    return true
  } catch {
    setCopyFeedback(button, "failed")
    return false
  }
}

export function prepareWikijumpCodeCopies(root: ParentNode): void {
  const buttons: HTMLElement[] = []
  if (root instanceof Element && root.matches("wj-code-copy")) {
    buttons.push(root as HTMLElement)
  }
  root
    .querySelectorAll<HTMLElement>("wj-code-copy")
    .forEach((button) => buttons.push(button))

  for (const button of buttons) {
    if (!button.hasAttribute("role")) button.setAttribute("role", "button")
    if (!button.hasAttribute("tabindex")) button.setAttribute("tabindex", "0")
    if (!button.hasAttribute("aria-label") && !button.textContent?.trim()) {
      button.setAttribute("aria-label", button.getAttribute("title") ?? "Copy code")
    }
    if (!button.querySelector(".wj-code-copy-status")) {
      const status = document.createElement("span")
      status.className = "wj-code-copy-status"
      status.setAttribute("role", "status")
      button.append(status)
    }
  }
}

function handleWikijumpCopyActivation(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false
  const button = target.closest("wj-code-copy")
  if (!(button instanceof HTMLElement)) return false
  void copyWikijumpCodeBlock(button)
  return true
}

function initializeWikijumpCopyInteractions(doc: Document): {
  count: number
  click: (event: Event) => void
  keydown: (event: Event) => void
} {
  const existing = copyListenerStates.get(doc)
  if (existing) {
    existing.count += 1
    return existing
  }
  const click = (event: Event) => {
    if (handleWikijumpCopyActivation(event.target)) event.preventDefault()
  }
  const keydown = (event: Event) => {
    const keyboardEvent = event as KeyboardEvent
    if (keyboardEvent.key !== "Enter" && keyboardEvent.key !== " ") return
    if (handleWikijumpCopyActivation(keyboardEvent.target)) keyboardEvent.preventDefault()
  }
  doc.addEventListener("click", click)
  doc.addEventListener("keydown", keydown)
  const state = { count: 1, click, keydown }
  copyListenerStates.set(doc, state)
  return state
}

function releaseWikijumpCopyInteractions(
  doc: Document,
  state: { count: number; click: (event: Event) => void; keydown: (event: Event) => void }
): void {
  if (state.count > 1) {
    state.count -= 1
    return
  }
  copyListenerStates.delete(doc)
  doc.removeEventListener?.("click", state.click)
  doc.removeEventListener?.("keydown", state.keydown)
}

export function observeWikidotCodeBlocks(
  root: Document | Element = document
): () => void {
  const observationRoot = root instanceof Document ? root.documentElement : root
  if (!observationRoot) return () => {}

  const ownerDocument = observationRoot.ownerDocument ?? document
  const copyListeners = initializeWikijumpCopyInteractions(ownerDocument)
  const trackedButtons = new Set<HTMLElement>()
  const prepareCopies = (copyRoot: ParentNode) => {
    prepareWikijumpCodeCopies(copyRoot)
    if (copyRoot instanceof Element && copyRoot.matches("wj-code-copy")) {
      trackedButtons.add(copyRoot as HTMLElement)
    }
    copyRoot.querySelectorAll<HTMLElement>("wj-code-copy").forEach((button) => {
      trackedButtons.add(button)
    })
  }
  prepareCopies(observationRoot)
  let disposed = false
  const highlightInitialBlocks = () => {
    if (!disposed) void highlightWikidotCodeBlocks(root)
  }
  let domContentLoadedListener: (() => void) | undefined
  if (ownerDocument.readyState === "loading" && root instanceof Document) {
    domContentLoadedListener = () => {
      if (!disposed) highlightInitialBlocks()
    }
    ownerDocument.addEventListener("DOMContentLoaded", domContentLoadedListener, {
      once: true
    })
  } else {
    highlightInitialBlocks()
  }

  const observer = new MutationObserver((records) => {
    if (disposed) return
    const blocks = new Set<HTMLElement>()
    const copyRoots = new Set<ParentNode>()
    for (const record of records) {
      if (record.target instanceof Element) {
        const containingBlock = record.target.closest(WIKIDOT_CODE_SELECTOR)
        if (containingBlock instanceof HTMLElement) blocks.add(containingBlock)
        copyRoots.add(containingBlock ?? record.target)
      }
      record.addedNodes.forEach((node) => {
        if (!(node instanceof Element)) return
        if (isWikidotCodeBlock(node)) blocks.add(node)
        node.querySelectorAll(WIKIDOT_CODE_SELECTOR).forEach((block) => {
          if (block instanceof HTMLElement) blocks.add(block)
        })
        copyRoots.add(node)
      })
    }
    for (const copyRoot of copyRoots) prepareCopies(copyRoot)
    for (const block of blocks) void highlightWikidotCodeBlock(block)
  })
  observer.observe(observationRoot, { childList: true, subtree: true })
  return () => {
    if (disposed) return
    disposed = true
    observer.disconnect()
    if (domContentLoadedListener) {
      ownerDocument.removeEventListener?.("DOMContentLoaded", domContentLoadedListener)
    }
    releaseWikijumpCopyInteractions(ownerDocument, copyListeners)
    for (const button of trackedButtons) clearCopyFeedback(button)
  }
}
