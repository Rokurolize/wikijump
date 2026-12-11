import { buildStatusSnapshot } from "$lib/status-monitor"
import type { PageServerLoad } from "./$types"

export const load: PageServerLoad = () => {
  const snapshot = buildStatusSnapshot([
    {
      component: "framerail-web",
      status: "operational",
      uptimePercent: 99.98,
      p50LatencyMs: 14,
      p95LatencyMs: 42,
      p99LatencyMs: 85,
      sampleCount: 1440
    },
    {
      component: "deepwell-rpc",
      status: "operational",
      uptimePercent: 99.95,
      p50LatencyMs: 9,
      p95LatencyMs: 28,
      p99LatencyMs: 64,
      sampleCount: 1440
    }
  ])

  return { snapshot }
}
