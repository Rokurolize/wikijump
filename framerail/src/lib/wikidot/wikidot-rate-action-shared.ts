export type RateBrowserAction =
  | {
      type: "rate"
      index: number
      fingerprint: string
      value: -1 | 1 | 2 | 3 | 4 | 5
    }
  | { type: "rate-cancel"; index: number; fingerprint: string }

export const validRegistryAction = (action: {
  index?: unknown
  fingerprint?: unknown
}): boolean =>
  Number.isSafeInteger(action.index) &&
  Number(action.index) >= 0 &&
  typeof action.fingerprint === "string" &&
  /^[0-9a-f]{32}$/u.test(action.fingerprint)

export const validRateAction = (action: unknown): boolean => {
  if (!action || typeof action !== "object") return false
  if (!validRegistryAction(action as { index?: unknown; fingerprint?: unknown })) {
    return false
  }
  const typed = action as { type?: unknown; value?: unknown }
  if (typed.type === "rate-cancel") return true
  return typed.type === "rate" && [-1, 1, 2, 3, 4, 5].includes(typed.value as number)
}

export const rateActionOnclick = (action: RateBrowserAction): string =>
  action.type === "rate"
    ? `WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, ${action.value})`
    : "WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)"
