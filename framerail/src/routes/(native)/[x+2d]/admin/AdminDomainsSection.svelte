<script lang="ts">
  import CustomDomainSettings from "./CustomDomainSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"] }
  let { data }: AdminProps = $props()
</script>

<CustomDomainSettings {data} />
