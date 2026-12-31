<script lang="ts">
  import BackupSettings from "./BackupSettings.svelte"
  import CloneSettings from "./CloneSettings.svelte"
  import SiteSettingsTransfer from "./SiteSettingsTransfer.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"] }
  let { data }: AdminProps = $props()
</script>

<BackupSettings />
<SiteSettingsTransfer {data} />
<CloneSettings />
