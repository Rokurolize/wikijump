<script lang="ts">
  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()
</script>

<h1>Instance Status</h1>

<p>
  Overall:
  <strong>{data.health.ok ? "Healthy" : "Degraded"}</strong>
</p>

{#if data.error}
  <p class="status-error">{data.error}</p>
{/if}

<table class="status-table">
  <thead>
    <tr>
      <th>Service</th>
      <th>Status</th>
      <th>Details</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <th>PostgreSQL</th>
      <td>{data.health.postgres.ok ? "OK" : "Error"}</td>
      <td>{data.health.postgres.version ?? data.health.postgres.error ?? "—"}</td>
    </tr>
    <tr>
      <th>Redis / Valkey</th>
      <td>{data.health.redis.ok ? "OK" : "Error"}</td>
      <td>
        {#if data.health.redis.ok}
          {data.health.redis.server_name ?? "redis"}
          {data.health.redis.valkey_version ?? data.health.redis.redis_version ?? ""}
        {:else}
          {data.health.redis.error ?? "—"}
        {/if}
      </td>
    </tr>
    <tr>
      <th>S3 Storage</th>
      <td>{data.health.s3.ok ? "OK" : "Error"}</td>
      <td>
        {#if data.health.s3.ok}
          HEAD {data.health.s3.status_code ?? 200}
        {:else}
          {data.health.s3.error ?? "—"}
        {/if}
      </td>
    </tr>
  </tbody>
</table>
