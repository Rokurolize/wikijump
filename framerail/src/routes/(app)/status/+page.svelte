<script lang="ts">
  import { formatUptimePercent } from "$lib/status-monitor"
  import type { PageData } from "./$types"

  let { data }: { data: PageData } = $props()
</script>

<section class="wj-status-page" aria-labelledby="wj-status-heading">
  <h1 id="wj-status-heading">Wikijump Service Status</h1>
  <p class="wj-status-summary" data-status={data.snapshot.overallStatus}>
    Overall status: <strong>{data.snapshot.overallStatus}</strong>
    ({formatUptimePercent(data.snapshot.overallUptimePercent)} uptime)
  </p>

  <table>
    <thead>
      <tr>
        <th>Component</th>
        <th>Status</th>
        <th>Uptime</th>
        <th>p50</th>
        <th>p95</th>
        <th>p99</th>
      </tr>
    </thead>
    <tbody>
      {#each data.snapshot.components as component (component.component)}
        <tr>
          <td>{component.component}</td>
          <td>{component.status}</td>
          <td>{formatUptimePercent(component.uptimePercent)}</td>
          <td>{component.p50LatencyMs} ms</td>
          <td>{component.p95LatencyMs} ms</td>
          <td>{component.p99LatencyMs} ms</td>
        </tr>
      {/each}
    </tbody>
  </table>
</section>
