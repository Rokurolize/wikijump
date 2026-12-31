<script lang="ts">
  import MemberManagementSettings from "./MemberManagementSettings.svelte"
  import MembershipSettings from "./MembershipSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"]; form?: PageProps["form"] }
  let { data, form }: AdminProps = $props()
</script>

<MembershipSettings {data} />
<MemberManagementSettings {data} actionData={form} />
