<script lang="ts">
  import { DEFAULT_SHEAF_SETTINGS, type SheafSettings } from "$lib/editor/settings"

  import type { EditorLabels } from "$lib/wikidot/editor-labels"

  let {
    labels,
    settings = $bindable<SheafSettings>({ ...DEFAULT_SHEAF_SETTINGS }),
    onChange
  }: {
    labels: EditorLabels
    settings: SheafSettings
    onChange?: (next: SheafSettings) => void
  } = $props()

  const updateSetting = <K extends keyof SheafSettings>(
    key: K,
    value: SheafSettings[K]
  ) => {
    settings = { ...settings, [key]: value }
    onChange?.(settings)
  }

  const resetDefaults = () => {
    settings = { ...DEFAULT_SHEAF_SETTINGS }
    onChange?.(settings)
  }
</script>

<details class="sheaf-settings-menu">
  <summary class="sheaf-settings-trigger">Sheaf Settings</summary>
  <div class="sheaf-settings-panel" role="group" aria-label="Sheaf Settings">
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.gutters}
        onchange={(e) => updateSetting("gutters", e.currentTarget.checked)}
      />
      <span>Line numbers &amp; gutters</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.spellcheck}
        onchange={(e) => updateSetting("spellcheck", e.currentTarget.checked)}
      />
      <span>{labels.spellcheck}</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.spellcheckNearCursor}
        disabled={!settings.spellcheck}
        onchange={(e) => updateSetting("spellcheckNearCursor", e.currentTarget.checked)}
      />
      <span>{labels.spellcheckNearCursor}</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.lineWrapping}
        onchange={(e) => updateSetting("lineWrapping", e.currentTarget.checked)}
      />
      <span>Word wrap</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.darkMode}
        onchange={(e) => updateSetting("darkMode", e.currentTarget.checked)}
      />
      <span>Dark Mode</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.debugMode}
        onchange={(e) => updateSetting("debugMode", e.currentTarget.checked)}
      />
      <span>Debug Mode</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.restoreState}
        onchange={(e) => updateSetting("restoreState", e.currentTarget.checked)}
      />
      <span>Restore state on reopen</span>
    </label>
    <label class="sheaf-settings-option">
      <input
        type="checkbox"
        checked={settings.rtlPreview}
        onchange={(e) => updateSetting("rtlPreview", e.currentTarget.checked)}
      />
      <span>RTL layout preview</span>
    </label>
    <button type="button" class="sheaf-settings-reset" onclick={resetDefaults}>
      Reset defaults
    </button>
  </div>
</details>

<style lang="scss">
  .sheaf-settings-menu {
    position: relative;
    margin-block-end: 0.25rem;
  }

  .sheaf-settings-trigger {
    display: inline-block;
    padding-block: 0.2rem;
    padding-inline: 0.5rem;
    font-size: 0.85em;
    cursor: pointer;
    background: var(--col-background, rgb(246, 246, 246));
    border: 1px solid var(--col-border, rgb(160, 160, 160));
    border-radius: 2px;
  }

  .sheaf-settings-panel {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem 1rem;
    align-items: center;
    padding-block: 0.45rem;
    padding-inline: 0.6rem;
    margin-block-start: 0.25rem;
    background: var(--col-background-dim, rgb(252, 252, 252));
    border: 1px solid var(--col-border, rgb(180, 180, 180));
    border-radius: 2px;
  }

  .sheaf-settings-option {
    display: inline-flex;
    gap: 0.35rem;
    align-items: center;
    font-size: 0.86em;
    cursor: pointer;
  }

  .sheaf-settings-reset {
    padding-block: 0.15rem;
    padding-inline: 0.45rem;
    margin-inline-start: auto;
    font-size: 0.82em;
    cursor: pointer;
  }
</style>
