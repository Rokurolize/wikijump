export interface DefaultAvatarPalette {
  background: string
  foreground: string
}

export const DEFAULT_AVATAR_PALETTES: readonly DefaultAvatarPalette[] = [
  { background: "#dbeafe", foreground: "#1d4ed8" },
  { background: "#dcfce7", foreground: "#15803d" },
  { background: "#fef3c7", foreground: "#b45309" },
  { background: "#fce7f3", foreground: "#be185d" },
  { background: "#ede9fe", foreground: "#6d28d9" },
  { background: "#cffafe", foreground: "#0e7490" },
  { background: "#ffedd5", foreground: "#c2410c" },
  { background: "#e2e8f0", foreground: "#334155" }
] as const

export function defaultAvatarPalette(seed: string): DefaultAvatarPalette {
  let hash = 2166136261n
  const normalized = seed.trim().toLowerCase()
  for (let i = 0; i < normalized.length; i++) {
    hash ^= BigInt(normalized.charCodeAt(i))
    hash = (hash * 16777619n) & 0xffffffffn
  }
  return DEFAULT_AVATAR_PALETTES[Number(hash) % DEFAULT_AVATAR_PALETTES.length]
}

export function renderDefaultAvatarSvg(seed: string, size = 48): string {
  const palette = defaultAvatarPalette(seed)
  const clamped = Math.max(16, Math.min(512, Math.round(size)))
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${clamped}" height="${clamped}" viewBox="0 0 64 64" role="img" aria-label="Default user avatar"><rect width="64" height="64" rx="8" fill="${palette.background}"/><circle cx="32" cy="24" r="11" fill="${palette.foreground}"/><path d="M14 54c0-10 8-16 18-16s18 6 18 16v2H14v-2z" fill="${palette.foreground}"/></svg>`
}

export function defaultAvatarDataUri(seed: string, size = 48): string {
  const svg = renderDefaultAvatarSvg(seed, size)
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`
}
