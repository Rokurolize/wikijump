<script lang="ts">
  import { resolve } from "$app/paths"
  import { OFFICIAL_COMPARE_SITES } from "$lib/translate-compare"
  import { compareSourceLines } from "$lib/translate-source-diff"
  import type { PageData } from "./$types"

  let { data }: { data: PageData } = $props()
  let onlyMismatches = $state(false)
  let selected = $state(0)
  const params = $derived(data.params)
  const diff = $derived(
    data.source?.text !== undefined && data.target?.text !== undefined
      ? compareSourceLines(data.source.text, data.target.text)
      : null
  )
  $effect(() => {
    if (diff) {
      selected = 0
      onlyMismatches = false
    }
  })
  const lines = $derived(diff?.mismatches ?? [])
  const rows = $derived(
    onlyMismatches ? diff?.rows.filter((row) => row.reason) : diff?.rows
  )

  function jump(direction: number) {
    const current = lines.indexOf(selected)
    const start = current < 0 && direction < 0 ? 0 : current
    selected = lines[(start + direction + lines.length) % lines.length]
    document.getElementById(`line-${selected}`)?.scrollIntoView({
      block: "center",
      behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches
        ? "instant"
        : "smooth"
    })
  }
</script>

<svelte:head><title>Wikitext inspector · Wikijump</title></svelte:head>

