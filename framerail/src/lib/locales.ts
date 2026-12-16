import { parse } from "accept-language-parser"

export const MAX_LOCALE_PREFERENCES = 16
export const MAX_LOCALE_LENGTH = 64

export function limitLocalePreferences(
  locales: string[],
  requiredLocales: string[] = []
): string[] {
  const limited: string[] = []
  const seen = new Set<string>()
  const required = new Set(
    requiredLocales
      .map((locale) => locale?.trim())
      .filter(
        (locale): locale is string =>
          Boolean(locale) && locale.length <= MAX_LOCALE_LENGTH
      )
  )
  const remainingRequired = new Set(required)

  for (const locale of locales) {
    const value = locale?.trim()
    if (!value || value.length > MAX_LOCALE_LENGTH || seen.has(value)) continue

    if (
      !required.has(value) &&
      limited.length >= MAX_LOCALE_PREFERENCES - remainingRequired.size
    ) {
      continue
    }

    seen.add(value)
    limited.push(value)
    remainingRequired.delete(value)
    if (limited.length >= MAX_LOCALE_PREFERENCES) break
  }

  return limited
}

export function parseAcceptLangHeader(req: Request): string[] {
  const language = req.headers.get("Accept-Language")
  if (language === null) return []

  const locales = parse(language)
    .sort((a, b) => b.quality - a.quality)
    .map((lang) => {
      const parts = [lang.code]
      if (lang.script) parts.push(lang.script)
      if (lang.region) parts.push(lang.region)
      return parts.join("-")
    })
    .filter((locale) => locale !== "*" && !locale.includes("*"))

  return limitLocalePreferences(locales)
}
