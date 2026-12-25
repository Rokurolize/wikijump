<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { refreshAll } from "$app/navigation"
  import { ACCESS_POLICIES } from "$lib/admin/admin-access-policy"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { untrack } from "svelte"
  import { superForm } from "sveltekit-superforms"

  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  const { form, enhance } = superForm(
    untrack(() => data.accessPolicyForm),
    {
      dataType: "json",
      resetForm: false,
      onSubmit: async ({ jsonData }) => {
        jsonData({
          ...$form,
          siteId: data.site.site_id,
          expectedSettingsRevision: data.site.settings_revision
        })
      },
      onResult: async ({ result }) => {
        if (result.type === "success" && result.data?.res) await refreshAll()
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data.data
          }
        }
      }
    }
  )

  $effect(() => {
    $form.siteId = data.site.site_id
    $form.expectedSettingsRevision = data.site.settings_revision
    $form.accessPolicy = data.site_settings.access_policy ?? "open"
  })

  function label(key: string): string {
    return (data.internationalization as Record<string, string>)[key] ?? key
  }
</script>

<section id="wikidot-access-policy-settings" class="admin-section">
  <div class="page-header"><h2>Access policy</h2></div>
  <form
    class="editor"
    action="?/accessPolicy"
    method="POST"
    {@attach fromAction(enhance)}
  >
    {#each ACCESS_POLICIES as policy (policy)}
      <label class="checkbox-label">
        <input
          type="radio"
          name="accessPolicy"
          value={policy}
          bind:group={$form.accessPolicy}
        />
        {policy.slice(0, 1).toUpperCase() + policy.slice(1)}
      </label>
    {/each}
    <div class="action-row">
      <button type="submit">Save access policy</button>
    </div>
  </form>

  <div class="cross-site-includes-settings">
    <h3>{label("admin-access-policy.cross-site-includes-heading")}</h3>
    <p>{label("admin-access-policy.cross-site-includes-description")}</p>
    <form class="editor" action="?/crossSiteIncludesSettings" method="POST">
      <input name="siteId" type="hidden" value={data.site.site_id} />
      <input
        name="expectedSettingsRevision"
        type="hidden"
        value={data.site.settings_revision}
      />
      <label class="checkbox-label" for="block-cross-site-includes">
        <input
          id="block-cross-site-includes"
          name="blockCrossSiteIncludes"
          type="checkbox"
          value="on"
          checked={data.site_settings.block_cross_site_includes}
        />
        {label("admin-access-policy.cross-site-includes-label")}
      </label>
      <div class="action-row">
        <button type="submit">
          {label("admin-access-policy.cross-site-includes-save")}
        </button>
      </div>
    </form>
  </div>
</section>
