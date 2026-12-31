<script lang="ts">
  import FilterManagementSettings from "./FilterManagementSettings.svelte"
  import ModerationReviewSettings from "./ModerationReviewSettings.svelte"
  import SlugRuleManagementSettings from "./SlugRuleManagementSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"] }
  let { data }: AdminProps = $props()
</script>

<FilterManagementSettings {data} />
<SlugRuleManagementSettings {data} />
<ModerationReviewSettings {data} />
