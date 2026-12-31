import defaults from "$lib/defaults"
import { client } from "$lib/server/deepwell"
import {
  buildDefaultEchoTranslations,
  shouldUseDefaultEchoLocale,
  translateRequest
} from "$lib/server/deepwell/translate-request"
import type { TranslateKeys, TranslatedKeys } from "$lib/types"
import {
  createTranslationCache,
  dynamicTranslationKeys,
  staticTranslationKeys,
  translationCacheKey
} from "./translate-cache"

const translationCache = createTranslationCache()
let cacheRequest: unknown = Reflect.get(client, "request")

const resetCacheWhenTransportChanges = () => {
  const request = Reflect.get(client, "request") as unknown
  if (request === cacheRequest) return
  translationCache.clear()
  cacheRequest = request
}

const pickKeys = (translations: TranslatedKeys, keys: TranslateKeys): TranslatedKeys => {
  const picked: TranslatedKeys = {}
  for (const key of Object.keys(keys)) {
    const value = translations[key as keyof TranslatedKeys]
    if (value !== undefined) picked[key as keyof TranslatedKeys] = value
  }
  return picked
}

const mergeTranslations = (
  staticTranslations: TranslatedKeys,
  dynamicTranslations: TranslatedKeys
): TranslatedKeys => ({ ...staticTranslations, ...dynamicTranslations })

export async function translate(
  locales: string[],
  keys: TranslateKeys,
  stripKeys: string[] = defaults.translateStripKeys,
  cacheGroup = "default"
): Promise<TranslatedKeys> {
  if (shouldUseDefaultEchoLocale(locales)) {
    return buildDefaultEchoTranslations(keys)
  }

  resetCacheWhenTransportChanges()
  const staticKeys = staticTranslationKeys(keys)
  const dynamicKeys = dynamicTranslationKeys(keys)
  const cacheKey = translationCacheKey(locales, staticKeys, stripKeys, cacheGroup)
  const cachedStatic = translationCache.get(cacheKey)
  if (cachedStatic) {
    if (Object.keys(dynamicKeys).length === 0) return cachedStatic
    const dynamicTranslations = await client.request(
      "translate",
      translateRequest(locales, dynamicKeys, stripKeys)
    )
    return mergeTranslations(cachedStatic, dynamicTranslations)
  }

  const translations = await client.request(
    "translate",
    translateRequest(locales, keys, stripKeys)
  )
  const staticTranslations = pickKeys(translations, staticKeys)
  if (Object.keys(staticTranslations).length > 0) {
    translationCache.set(cacheKey, staticTranslations)
  }
  return translations
}

export const clearTranslationCache = () => translationCache.clear()

export const translationCacheStats = () => translationCache.stats()
