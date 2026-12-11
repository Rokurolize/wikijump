export interface DynamicFontDescriptor {
  family: string
  srcUrl: string
  weight?: string
  style?: "normal" | "italic" | "oblique"
  display?: "auto" | "block" | "swap" | "fallback" | "optional"
  unicodeRange?: string
}

export const DEFAULT_ALLOWED_FONT_HOSTS: ReadonlySet<string> = new Set([
  "fonts.gstatic.com",
  "use.typekit.net",
  "cdn.jsdelivr.net"
])

export function isAllowedDynamicFontSource(
  srcUrl: string,
  allowedHosts: ReadonlySet<string> = DEFAULT_ALLOWED_FONT_HOSTS
): boolean {
  const trimmed = srcUrl.trim()
  if (!trimmed || /[\s'"();{}<>]/.test(trimmed)) return false
  if (trimmed.startsWith("/local--files/")) return true
  try {
    const parsed = new URL(trimmed)
    return parsed.protocol === "https:" && allowedHosts.has(parsed.hostname.toLowerCase())
  } catch {
    return false
  }
}

export function isValidFontFamilyName(family: string): boolean {
  return /^[A-Za-z0-9 _-]{1,80}$/.test(family)
}

export interface FontFaceTarget {
  add(face: FontFace): unknown
}

export async function loadDynamicFont(
  descriptor: DynamicFontDescriptor,
  options?: {
    allowedHosts?: ReadonlySet<string>
    fontSet?: FontFaceTarget
    createFontFace?: (
      family: string,
      source: string,
      descriptors?: FontFaceDescriptors
    ) => FontFace
  }
): Promise<FontFace> {
  if (!isValidFontFamilyName(descriptor.family)) {
    throw new Error(`Invalid dynamic font family: ${descriptor.family}`)
  }
  if (!isAllowedDynamicFontSource(descriptor.srcUrl, options?.allowedHosts)) {
    throw new Error(`Disallowed dynamic font source: ${descriptor.srcUrl}`)
  }

  const factory =
    options?.createFontFace ??
    ((family, source, descriptors) => new FontFace(family, source, descriptors))

  const face = factory(descriptor.family, `url("${descriptor.srcUrl}")`, {
    weight: descriptor.weight ?? "400",
    style: descriptor.style ?? "normal",
    display: descriptor.display ?? "swap",
    unicodeRange: descriptor.unicodeRange
  })
  const loaded = await face.load()
  const target =
    options?.fontSet ?? (typeof document !== "undefined" ? document.fonts : undefined)
  target?.add(loaded)
  return loaded
}
