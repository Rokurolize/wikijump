<script lang="ts">
  import AuditLogSettings from "./AuditLogSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"] }
  let { data }: AdminProps = $props()
</script>

<AuditLogSettings {data} />
