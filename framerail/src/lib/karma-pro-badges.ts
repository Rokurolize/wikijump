export const KARMA_MIN_LEVEL = 0
export const KARMA_MAX_LEVEL = 5
export const PRO_BADGE_SRC = "/wikijump/badges/pro.svg"

export function clampKarmaLevel(level: number | null | undefined): number {
  if (typeof level !== "number" || !Number.isFinite(level)) {
    return KARMA_MIN_LEVEL
  }
  return Math.max(KARMA_MIN_LEVEL, Math.min(KARMA_MAX_LEVEL, Math.trunc(level)))
}

export function karmaLevelFromLabel(label: string | null | undefined): number {
  switch (label?.trim().toLowerCase()) {
    case "none":
      return 0
    case "low":
      return 1
    case "medium":
      return 2
    case "high":
      return 3
    case "very high":
      return 4
    case "guru":
      return 5
    default:
      return 0
  }
}

export function karmaBadgeSrc(level: number | null | undefined): string {
  return `/wikijump/badges/karma-${clampKarmaLevel(level)}.svg`
}

export function karmaBadgeSrcForLabel(label: string | null | undefined): string {
  return karmaBadgeSrc(karmaLevelFromLabel(label))
}
