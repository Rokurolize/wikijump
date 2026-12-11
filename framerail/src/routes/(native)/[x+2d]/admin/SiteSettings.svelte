<script lang="ts">
  import { refreshAll } from "$app/navigation"
  import { WIKIDOT_SITE_LANGUAGES } from "$lib/admin/wikidot-site-languages"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { untrack } from "svelte"
  import { superForm } from "sveltekit-superforms"

  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  const { form, enhance } = superForm(
    untrack(() => data.adminForm),
    {
      dataType: "json",
      resetForm: false,
      onSubmit: async ({ jsonData }) => {
        jsonData({
          ...$form,
          siteId: data.site.site_id,
          expectedSettingsRevision: data.site.settings_revision,
          action: "edit"
        })
      },
      onResult: async ({ result, cancel }) => {
        if (result.type === "success" && result.data?.res) await refreshAll()
        if (result.type === "failure" && result.data) {
          cancel()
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
    $form.name = data.site.name
    $form.slug = data.site.slug
    $form.tagline = data.site.tagline
    $form.description = data.site.description
    $form.defaultPage = data.site.default_page
    $form.welcomePage = data.site.welcome_page
    $form.locale = data.site.locale
    $form.siteId = data.site.site_id
    $form.expectedSettingsRevision = data.site.settings_revision
  })
</script>

<h1>Site manager</h1>

<form
  id="sm-general-form"
  class="form-horizontal editor"
  action="?/site"
  method="POST"
  use:enhance
>
  <div class="control-group">
    <label class="control-label" for="appendedInput">Wiki address</label>
    <div class="controls">
      <input
        id="appendedInput"
        name="unixName"
        class="span2"
        type="text"
        bind:value={$form.slug}
      />
    </div>
  </div>

  <div class="control-group">
    <label class="control-label" for="sm-general-name">Wiki title</label>
    <div class="controls">
      <input
        id="sm-general-name"
        name="name"
        class="text"
        size="40"
        type="text"
        bind:value={$form.name}
      />
    </div>
  </div>

  <div class="control-group">
    <label class="control-label" for="sm-general-subtitle">Tagline / subtitle</label>
    <div class="controls">
      <input
        id="sm-general-subtitle"
        name="subtitle"
        class="text"
        size="40"
        type="text"
        bind:value={$form.tagline}
      />
    </div>
  </div>

  <div class="control-group">
    <label class="control-label" for="sm-general-language">Language</label>
    <div class="controls">
      <select id="sm-general-language" name="language" bind:value={$form.locale}>
        {#each ["Stable", "Experimental"] as group (group)}
          <optgroup label={group}>
            {#each WIKIDOT_SITE_LANGUAGES.filter((entry) => entry.group === group) as entry (entry.value)}
              <option label={entry.label} value={entry.value}>{entry.label}</option>
            {/each}
          </optgroup>
        {/each}
      </select>
    </div>
  </div>

  <div class="control-group">
    <label class="control-label" for="site-description-field">Description</label>
    <div class="controls">
      <textarea
        id="site-description-field"
        name="description"
        cols="40"
        rows="3"
        bind:value={$form.description}></textarea>
      <span class="help-block">Please keep it short.</span>
    </div>
  </div>

  <div class="accordion" id="accordion2">
    <div class="accordion-group">
      <div class="accordion-heading">
        <a
          class="accordion-toggle"
          data-toggle="collapse"
          data-parent="#accordion2"
          href="#collapseOne"
          aria-expanded="false"
          aria-controls="collapseOne"
        >
          <i class="icon-reorder"></i> Advanced Settings
        </a>
      </div>
      <div id="collapseOne" class="accordion-body collapse">
        <div class="accordion-inner">
          <div class="control-group">
            <label class="control-label" for="sm-general-start">Default start page</label>
            <div class="controls">
              <div class="autocomplete-container">
                <input
                  id="sm-general-start"
                  name="default_page"
                  class="autocomplete-input text"
                  size="35"
                  type="text"
                  bind:value={$form.defaultPage}
                />
                <div id="sm-general-start-list" class="autocomplete-list"></div>
              </div>
              <div class="sub">
                Which page will be displayed when people just type https://{$form.slug}.wikidot.com?
              </div>
            </div>
          </div>

          <div class="control-group">
            <label class="control-label" for="sm-general-welcome">
              Welcome page for new members
            </label>
            <div class="controls">
              <div class="autocomplete-container">
                <input
                  id="sm-general-welcome"
                  name="welcome_page"
                  class="autocomplete-input text"
                  size="35"
                  type="text"
                  bind:value={$form.welcomePage}
                />
                <div id="sm-general-welcome-list" class="autocomplete-list"></div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>

  <div class="form-actions">
    <button id="sm-general-save" class="btn btn-primary" type="submit">
      Save changes
    </button>
  </div>
</form>

<section id="mailto-settings" class="admin-section">
  <div class="page-header">
    <h2>
      {data.internationalization?.["admin-mailto.enabled-heading"] ?? "Email links"}
    </h2>
  </div>
  <p>
    {data.internationalization?.["admin-mailto.enabled-description"] ??
      "Control whether detected email addresses become clickable mailto links."}
  </p>
  <form class="editor" action="?/mailtoEnabled" method="POST">
    <input name="siteId" type="hidden" value={data.site.site_id} />
    <input
      name="expectedSettingsRevision"
      type="hidden"
      value={data.site.settings_revision}
    />
    <label class="control-label" for="mailto-enabled">
      {data.internationalization?.["admin-mailto.enabled-toggle"] ??
        "Convert detected email addresses to mailto links"}
    </label>
    <input
      id="mailto-enabled"
      name="mailtoEnabled"
      type="checkbox"
      value="on"
      checked={data.site_settings.mailto_enabled}
    />
    <div class="action-row">
      <button type="submit">
        {data.internationalization?.["admin-mailto.enabled-submit"] ?? "Save"}
      </button>
    </div>
  </form>
</section>

<section id="page-tags-settings" class="admin-section">
  <div class="page-header">
    <h2>Page tags settings</h2>
  </div>
  <p>
    Configure whether ad-hoc tags are permitted and customize the help copy shown in the
    page tag editor.
  </p>
  <form class="editor" action="?/pageTagsSettings" method="POST">
    <input name="siteId" type="hidden" value={data.site.site_id} />
    <input
      name="expectedSettingsRevision"
      type="hidden"
      value={data.site.settings_revision}
    />
    <div class="control-group">
      <label class="checkbox-label" for="allow-ad-hoc-tags">
        <input
          id="allow-ad-hoc-tags"
          name="allowAdHocTags"
          type="checkbox"
          value="on"
          checked={data.site.allow_ad_hoc_tags ?? true}
        />
        Allow ad-hoc tags not registered in the site tag catalog
      </label>
    </div>
    <div class="control-group">
      <label class="control-label" for="page-tags-help-copy">
        Page tags editor help copy
      </label>
      <div class="controls">
        <textarea
          id="page-tags-help-copy"
          name="pageTagsHelpCopy"
          cols="50"
          rows="4"
          placeholder="Explain your site's tagging guidelines and valid tags..."
          value={data.site.page_tags_help_copy ?? ""}></textarea>
      </div>
    </div>
    <div class="action-row">
      <button type="submit" class="btn btn-primary">Save tag settings</button>
    </div>
  </form>
</section>
