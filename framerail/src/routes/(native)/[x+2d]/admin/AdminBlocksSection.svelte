<script lang="ts">
  import BlocksSettings from "./BlocksSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"]; form?: PageProps["form"] }
  let { data, form }: AdminProps = $props()
</script>

<BlocksSettings {data} actionData={form} />
