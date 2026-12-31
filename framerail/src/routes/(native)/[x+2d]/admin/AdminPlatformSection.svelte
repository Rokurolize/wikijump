<script lang="ts">
  import PlatformSettings from "./PlatformSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"]; form?: PageProps["form"] }
  let { data, form }: AdminProps = $props()
</script>

<PlatformSettings {data} actionData={form} />
