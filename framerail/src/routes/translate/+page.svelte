<script lang="ts">
  import { resolve } from "$app/paths"
  import { onMount } from "svelte"
  import { goto } from "$app/navigation"
  import {
    OFFICIAL_COMPARE_SITES,
    buildMirrorPaneUrl,
    sanitizeOffset,
    sanitizeFragment
  } from "$lib/translate-compare"
  import {
    defaults,
    compareUrl,
    sourceDiffUrl,
    normalizeSlug,
    pairKey,
    readRecent,
    remember,
    saveRecent,
    type Pair
  } from "$lib/translate-hub"
  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()
  let sourceSite = $state(defaults.sourceSite)
  let targetSite = $state(defaults.targetSite)
  let input = $state("")
  let offset = $state("")
  let fragment = $state("")
  let recent = $state<Pair[]>([])
  let saved = $state(true)
  const presets = [
    ["scp-173", "Short article"],
    ["scp-8980", "Long-form article"],
    ["theme:basalt", "Theme and typography"]
  ]
  const slug = $derived(normalizeSlug(input))
  const current: Pair = $derived({
    sourceSite,
    targetSite,
    slug,
    offset: sanitizeOffset(offset),
    fragment: sanitizeFragment(fragment)
  })
  const invalid = $derived(
    input.trim() && !slug
      ? "Enter a valid page slug or URL."
      : offset.trim() && current.offset === null
        ? "Use an offset from 0 to 99."
        : fragment.trim() && !current.fragment
          ? "Enter a valid fragment of up to 512 characters."
          : ""
  )
  onMount(() => {
    recent = readRecent()
  })
  function update(items: Pair[]) {
    recent = items
    saved = saveRecent(items)
  }
  function launch(event: SubmitEvent) {
    event.preventDefault()
    if (!slug || invalid) return
    update(remember(recent, current))
    void goto(resolve(compareUrl(current)))
  }
</script>

