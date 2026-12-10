/** RTL test locale utilities for Sheaf / WikitextEditor verification. */

/** Canonical BCP-47 private-use RTL test locale tag. */
export const RTL_TEST_LOCALE_TAG = "ar-x-rtl"

const RTL_PRIMARY_SUBTAGS = new Set([
  "ar",
  "arc",
  "dv",
  "fa",
  "ha",
  "he",
  "khw",
  "ks",
  "ku",
  "ps",
  "sd",
  "ug",
  "ur",
  "yi"
])

/**
 * Determines whether a BCP-47 locale tag uses right-to-left script
 * direction.
 *
 * @param locale - BCP-47 locale identifier (for example `ar-x-rtl`, `he`,
 *   or `en-US`)
 * @returns `true` when the locale should render right-to-left
 */
export function isRtlLocale(locale: string): boolean {
  const normalized = locale.trim().toLowerCase().replaceAll("_", "-")
  if (!normalized) return false
  if (normalized.includes("-x-rtl") || normalized.endsWith("-rtl")) return true
  if (normalized.includes("-arab") || normalized.includes("-hebr")) return true
  const primary = normalized.split("-")[0] ?? ""
  return RTL_PRIMARY_SUBTAGS.has(primary)
}

/**
 * Resolves HTML `dir` attribute value for a locale identifier.
 *
 * @param locale - BCP-47 locale identifier
 * @returns `"rtl"` or `"ltr"`
 */
export function resolveTextDirection(locale: string): "rtl" | "ltr" {
  return isRtlLocale(locale) ? "rtl" : "ltr"
}

/**
 * Wraps text in Unicode Right-to-Left Isolate markers for deterministic
 * RTL testing.
 *
 * @param text - Source UI string to pseudo-localize
 * @returns RTL-isolated string suitable for visual layout verification
 */
export function pseudoLocalizeRtl(text: string): string {
  return `\u2067${text}\u2069`
}
