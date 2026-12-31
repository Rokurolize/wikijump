<script lang="ts">
  import PermissionsSettings from "./PermissionsSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"]; form?: PageProps["form"] }
  let { data, form }: AdminProps = $props()
</script>

<PermissionsSettings {data} actionData={form} />
