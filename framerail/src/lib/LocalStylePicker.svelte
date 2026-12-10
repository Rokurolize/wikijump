<script lang="ts">
  import { onMount } from "svelte"
  import {
    LOCAL_STYLE_PRESETS,
    applyLocalStyleToDocument,
    loadLocalStyleState,
    resetLocalStyleState,
    saveLocalStyleState,
    type LocalStylePresetId
  } from "$lib/local-style-picker"

  let { siteSlug = null }: { siteSlug?: string | null } = $props()

  let preset = $state<LocalStylePresetId>("default")
  let customCss = $state("")

  onMount(() => {
    const loaded = loadLocalStyleState(globalThis.localStorage)
    preset = loaded.preset
    customCss = loaded.customCss
  })

  function applySelection() {
    const saved = saveLocalStyleState(
      { preset, customCss, siteOverrides: {} },
      globalThis.localStorage
    )
    applyLocalStyleToDocument(globalThis.document, saved, siteSlug)
  }

  function resetSelection() {
    const cleared = resetLocalStyleState(globalThis.localStorage)
    preset = cleared.preset
    customCss = cleared.customCss
    applyLocalStyleToDocument(globalThis.document, cleared, siteSlug)
  }
</script>

<section class="wj-local-style-picker" aria-label="Local stylesheet picker">
  <label>
    <span>Local theme preset</span>
    <select bind:value={preset} onchange={applySelection}>
      {#each LOCAL_STYLE_PRESETS as option (option.id)}
        <option value={option.id}>{option.label}</option>
      {/each}
    </select>
  </label>
  <label>
    <span>Local custom CSS (browser only)</span>
    <textarea
      bind:value={customCss}
      rows="4"
      placeholder="/* Applied only in your browser */"></textarea>
  </label>
  <div class="wj-local-style-picker-actions">
    <button type="button" onclick={applySelection}>Apply local style</button>
    <button type="button" onclick={resetSelection}>Reset</button>
  </div>
</section>
