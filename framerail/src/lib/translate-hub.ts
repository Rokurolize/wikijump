import {
  OFFICIAL_COMPARE_SITES,
  sanitizePageSlug,
  sanitizeOffset,
  sanitizeFragment,
  buildComparePageUrl,
  buildSourceDiffUrl,
  parseParallelCompareParams
} from "./translate-compare.ts"

export const defaults = parseParallelCompareParams(new URLSearchParams())
export interface Pair {
  sourceSite: string
  targetSite: string
  slug: string
  offset: number | null
  fragment: string | null
}

export function normalizeSlug(input: string) {
  try {
    const path = /^https?:\/\//iu.test(input.trim())
      ? new URL(input.trim()).pathname
      : input.trim().split(/[?#]/u)[0]
    return sanitizePageSlug(
      decodeURIComponent(path.replace(/^\/+|\/+$/gu, "").replace(/\/offset\/\d+$/u, "")),
      ""
    )
  } catch {
    return ""
  }
}

function pagePair(pair: Pair) {
  return {
    ...pair,
    sourceSlug: pair.slug,
    targetSlug: pair.slug
  }
}

export function sourceDiffUrl(pair: Pair) {
  return buildSourceDiffUrl(pagePair(pair))
}

export function compareUrl(pair: Pair) {
  return buildComparePageUrl({ ...defaults, ...pagePair(pair) })
}

export function pairKey(pair: Pair) {
  return [pair.sourceSite, pair.targetSite, pair.slug].join("/")
}

const storageKey = "wj.translate.recent.v1"
export const limit = 10
export function remember(pairs: Pair[], pair: Pair) {
  return [pair, ...pairs.filter((item) => pairKey(item) !== pairKey(pair))].slice(
    0,
    limit
  )
}

function validSite(value: unknown) {
  return OFFICIAL_COMPARE_SITES.some((site) => site.unix === value)
}

export function readRecent(storage?: Pick<Storage, "getItem">): Pair[] {
  try {
    const items: unknown = JSON.parse(
      (storage ?? window.localStorage).getItem(storageKey) ?? "[]"
    )
    if (!Array.isArray(items)) return []
    const pairs: Pair[] = []
    for (const item of items) {
      if (!item || typeof item !== "object") continue
      const { slug, sourceSite, targetSite, offset, fragment } = item
      if (
        typeof slug !== "string" ||
        !slug ||
        normalizeSlug(slug) !== slug ||
        !validSite(sourceSite) ||
        !validSite(targetSite)
      ) {
        continue
      }
      if (
        offset !== null &&
        (typeof offset !== "number" || sanitizeOffset(String(offset)) !== offset)
      ) {
        continue
      }
      if (
        fragment !== null &&
        (typeof fragment !== "string" ||
          !sanitizeFragment(fragment) ||
          !fragment.isWellFormed())
      ) {
        continue
      }
      const pair = { slug, sourceSite, targetSite, offset, fragment }
      if (!pairs.some((existing) => pairKey(existing) === pairKey(pair))) pairs.push(pair)
      if (pairs.length === limit) break
    }
    return pairs
  } catch {
    return []
  }
}

export function saveRecent(pairs: Pair[], storage?: Pick<Storage, "setItem">) {
  try {
    ;(storage ?? window.localStorage).setItem(storageKey, JSON.stringify(pairs))
    return true
  } catch {
    return false
  }
}