<main>
  <header>
    <h1>Wikitext inspector</h1>
    <a href={resolve(`translate/compare${data.query}`)}>Compare rendered pages →</a>
  </header>
  <datalist id="wj-compare-sites">
    {#each OFFICIAL_COMPARE_SITES as site (site.unix)}
      <option value={site.unix}>{site.label}</option>
    {/each}
  </datalist>
  {#key data}
    <form method="get">
      <div>
        Original
        <input
          name="source_site"
          list="wj-compare-sites"
          value={params.sourceSite}
          aria-label="Source site"
        />
        /
        <input name="source_slug" value={params.sourceSlug} aria-label="Source slug" />
      </div>
      <div>
        Translation
        <input
          name="target_site"
          list="wj-compare-sites"
          value={params.targetSite}
          aria-label="Target site"
        />
        /
        <input name="target_slug" value={params.targetSlug} aria-label="Target slug" />
      </div>
      <button type="submit">Load</button>
    </form>
  {/key}

  {#if data.source?.error}
    <p role="alert">
      Original · {params.sourceSite}/{params.sourceSlug} — {data.source.error}
    </p>
  {/if}
  {#if data.target?.error}
    <p role="alert">
      Translation · {params.targetSite}/{params.targetSlug} — {data.target.error}
    </p>
  {/if}
  {#if diff}
    <section aria-label="Line parity">
      <strong>
        Source {diff.sourceLines}
        {diff.sourceLines === 1 ? "line" : "lines"}
      </strong>
      <strong>
        Target {diff.targetLines}
        {diff.targetLines === 1 ? "line" : "lines"}
      </strong>
      <span class={["badge", { warning: diff.delta !== 0 }]}>
        Δ {diff.delta > 0 ? "+" : ""}{diff.delta}{diff.delta === 0
          ? " (exact parity)"
          : ""}
      </span>
      <strong>{lines.length} mismatched {lines.length === 1 ? "line" : "lines"}</strong>
      <label>
        <input type="checkbox" bind:checked={onlyMismatches} disabled={!lines.length} /> Only
        show mismatched lines
      </label>
      <button type="button" disabled={!lines.length} onclick={() => jump(-1)}>
        ↑ Previous mismatch
      </button>
      <button type="button" disabled={!lines.length} onclick={() => jump(1)}>
        ↓ Next mismatch
      </button>
    </section>

    <div class="balance">
      <table>
        <caption>Tag balance · Open / close counts</caption>
        <thead><tr><th>Tag</th><th>Source</th><th>Target</th><th>Parity</th></tr></thead>
        <tbody>
          {#each diff.tags as item (item.tag)}
            <tr class={{ warning: !item.balanced || !item.parity }}>
              <th scope="row"><code>{item.tag}</code></th>
              {#each [item.source, item.target] as count (count)}
                <td>
                  {count.open}{item.tag === "include" ? "" : ` / ${count.close}`}
                  {#if count.unclosed.length}
                    <small>Unclosed at {count.unclosed.join(", ")}</small>
                  {/if}
                  {#if count.extra.length}
                    <small>Extra close at {count.extra.join(", ")}</small>
                  {/if}
                </td>
              {/each}
              <td>
                {item.parity ? "Same counts" : "Different counts"}{item.balanced
                  ? ""
                  : " · Unbalanced"}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p>
      Lines are flagged for missing text rows, blank-line differences or changes in tag
      order. Module closing tags are optional.
    </p>
    <div class="pair headings">
      <strong>{params.sourceSite}/{params.sourceSlug}</strong>
      <strong>{params.targetSite}/{params.targetSlug}</strong>
    </div>
    {#each rows ?? [] as row (row.number)}
      <div
        class={["pair row", { mismatch: !!row.reason, active: selected === row.number }]}
        id="line-{row.number}"
      >
        {#if row.reason}<b>{row.reason}</b>{/if}
        {#each [row.left, row.right] as text, side (side)}
          <div class="line">
            <a href="#line-{row.number}" onclick={() => (selected = row.number)}>
              {text === undefined ? "—" : row.number}
            </a>
            <code>{text ?? ""}</code>
          </div>
        {/each}
      </div>
    {:else}
      <p>Both pages are empty.</p>
    {/each}
  {:else if !data.source && !data.target}
    <p>
      Choose two sites and page slugs, then load their wikitext to compare physical lines
      and Wikidot tags.
    </p>
  {/if}
</main>

<style>
  :global(body) {
    margin: 0;
  }
  main {
    min-height: 100vh;
    padding: 0 3vw 3rem;
    font:
      14px/1.5 system-ui,
      sans-serif;
    color: #e6e8ec;
    overflow-wrap: anywhere;
    background: #11141a;
  }
  header,
  form,
  form div,
  section,
  label {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  header {
    justify-content: space-between;
  }
  h1 {
    font-size: 20px;
  }
  a {
    color: #93c5fd;
  }
  form,
  section,
  .headings {
    padding: 12px;
    background: #151922;
    border-bottom: 1px solid #323b4d;
  }
  form div {
    flex: 1 1 390px;
  }
  input:not([type="checkbox"]) {
    flex: 1;
    min-width: 75px;
  }
  input,
  button {
    padding: 6px 9px;
    font-size: 13px;
    color: inherit;
    background: #1d2330;
    border: 1px solid #323b4d;
    border-radius: 4px;
  }
  button {
    cursor: pointer;
  }
  button[type="submit"] {
    background: #2563eb;
  }
  button:hover {
    border-color: #93c5fd;
  }
  button:disabled {
    cursor: default;
    opacity: 0.5;
  }
  section {
    position: sticky;
    top: 0;
    z-index: 1;
    gap: 12px;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  label {
    margin-left: auto;
  }
  .badge {
    padding: 3px 8px;
    color: #86efac;
    background: #14332c;
    border-radius: 5px;
  }
  .balance {
    overflow-x: auto;
  }
  table {
    width: 100%;
    text-align: left;
    border-collapse: collapse;
  }
  caption {
    padding: 16px 0 6px;
    font-weight: 600;
    text-align: left;
  }
  th,
  td {
    padding: 4px 10px;
    border-bottom: 1px solid #262c38;
  }
  small {
    display: block;
  }
  p,
  thead {
    color: #b4becf;
  }
  .warning,
  .mismatch,
  [role="alert"] {
    background: #382a1d;
  }
  .warning,
  b,
  [role="alert"] {
    color: #fcd38b;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .row {
    scroll-margin-top: 10rem;
    border-bottom: 1px solid #222834;
  }
  .line {
    display: flex;
    gap: 10px;
    padding: 4px 8px;
    font: 13px/1.6 monospace;
  }
  .line:last-child {
    border-left: 1px solid #323b4d;
  }
  .line a {
    min-width: 3ch;
    text-align: right;
    text-decoration: none;
  }
  .line code {
    tab-size: 2;
    white-space: pre-wrap;
  }
  b {
    grid-column: 1 / -1;
    padding: 3px 8px;
    font-size: 12px;
  }
  .row:target,
  .active {
    outline: 2px solid #60a5fa;
    outline-offset: -2px;
  }
  @media (max-width: 700px) {
    section {
      gap: 4px;
    }
    label {
      margin-left: 0;
    }
    .line {
      gap: 4px;
      padding: 4px;
      font-size: 12px;
    }
  }
</style>