<svelte:head><title>Translator Hub · Wikijump</title></svelte:head>
{#snippet sites()}
  {#each OFFICIAL_COMPARE_SITES as site (site.unix)}
    <option value={site.unix}>{site.label}</option>
  {/each}
{/snippet}
<main>
  <div class="hub">
    <h1>Translator Hub</h1>
    <p>Compare the same page across two branches.</p>
    <form onsubmit={launch}>
      <label>
        Page slug or URL<input required placeholder="scp-8980" bind:value={input} />
      </label>
      <div class="branches">
        <label>Source<select bind:value={sourceSite}>{@render sites()}</select></label>
        <button
          type="button"
          aria-label="Swap source and target"
          onclick={() => {
            ;[sourceSite, targetSite] = [targetSite, sourceSite]
          }}
        >
          ⇄ Swap
        </button>
        <label>Target<select bind:value={targetSite}>{@render sites()}</select></label>
      </div>
      {#if slug}
        <div class="row">
          {#each ["Source", "Target"] as name (name)}
            <!-- eslint-disable svelte/no-navigation-without-resolve -- Mirror URLs may use a different origin. -->
            <a
              href={buildMirrorPaneUrl(
                data.origin,
                name === "Source" ? sourceSite : targetSite,
                slug,
                current
              )}
              target="_blank"
              rel="noopener noreferrer"
            >
              {name} page ↗
            </a>
            <!-- eslint-enable svelte/no-navigation-without-resolve -->
          {/each}
        </div>
      {/if}
      <div class="options">
        <label>
          Offset (optional)<input
            inputmode="numeric"
            placeholder="0–99"
            bind:value={offset}
          />
        </label>
        <label>
          Fragment (optional)<input placeholder="#section" bind:value={fragment} />
        </label>
      </div>
      {#if invalid}<span role="alert">{invalid}</span>{/if}
      <div class="actions">
        <button type="submit" class="primary" disabled={!slug || !!invalid}>
          Compare pages →
        </button>
        {#if slug && !invalid}
          <a href={resolve(sourceDiffUrl(current))}>Source Diff</a>
        {/if}
      </div>
    </form>
    <h2>Quick checks</h2>
    <div class="cards">
      {#each presets as [page, description] (page)}
        {const pair = $derived({
          sourceSite,
          targetSite,
          slug: page,
          offset: null,
          fragment: null
        })}
        <a
          href={resolve(compareUrl(pair))}
          onclick={() => update(remember(recent, pair))}
        >
          {page}<small>{description}</small>
        </a>
      {/each}
    </div>
    <div class="row">
      <h2>Recent comparisons</h2>
      {#if recent.length}<button type="button" onclick={() => update([])}>
          Clear all
        </button>{/if}
    </div>
    {#if !saved}<p role="status">History could not be saved in this browser.</p>{/if}
    {#each recent as pair (pairKey(pair))}
      <div class="row entry">
        <a
          href={resolve(compareUrl(pair))}
          onclick={() => update(remember(recent, pair))}
        >
          {pair.slug}<small>{pair.sourceSite} → {pair.targetSite}</small>
        </a>
        <button
          type="button"
          aria-label={`Remove ${pair.slug} from ${pair.sourceSite} to ${pair.targetSite}`}
          onclick={() => update(recent.filter((item) => pairKey(item) !== pairKey(pair)))}
        >
          Remove
        </button>
      </div>
    {:else}
      <p>Comparisons you open will appear here on this device.</p>
    {/each}
  </div>
</main>

<style>
  main {
    min-height: 100vh;
    font:
      1rem/1.5 system-ui,
      sans-serif;
    color: #f1f5ff;
    color-scheme: dark;
    background: #11141a;
  }
  .hub {
    max-width: 48rem;
    padding: clamp(1rem, 5vw, 4rem) 1rem;
    margin: auto;
  }
  h1,
  h2,
  p {
    margin: 0;
  }
  h2 {
    font-size: 1.2rem;
  }
  p,
  small {
    color: #b8c3d8;
  }
  form,
  .cards a,
  .entry {
    padding: 1rem;
    background: #181d28;
    border: 1px solid #354056;
    border-radius: 0.75rem;
  }
  form,
  .cards,
  .branches,
  .options,
  label {
    display: grid;
    gap: 1rem;
  }
  form,
  .cards {
    margin: 1.25rem 0 2rem;
  }
  .actions {
    display: flex;
    gap: 1rem;
    align-items: center;
  }
  .branches {
    grid-template-columns: 1fr auto 1fr;
    align-items: end;
  }
  .options {
    grid-template-columns: 1fr 2fr;
  }
  .cards {
    grid-template-columns: repeat(3, 1fr);
  }
  label {
    gap: 0.35rem;
    min-width: 0;
    font-size: 0.9rem;
  }
  button,
  input,
  select {
    box-sizing: border-box;
    min-width: 0;
    height: 2.8rem;
    padding: 0 0.75rem;
    font: inherit;
    color: inherit;
    background: #11141a;
    border: 1px solid #505f79;
    border-radius: 0.45rem;
  }
  input,
  select {
    width: 100%;
  }
  button {
    cursor: pointer;
    background: #273042;
  }
  .primary {
    font-weight: 600;
    color: white;
    background: #2563eb;
  }
  button:disabled {
    cursor: default;
    opacity: 0.55;
  }
  button:enabled:hover,
  .cards a:hover {
    border-color: #99c6ff;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    align-items: center;
    justify-content: space-between;
  }
  .entry {
    margin-top: 0.75rem;
  }
  a {
    color: #9ccaff;
    overflow-wrap: anywhere;
    text-decoration: none;
  }
  a:hover {
    text-decoration: underline;
  }
  small {
    display: block;
  }
  [role="alert"] {
    color: #ffbaba;
  }
  @media (max-width: 40rem) {
    .branches,
    .options,
    .cards {
      grid-template-columns: 1fr;
    }
    .cards {
      gap: 0.5rem;
    }
  }
</style>
