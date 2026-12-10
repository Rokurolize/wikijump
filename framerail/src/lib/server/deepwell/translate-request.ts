import { isDefaultEchoLocale } from "../../locales.ts"
import type { TranslateKeys, TranslatedKeys } from "$lib/types"

export interface TranslateRequest {
  locales: string[]
  messages: TranslateKeys
  strip_message_keys: string[]
  allow_missing: boolean
}

export function shouldUseDefaultEchoLocale(locales: readonly string[]): boolean {
  const primaryLocale = locales.find((locale) => locale.trim().length > 0)
  return isDefaultEchoLocale(primaryLocale)
}

export function buildDefaultEchoTranslations(keys: TranslateKeys): TranslatedKeys {
  const echoed: Record<string, string> = {}
  for (const key of Object.keys(keys)) {
    echoed[key] = key
  }

  return echoed as TranslatedKeys
}

export function translateRequest(
  locales: string[],
  keys: TranslateKeys,
  stripKeys: string[]
): TranslateRequest {
  return {
    locales,
    messages: keys,
    strip_message_keys: stripKeys.filter((key) => Object.hasOwn(keys, key)),
    allow_missing: true
  }
}
