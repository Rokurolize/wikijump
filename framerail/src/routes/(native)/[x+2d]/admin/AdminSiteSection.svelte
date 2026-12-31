<script lang="ts">
  import AccessPolicySettings from "./AccessPolicySettings.svelte"
  import AnalyticsSettings from "./AnalyticsSettings.svelte"
  import AutonumberSettings from "./AutonumberSettings.svelte"
  import ForumSettings from "./ForumSettings.svelte"
  import LayoutSettings from "./LayoutSettings.svelte"
  import LicenseSettings from "./LicenseSettings.svelte"
  import MembershipSettings from "./MembershipSettings.svelte"
  import NavigationSettings from "./NavigationSettings.svelte"
  import RatingSettings from "./RatingSettings.svelte"
  import SiteIconSettings from "./SiteIconSettings.svelte"
  import SiteSettings from "./SiteSettings.svelte"
  import MetaTagSettings from "./MetaTagSettings.svelte"
  import TemplateSettings from "./TemplateSettings.svelte"
  import ThemeSettings from "./ThemeSettings.svelte"
  import ToolbarSettings from "./ToolbarSettings.svelte"
  import type { PageProps } from "./$types"

  type AdminProps = { data: PageProps["data"] }
  let { data }: AdminProps = $props()
</script>

<SiteSettings {data} />
<AccessPolicySettings {data} />
<LayoutSettings {data} />
<AnalyticsSettings {data} />
<MetaTagSettings {data} />
<ThemeSettings {data} />
<ToolbarSettings {data} />
<MembershipSettings {data} />
<NavigationSettings {data} />
<TemplateSettings {data} />
<SiteIconSettings {data} />
<ForumSettings {data} />
<RatingSettings {data} />
<LicenseSettings {data} />
<AutonumberSettings {data} />
