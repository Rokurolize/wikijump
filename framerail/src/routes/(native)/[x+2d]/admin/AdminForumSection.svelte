<script lang="ts">
  import AccessPolicySettings from "./AccessPolicySettings.svelte"
  import ForumSettings from "./ForumSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"] }
  let { data }: AdminProps = $props()
</script>

<ForumSettings {data} />
<AccessPolicySettings {data} />
