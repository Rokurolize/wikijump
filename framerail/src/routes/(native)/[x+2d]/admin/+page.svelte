<script lang="ts">
  import AccessPolicySettings from "./AccessPolicySettings.svelte"
  import AnalyticsSettings from "./AnalyticsSettings.svelte"
  import AuditLogSettings from "./AuditLogSettings.svelte"
  import AutonumberSettings from "./AutonumberSettings.svelte"
  import BackupSettings from "./BackupSettings.svelte"
  import SiteSettingsTransfer from "./SiteSettingsTransfer.svelte"
  import BlocksSettings from "./BlocksSettings.svelte"
  import CloneSettings from "./CloneSettings.svelte"
  import CustomDomainSettings from "./CustomDomainSettings.svelte"
  import FilterManagementSettings from "./FilterManagementSettings.svelte"
  import SlugRuleManagementSettings from "./SlugRuleManagementSettings.svelte"
  import ForumSettings from "./ForumSettings.svelte"
  import InvitationsSettings from "./InvitationsSettings.svelte"
  import PermissionsSettings from "./PermissionsSettings.svelte"
  import LicenseSettings from "./LicenseSettings.svelte"
  import LayoutSettings from "./LayoutSettings.svelte"
  import MemberManagementSettings from "./MemberManagementSettings.svelte"
  import MembershipSettings from "./MembershipSettings.svelte"
  import ModerationReviewSettings from "./ModerationReviewSettings.svelte"
  import NavigationSettings from "./NavigationSettings.svelte"
  import PlatformSettings from "./PlatformSettings.svelte"
  import RatingSettings from "./RatingSettings.svelte"
  import SiteIconSettings from "./SiteIconSettings.svelte"
  import SiteSettings from "./SiteSettings.svelte"
  import MetaTagSettings from "./MetaTagSettings.svelte"
  import TemplateSettings from "./TemplateSettings.svelte"
  import ThemeSettings from "./ThemeSettings.svelte"
  import ToolbarSettings from "./ToolbarSettings.svelte"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()
</script>

<SiteSettings {data} />
<BackupSettings />
<SiteSettingsTransfer {data} />
<CloneSettings />
<AccessPolicySettings {data} />
<LayoutSettings {data} />
<AnalyticsSettings {data} />
<MetaTagSettings {data} />
<ThemeSettings {data} />
<ToolbarSettings {data} />
<MembershipSettings {data} />
<MemberManagementSettings {data} actionData={form} />
<FilterManagementSettings {data} />
<SlugRuleManagementSettings {data} />
<ModerationReviewSettings {data} />
<InvitationsSettings />
<AutonumberSettings {data} />
<NavigationSettings {data} />
<TemplateSettings {data} />
<SiteIconSettings {data} />
<ForumSettings {data} />
<RatingSettings {data} />
<LicenseSettings {data} />
<CustomDomainSettings {data} />
<PermissionsSettings {data} actionData={form} />
<BlocksSettings {data} actionData={form} />
<AuditLogSettings {data} />
<PlatformSettings {data} actionData={form} />

<style global lang="scss">
  .site-info {
    padding: 0 0 2em;
  }

  .editor {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
  }

  .action-row {
    display: flex;
    flex-direction: row;
    gap: 10px;
    align-items: stretch;
    justify-content: flex-end;
    width: 100%;
  }

  .admin-section {
    margin-top: 2rem;
  }

  .checkbox-label {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .navigation-fields {
    display: flex;
    flex-direction: column;
    gap: 15px;
  }

  .navigation-fields.inherited {
    display: none;
  }

  .license-fields {
    display: flex;
    flex-direction: column;
    gap: 15px;
  }

  .license-fields.inherited {
    display: none;
  }

  .rating-fields {
    display: flex;
    flex-direction: column;
    gap: 15px;
  }

  .rating-fields.inherited,
  #page-rating-settings .default-category {
    display: none;
  }

  #sm-license-noind.default-category {
    display: none;
  }
</style>
