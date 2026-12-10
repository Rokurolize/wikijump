export interface ReadGateMetrics {
  scrollTop: number
  clientHeight: number
  scrollHeight: number
}

export const READ_GATE_COMPLETION_TOLERANCE_PX = 8

export function computeReadProgress(metrics: ReadGateMetrics): number {
  const maxScroll = metrics.scrollHeight - metrics.clientHeight
  if (maxScroll <= READ_GATE_COMPLETION_TOLERANCE_PX) {
    return 100
  }
  const ratio = Math.max(0, Math.min(1, metrics.scrollTop / maxScroll))
  return Math.round(ratio * 100)
}

export function hasCompletedReading(metrics: ReadGateMetrics): boolean {
  const remaining = metrics.scrollHeight - metrics.clientHeight - metrics.scrollTop
  return remaining <= READ_GATE_COMPLETION_TOLERANCE_PX
}
