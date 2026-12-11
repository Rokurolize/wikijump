export type MobileEditorPane = "write" | "preview"
export type SwipeDirection = "left" | "right"

export interface TouchPoint {
  x: number
  y: number
  timeMs: number
}

export interface MobileLintTooltip {
  id: string
  severity: "info" | "warning" | "error"
  message: string
  from: number
  to: number
}

export function detectHorizontalSwipe(
  start: TouchPoint,
  end: TouchPoint,
  thresholdPx = 48,
  maxDurationMs = 700
): SwipeDirection | null {
  const elapsed = end.timeMs - start.timeMs
  if (elapsed < 0 || elapsed > maxDurationMs) return null
  const dx = end.x - start.x
  const dy = end.y - start.y
  if (Math.abs(dx) < thresholdPx) return null
  if (Math.abs(dy) >= Math.abs(dx) * 0.75) return null
  return dx < 0 ? "left" : "right"
}

export function nextMobilePaneForSwipe(
  current: MobileEditorPane,
  direction: SwipeDirection
): MobileEditorPane {
  if (direction === "left" && current === "write") return "preview"
  if (direction === "right" && current === "preview") return "write"
  return current
}
