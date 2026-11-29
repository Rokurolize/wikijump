<script lang="ts">
  import { buildDisplayPreferenceLabels } from "$lib/display-preference-labels"
  import { USER_INTERFACE_LOCALES } from "$lib/user-interface-locales"

  let {
    userLocales = [],
    resolvedLocales = [],
    returnTo = "/",
    catalogue = {}
  }: {
    userLocales?: string[]
    resolvedLocales?: string[]
    returnTo?: string
    catalogue?: Record<string, string | undefined>
  } = $props()

  const supportedValues = new Set(USER_INTERFACE_LOCALES.map(({ value }) => value))
  const labels = $derived(buildDisplayPreferenceLabels(catalogue))
  const currentLocale = $derived(
    userLocales.find((locale) => supportedValues.has(locale as never)) ??
      resolvedLocales.find((locale) => supportedValues.has(locale as never)) ??
      "en"
  )
</script>

<form
  class="chrome-locale-switcher"
  action="/-/settings?/locale"
  method="POST"
  data-sveltekit-reload
>
  <input type="hidden" name="returnTo" value={returnTo} />
  <label class="visually-hidden" for="chrome-locale-switcher-select">
    {labels.localeLabel}
  </label>
  <select
    id="chrome-locale-switcher-select"
    name="locale"
    onchange={(event) => event.currentTarget.form?.requestSubmit()}
  >
    {#each USER_INTERFACE_LOCALES as locale (locale.value)}
      <option value={locale.value} selected={locale.value === currentLocale}>
        {locale.label}
      </option>
    {/each}
  </select>
  <button type="submit">{labels.localeSwitch}</button>
</form>

<style>
  .chrome-locale-switcher {
    display: inline-flex;
    gap: 0.25rem;
    align-items: center;
    margin-inline-end: 0.5rem;
    font-size: 0.85em;
    vertical-align: middle;
  }

  .chrome-locale-switcher select,
  .chrome-locale-switcher button {
    max-width: 9rem;
    padding: 0.1rem 0.25rem;
    font: inherit;
  }

  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    white-space: nowrap;
    border: 0;
    clip: rect(0, 0, 0, 0);
  }
</style>
