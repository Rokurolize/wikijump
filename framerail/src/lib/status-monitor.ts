export type ServiceHealthStatus = "operational" | "degraded" | "outage"

export interface StatusComponentMetric {
  component: string
  status: ServiceHealthStatus
  uptimePercent: number
  p50LatencyMs: number
  p95LatencyMs: number
  p99LatencyMs: number
  sampleCount: number
}

export interface StatusSnapshot {
  overallStatus: ServiceHealthStatus
  overallUptimePercent: number
  generatedAt: string
  components: StatusComponentMetric[]
}

export function computeOverallStatus(
  components: readonly Pick<StatusComponentMetric, "status">[]
): ServiceHealthStatus {
  if (components.some((c) => c.status === "outage")) return "outage"
  if (components.some((c) => c.status === "degraded")) return "degraded"
  return "operational"
}

export function formatUptimePercent(value: number): string {
  const clamped = Math.min(100, Math.max(0, value))
  return `${clamped.toFixed(2)}%`
}

export function buildStatusSnapshot(
  components: readonly StatusComponentMetric[],
  now: Date = new Date()
): StatusSnapshot {
  const overallUptimePercent =
    components.length === 0
      ? 100
      : components.reduce((sum, item) => sum + item.uptimePercent, 0) / components.length
  return {
    overallStatus: computeOverallStatus(components),
    overallUptimePercent,
    generatedAt: now.toISOString(),
    components: [...components]
  }
}
