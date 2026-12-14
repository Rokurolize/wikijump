<script lang="ts">
  import type { ParallelCompareParams } from "$lib/translate-compare"

  export let data: {
    params: ParallelCompareParams
    sourceUrl: string
    targetUrl: string
  }

  let layout: ParallelCompareParams["layout"] = data.params.layout
  let syncScroll = true
  let reloadTick = 0
  let sourceFrame: HTMLIFrameElement | null = null
  let targetFrame: HTMLIFrameElement | null = null
  let syncing = false

  function withReload(url: string): string {
    if (reloadTick === 0) return url
    const u = new URL(url)
    u.searchParams.set("_r", String(reloadTick))
    return u.toString()
  }

  function bindScrollSync(from: HTMLIFrameElement | null, to: HTMLIFrameElement | null) {
    if (!from || !to) return
    try {
      const fromWin = from.contentWindow
      const toWin = to.contentWindow
      if (!fromWin || !toWin) return
      fromWin.addEventListener("scroll", () => {
        if (!syncScroll || syncing) return
        const maxFrom = Math.max(
          1,
          fromWin.document.documentElement.scrollHeight - fromWin.innerHeight
        )
        const maxTo = Math.max(
          1,
          toWin.document.documentElement.scrollHeight - toWin.innerHeight
        )
        const ratio = fromWin.scrollY / maxFrom
        syncing = true
        toWin.scrollTo({ top: ratio * maxTo, behavior: "instant" as ScrollBehavior })
        requestAnimationFrame(() => {
          syncing = false
        })
      })
    } catch {
      // Cross-origin frame: scroll sync is best-effort only.
    }
  }
</script>

<svelte:head>
  <title>Parallel Translation View — {data.params.sourceSlug}</title>
</svelte:head>

<div class="wj-compare-shell">
  <header class="wj-compare-toolbar">
    <div class="wj-compare-title">
      <strong>Parallel View</strong>
      <span>{data.params.sourceSite}/{data.params.sourceSlug}</span>
      <span>→</span>
      <span>{data.params.targetSite}/{data.params.targetSlug}</span>
    </div>
    <div class="wj-compare-controls">
      <label><input type="checkbox" bind:checked={syncScroll} /> Sync scroll</label>
      <select bind:value={layout} aria-label="Layout">
        <option value="side-by-side">Side by side</option>
        <option value="stacked">Stacked</option>
        <option value="target-only">Translated only</option>
      </select>
      <button type="button" on:click={() => (reloadTick += 1)}>Reload</button>
    </div>
  </header>

  <main class="wj-compare-grid wj-layout-{layout}">
    {#if layout !== "target-only"}
      <section class="wj-compare-pane">
        <div class="wj-pane-header">
          <span>Original ({data.params.sourceSite}/{data.params.sourceSlug})</span>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
          <a href={data.sourceUrl} target="_blank" rel="noopener noreferrer">Open</a>
        </div>
        <iframe
          bind:this={sourceFrame}
          title="Original page"
          src={withReload(data.sourceUrl)}
          on:load={() => bindScrollSync(sourceFrame, targetFrame)}
        ></iframe>
      </section>
    {/if}

    <section class="wj-compare-pane">
      <div class="wj-pane-header">
        <span>Translation ({data.params.targetSite}/{data.params.targetSlug})</span>
        <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
        <a href={data.targetUrl} target="_blank" rel="noopener noreferrer">Open</a>
      </div>
      <iframe
        bind:this={targetFrame}
        title="Translated page"
        src={withReload(data.targetUrl)}
        on:load={() => bindScrollSync(targetFrame, sourceFrame)}
      ></iframe>
    </section>
  </main>
</div>

<style>
  .wj-compare-shell {
    display: flex;
    flex-direction: column;
    height: 100vh;
    color: #e6e8ec;
    background: #11141a;
  }
  .wj-compare-toolbar {
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
    padding: 8px 14px;
    font-size: 13px;
    border-bottom: 1px solid #262c38;
  }
  .wj-compare-title {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .wj-compare-controls {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .wj-compare-grid {
    display: grid;
    flex: 1;
    min-height: 0;
  }
  .wj-layout-side-by-side {
    grid-template-columns: 1fr 1fr;
  }
  .wj-layout-stacked {
    grid-template-rows: 1fr 1fr;
  }
  .wj-layout-target-only {
    grid-template-columns: 1fr;
  }
  .wj-compare-pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid #262c38;
  }
  .wj-pane-header {
    display: flex;
    justify-content: space-between;
    padding: 6px 10px;
    font-size: 12px;
    background: #181c24;
    border-bottom: 1px solid #262c38;
  }
  iframe {
    flex: 1;
    width: 100%;
    background: #fff;
    border: 0;
  }
</style>
