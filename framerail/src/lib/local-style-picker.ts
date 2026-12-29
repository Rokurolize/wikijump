export const LOCAL_STYLE_STORAGE_KEY = "wj:local-scssp:v1"
export const LOCAL_STYLE_ELEMENT_ID = "wj-local-scssp-style"
export const MAX_LOCAL_CUSTOM_CSS_BYTES = 128 * 1024

export type LocalStylePresetId = "default" | "dark-mode" | "high-contrast" | "compact"

export type LocalStylePreset = {
  id: LocalStylePresetId
  label: string
  description: string
  css: string
}

export type LocalStyleState = {
  preset: LocalStylePresetId
  customCss: string
  siteOverrides: Record<string, { preset?: LocalStylePresetId; customCss?: string }>
}

export const LOCAL_STYLE_PRESETS: readonly LocalStylePreset[] = Object.freeze([
  {
    id: "default",
    label: "Site Default",
    description: "Use the wiki's normal theme without local overrides.",
    css: ""
  },
  {
    id: "dark-mode",
    label: "Dark Mode",
    description:
      "Low-glare dark surfaces and light text applied locally in your browser.",
    css: [
      ":root { color-scheme: dark; }",
      "body, #container-wrap, #main-content { background-color: #14161a !important; color: #e6e8ec !important; }",
      "#side-bar, .content-panel, blockquote, .blockquote { background-color: #1d2128 !important; color: #e6e8ec !important; border-color: #343b46 !important; }",
      "a, a:visited { color: #7cb4ff !important; }"
    ].join("\n")
  },
  {
    id: "high-contrast",
    label: "High Contrast",
    description: "Maximizes foreground/background contrast and focus outlines.",
    css: [
      "body, #main-content { background-color: #000000 !important; color: #ffffff !important; }",
      "a, a:visited { color: #ffff00 !important; text-decoration: underline !important; }",
      "*:focus-visible { outline: 3px solid #00ffff !important; outline-offset: 2px !important; }"
    ].join("\n")
  },
  {
    id: "compact",
    label: "Compact Reading",
    description: "Tighter line height and margins for dense reading.",
    css: "#page-content { line-height: 1.38 !important; font-size: 94% !important; }"
  }
])

const VALID_PRESET_IDS = new Set<string>(LOCAL_STYLE_PRESETS.map((preset) => preset.id))

export const DEFAULT_LOCAL_STYLE_STATE: LocalStyleState = Object.freeze({
  preset: "default",
  customCss: "",
  siteOverrides: {}
})

export function sanitizeLocalCss(raw: string): string {
  const truncated =
    raw.length > MAX_LOCAL_CUSTOM_CSS_BYTES
      ? raw.slice(0, MAX_LOCAL_CUSTOM_CSS_BYTES)
      : raw
  return truncated.replace(/<\/style/giu, "")
}

export function normalizeLocalStyleState(input: unknown): LocalStyleState {
  if (!input || typeof input !== "object") {
    return { preset: "default", customCss: "", siteOverrides: {} }
  }
  const record = input as Record<string, unknown>
  const preset: LocalStylePresetId =
    typeof record.preset === "string" && VALID_PRESET_IDS.has(record.preset)
      ? (record.preset as LocalStylePresetId)
      : "default"
  const customCss =
    typeof record.customCss === "string" ? sanitizeLocalCss(record.customCss) : ""
  const siteOverrides: Record<
    string,
    { preset?: LocalStylePresetId; customCss?: string }
  > = {}

  if (record.siteOverrides && typeof record.siteOverrides === "object") {
    for (const [slug, override] of Object.entries(
      record.siteOverrides as Record<string, unknown>
    )) {
      if (slug === "__proto__" || slug === "constructor" || slug === "prototype") {
        continue
      }
      if (!override || typeof override !== "object") continue
      const entry = override as Record<string, unknown>
      const clean: { preset?: LocalStylePresetId; customCss?: string } = {}
      if (typeof entry.preset === "string" && VALID_PRESET_IDS.has(entry.preset)) {
        clean.preset = entry.preset as LocalStylePresetId
      }
      if (typeof entry.customCss === "string") {
        clean.customCss = sanitizeLocalCss(entry.customCss)
      }
      if (clean.preset !== undefined || clean.customCss !== undefined) {
        siteOverrides[slug] = clean
      }
    }
  }

  return { preset, customCss, siteOverrides }
}

export function loadLocalStyleState(
  storage?: Pick<Storage, "getItem"> | null
): LocalStyleState {
  if (!storage) return normalizeLocalStyleState(null)
  try {
    const raw = storage.getItem(LOCAL_STYLE_STORAGE_KEY)
    if (!raw) return normalizeLocalStyleState(null)
    return normalizeLocalStyleState(JSON.parse(raw))
  } catch {
    return normalizeLocalStyleState(null)
  }
}

export function saveLocalStyleState(
  state: LocalStyleState,
  storage?: Pick<Storage, "setItem"> | null
): LocalStyleState {
  const normalized = normalizeLocalStyleState(state)
  if (storage) {
    storage.setItem(LOCAL_STYLE_STORAGE_KEY, JSON.stringify(normalized))
  }
  return normalized
}

export function resetLocalStyleState(
  storage?: Pick<Storage, "removeItem"> | null
): LocalStyleState {
  if (storage) {
    storage.removeItem(LOCAL_STYLE_STORAGE_KEY)
  }
  return normalizeLocalStyleState(null)
}

export function resolveEffectiveLocalStyle(
  state: LocalStyleState,
  siteSlug?: string | null
): { preset: LocalStylePresetId; css: string } {
  const override = siteSlug ? state.siteOverrides[siteSlug] : undefined
  const presetId = override?.preset ?? state.preset
  const preset =
    LOCAL_STYLE_PRESETS.find((candidate) => candidate.id === presetId) ??
    LOCAL_STYLE_PRESETS[0]
  const custom = sanitizeLocalCss(override?.customCss ?? state.customCss).trim()
  const parts = [preset.css.trim(), custom].filter((part) => part.length > 0)
  return {
    preset: preset.id,
    css: parts.join("\n")
  }
}

export function applyLocalStyleToDocument(
  doc: Document | null | undefined,
  state: LocalStyleState,
  siteSlug?: string | null
): string {
  const resolved = resolveEffectiveLocalStyle(state, siteSlug)
  if (!doc?.head || !doc.documentElement) return resolved.css

  const existing = doc.getElementById(LOCAL_STYLE_ELEMENT_ID)
  if (!resolved.css) {
    existing?.remove()
    doc.documentElement.removeAttribute("data-wj-local-theme")
    return ""
  }

  const styleEl = existing ?? doc.createElement("style")
  styleEl.id = LOCAL_STYLE_ELEMENT_ID
  styleEl.textContent = resolved.css
  if (!existing) {
    doc.head.appendChild(styleEl)
  }
  doc.documentElement.setAttribute("data-wj-local-theme", resolved.preset)
  return resolved.css
}
