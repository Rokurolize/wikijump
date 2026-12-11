import type { FaviconDeclaration } from "$lib/site-icons"
import type { Nullable } from "$lib/types"

export interface WikijumpBrandColors {
  readonly primary: string
  readonly primaryBright: string
  readonly primaryHover: string
  readonly surface: string
  readonly surfaceSubtle: string
  readonly surfaceDark: string
  readonly surfaceDarkSubtle: string
  readonly ink: string
  readonly inkSubtle: string
  readonly inkInverse: string
  readonly border: string
  readonly borderDark: string
  readonly success: string
  readonly warning: string
  readonly danger: string
  readonly info: string
}

export interface WikijumpBrandAssets {
  readonly logoMark: string
  readonly logoWordmark: string
  readonly favicon: string
  readonly faviconType: string
}

export interface WikijumpBrandCopy {
  readonly name: string
  readonly tagline: string
  readonly poweredBy: string
  readonly logoAlt: string
}

export interface WikijumpBrandTypography {
  readonly display: string
  readonly sans: string
  readonly mono: string
}

export interface WikijumpBrandKit {
  readonly colors: WikijumpBrandColors
  readonly assets: WikijumpBrandAssets
  readonly copy: WikijumpBrandCopy
  readonly typography: WikijumpBrandTypography
}

export const WIKIJUMP_BRAND: WikijumpBrandKit = Object.freeze({
  colors: Object.freeze({
    primary: "#0068b5",
    primaryBright: "#19a9ff",
    primaryHover: "#005494",
    surface: "#f5f5f5",
    surfaceSubtle: "#e6e6e6",
    surfaceDark: "#2b2b32",
    surfaceDarkSubtle: "#373741",
    ink: "#1e1919",
    inkSubtle: "#37373c",
    inkInverse: "#ffffff",
    border: "#d7d7d7",
    borderDark: "#41414b",
    success: "#1eb441",
    warning: "#f07d00",
    danger: "#b42d0a",
    info: "#147dcd"
  }),
  assets: Object.freeze({
    logoMark: "/wikijump/brand/logo-mark.svg",
    logoWordmark: "/wikijump/brand/logo-wordmark.svg",
    favicon: "/wikijump/brand/favicon.svg",
    faviconType: "image/svg+xml"
  }),
  copy: Object.freeze({
    name: "Wikijump",
    tagline: "Collaborative wiki publishing built for enduring communities.",
    poweredBy: "Powered by Wikijump",
    logoAlt: "Wikijump"
  }),
  typography: Object.freeze({
    display: "var(--font-display)",
    sans: "var(--font-sans)",
    mono: "var(--font-mono)"
  })
})

export function resolveNativeFavicon(
  siteFavicon: Nullable<FaviconDeclaration>
): FaviconDeclaration {
  if (siteFavicon) {
    return siteFavicon
  }
  return {
    href: WIKIJUMP_BRAND.assets.favicon,
    type: WIKIJUMP_BRAND.assets.faviconType
  }
}

export function brandCssCustomProperties(): Record<string, string> {
  return {
    "--wj-brand-primary": WIKIJUMP_BRAND.colors.primary,
    "--wj-brand-primary-bright": WIKIJUMP_BRAND.colors.primaryBright,
    "--wj-brand-primary-hover": WIKIJUMP_BRAND.colors.primaryHover,
    "--wj-brand-surface": WIKIJUMP_BRAND.colors.surface,
    "--wj-brand-surface-subtle": WIKIJUMP_BRAND.colors.surfaceSubtle,
    "--wj-brand-surface-dark": WIKIJUMP_BRAND.colors.surfaceDark,
    "--wj-brand-surface-dark-subtle": WIKIJUMP_BRAND.colors.surfaceDarkSubtle,
    "--wj-brand-ink": WIKIJUMP_BRAND.colors.ink,
    "--wj-brand-ink-subtle": WIKIJUMP_BRAND.colors.inkSubtle,
    "--wj-brand-ink-inverse": WIKIJUMP_BRAND.colors.inkInverse,
    "--wj-brand-border": WIKIJUMP_BRAND.colors.border,
    "--wj-brand-border-dark": WIKIJUMP_BRAND.colors.borderDark
  }
}
