<script lang="ts">
  import { onMount } from "svelte"
  import {
    buildComparePageSearch,
    buildMirrorPaneUrl,
    OFFICIAL_COMPARE_SITES,
    sanitizePageSlug,
    sanitizeSiteUnix,
    type ParallelCompareParams
  } from "$lib/translate-compare"

  export let data: {
    params: ParallelCompareParams
    origin: string
    sourceUrl: string
    targetUrl: string
    sourcePaneUrl: string
    targetPaneUrl: string
  }

  let sourceSite = data.params.sourceSite
  let sourceSlug = data.params.sourceSlug
  let targetSite = data.params.targetSite
  let targetSlug = data.params.targetSlug
  let offset: number | null = data.params.offset
  let layout: ParallelCompareParams["layout"] = data.params.layout

  let draftSourceSite = sourceSite
  let draftSourceSlug = sourceSlug
  let draftTargetSite = targetSite
  let draftTargetSlug = targetSlug

  let syncScroll = true
  let reloadTick = 0
  let splitPercent = 50
  let isDragging = false
  let scrollPercent = 0
  let sourceTitle = ""
  let targetTitle = ""
  let sourceReady = false
  let targetReady = false

  let gridEl: HTMLElement | null = null
  let sourceFrame: HTMLIFrameElement | null = null
  let targetFrame: HTMLIFrameElement | null = null

  $: activeParams = {
    sourceSite,
    sourceSlug,
    targetSite,
    targetSlug,
    offset,
    layout
  } satisfies ParallelCompareParams

  $: sourceUrl = buildMirrorPaneUrl(data.origin, sourceSite, sourceSlug, { offset })
  $: targetUrl = buildMirrorPaneUrl(data.origin, targetSite, targetSlug, { offset })
  $: sourcePaneUrl = withReload(
    buildMirrorPaneUrl(data.origin, sourceSite, sourceSlug, {
      offset,
      comparePane: true
    }),
    reloadTick
  )
  $: targetPaneUrl = withReload(
    buildMirrorPaneUrl(data.origin, targetSite, targetSlug, {
      offset,
      comparePane: true
    }),
    reloadTick
  )

  function withReload(url: string, tick: number): string {
    if (tick === 0) return url
    const u = new URL(url)
    u.searchParams.set("_r", String(tick))
    return u.toString()
  }

  function syncBrowserUrl() {
    if (typeof window === "undefined") return
    const nextSearch = buildComparePageSearch(activeParams)
    if (window.location.search !== nextSearch) {
      window.history.replaceState(null, "", `${window.location.pathname}${nextSearch}`)
    }
  }

  function applySelection() {
    sourceSite = sanitizeSiteUnix(draftSourceSite, sourceSite)
    sourceSlug = sanitizePageSlug(draftSourceSlug, sourceSlug)
    targetSite = sanitizeSiteUnix(draftTargetSite, targetSite)
    targetSlug = sanitizePageSlug(draftTargetSlug, targetSlug)
    draftSourceSite = sourceSite
    draftSourceSlug = sourceSlug
    draftTargetSite = targetSite
    draftTargetSlug = targetSlug
    sourceReady = false
    targetReady = false
    syncBrowserUrl()
  }

  function swapPanes() {
    ;[sourceSite, targetSite] = [targetSite, sourceSite]
    ;[sourceSlug, targetSlug] = [targetSlug, sourceSlug]
    draftSourceSite = sourceSite
    draftSourceSlug = sourceSlug
    draftTargetSite = targetSite
    draftTargetSlug = targetSlug
    sourceReady = false
    targetReady = false
    syncBrowserUrl()
  }

  function setOffset(next: number | null) {
    offset = next !== null ? Math.max(0, Math.min(99, next)) : null
    sourceReady = false
    targetReady = false
    syncBrowserUrl()
  }

  function stepOffset(delta: number) {
    if (offset === null) {
      setOffset(delta > 0 ? 1 : 0)
    } else if (offset + delta < 0) {
      setOffset(null)
    } else {
      setOffset(offset + delta)
    }
  }

  function reloadPanes() {
    sourceReady = false
    targetReady = false
    reloadTick += 1
  }

  function startDividerDrag(event: PointerEvent) {
    if (layout !== "side-by-side") return
    isDragging = true
    ;(event.currentTarget as HTMLElement | null)?.setPointerCapture?.(event.pointerId)
  }

  function moveDividerDrag(event: PointerEvent) {
    if (!isDragging || !gridEl) return
    const rect = gridEl.getBoundingClientRect()
    if (rect.width <= 0) return
    const next = ((event.clientX - rect.left) / rect.width) * 100
    splitPercent = Math.round(Math.min(80, Math.max(20, next)) * 10) / 10
  }

  function endDividerDrag() {
    isDragging = false
  }

  function resetDivider() {
    splitPercent = 50
  }

  function isLoopbackOrigin(origin: string): boolean {
    try {
      const { hostname } = new URL(origin)
      return hostname === "localhost" || hostname.endsWith(".localhost")
    } catch {
      return false
    }
  }

  function forwardScroll(target: HTMLIFrameElement | null, ratio: number) {
    if (!target?.contentWindow) return
    try {
      target.contentWindow.postMessage({ type: "wj-compare-scroll-to", ratio }, "*")
    } catch {
      // Ignore detached frames.
    }
  }

  onMount(() => {
    const onMessage = (event: MessageEvent) => {
      if (!isLoopbackOrigin(event.origin)) return
      const msg = event.data
      if (!msg || typeof msg !== "object") return

      const isFromSource = Boolean(
        sourceFrame?.contentWindow && event.source === sourceFrame.contentWindow
      )
      const isFromTarget = Boolean(
        targetFrame?.contentWindow && event.source === targetFrame.contentWindow
      )
      if (!isFromSource && !isFromTarget) return

      if (msg.type === "wj-compare-ready") {
        if (isFromSource) {
          sourceReady = true
          if (typeof msg.title === "string") sourceTitle = msg.title
        } else {
          targetReady = true
          if (typeof msg.title === "string") targetTitle = msg.title
        }
      } else if (msg.type === "wj-compare-scroll" && typeof msg.ratio === "number") {
        scrollPercent = Math.round(Math.min(1, Math.max(0, msg.ratio)) * 100)
        if (!syncScroll) return
        if (isFromSource) {
          forwardScroll(targetFrame, msg.ratio)
        } else if (isFromTarget) {
          forwardScroll(sourceFrame, msg.ratio)
        }
      }
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.altKey) return
      if (event.key.toLowerCase() === "r") {
        event.preventDefault()
        reloadPanes()
      } else if (event.key.toLowerCase() === "s") {
        event.preventDefault()
        syncScroll = !syncScroll
      } else if (event.key === "[") {
        event.preventDefault()
        stepOffset(-1)
      } else if (event.key === "]") {
        event.preventDefault()
        stepOffset(1)
      }
    }

    window.addEventListener("message", onMessage)
    window.addEventListener("keydown", onKeyDown)
    return () => {
      window.removeEventListener("message", onMessage)
      window.removeEventListener("keydown", onKeyDown)
    }
  })
</script>

<svelte:head>
  <title>
    Parallel View — {sourceSlug}{offset !== null ? ` (offset ${offset})` : ""}
  </title>
</svelte:head>

<datalist id="wj-compare-sites">
  {#each OFFICIAL_COMPARE_SITES as site (site.unix)}
    <option value={site.unix}>{site.label}</option>
  {/each}
</datalist>

<div class="wj-compare-shell">
  <header class="wj-compare-toolbar">
    <form class="wj-compare-selector" on:submit|preventDefault={applySelection}>
      <strong class="wj-brand">Parallel View</strong>
      <input
        class="wj-input wj-input-site"
        list="wj-compare-sites"
        bind:value={draftSourceSite}
        aria-label="Source site"
        placeholder="scp-wiki"
      />
      <span class="wj-sep">/</span>
      <input
        class="wj-input wj-input-slug"
        bind:value={draftSourceSlug}
        aria-label="Source slug"
        placeholder="scp-8980"
      />
      <button
        type="button"
        class="wj-btn wj-btn-icon"
        title="Swap source and translation panes"
        on:click={swapPanes}
      >
        ⇄
      </button>
      <input
        class="wj-input wj-input-site"
        list="wj-compare-sites"
        bind:value={draftTargetSite}
        aria-label="Target site"
        placeholder="scpaiueouiuiuiui"
      />
      <span class="wj-sep">/</span>
      <input
        class="wj-input wj-input-slug"
        bind:value={draftTargetSlug}
        aria-label="Target slug"
        placeholder="scp-8980"
      />
      <button type="submit" class="wj-btn wj-btn-primary">Load</button>
    </form>

    <div class="wj-compare-controls">
      <div class="wj-offset-group" role="group" aria-label="ListPages fragment offset">
        <span class="wj-control-label">Offset</span>
        <button
          type="button"
          class="wj-btn"
          class:wj-btn-active={offset === null}
          on:click={() => setOffset(null)}
        >
          Off
        </button>
        <button
          type="button"
          class="wj-btn"
          class:wj-btn-active={offset === 0}
          on:click={() => setOffset(0)}
        >
          0
        </button>
        <button
          type="button"
          class="wj-btn"
          class:wj-btn-active={offset === 1}
          on:click={() => setOffset(1)}
        >
          1
        </button>
        <button
          type="button"
          class="wj-btn"
          title="Previous offset (Alt+[)"
          on:click={() => stepOffset(-1)}
        >
          −
        </button>
        <button
          type="button"
          class="wj-btn"
          title="Next offset (Alt+])"
          on:click={() => stepOffset(1)}
        >
          +
        </button>
        {#if offset !== null && offset > 1}
          <span class="wj-badge">{offset}</span>
        {/if}
      </div>

      <label class="wj-toggle" title="Toggle synchronized scrolling (Alt+S)">
        <input type="checkbox" bind:checked={syncScroll} />
        Sync scroll
        <span class="wj-scroll-pct">{scrollPercent}%</span>
      </label>

      <select
        class="wj-select"
        bind:value={layout}
        on:change={syncBrowserUrl}
        aria-label="Layout"
      >
        <option value="side-by-side">Side by side</option>
        <option value="stacked">Stacked</option>
        <option value="source-only">Original only</option>
        <option value="target-only">Translated only</option>
      </select>

      <button
        type="button"
        class="wj-btn"
        title="Reload both panes (Alt+R)"
        on:click={reloadPanes}
      >
        Reload
      </button>
    </div>
  </header>

  <main
    bind:this={gridEl}
    class="wj-compare-grid wj-layout-{layout}"
    class:wj-dragging={isDragging}
    style={layout === "side-by-side"
      ? `grid-template-columns: ${splitPercent}% 6px 1fr;`
      : undefined}
  >
    {#if layout !== "target-only"}
      <section class="wj-compare-pane">
        <div class="wj-pane-header">
          <span class="wj-pane-label">
            <span class="wj-status-dot" class:wj-status-ready={sourceReady}></span>
            <strong>Original</strong>
            <code>
              {sourceSite}/{sourceSlug}{offset !== null ? `/offset/${offset}` : ""}
            </code>
            {#if sourceTitle}
              <span class="wj-pane-title">— {sourceTitle}</span>
            {/if}
          </span>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
          <a href={sourceUrl} target="_blank" rel="noopener noreferrer">Open ↗</a>
        </div>
        <iframe bind:this={sourceFrame} title="Original page" src={sourcePaneUrl}
        ></iframe>
      </section>
    {/if}

    {#if layout === "side-by-side"}
      <div
        class="wj-divider"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize comparison panes (double-click to reset)"
        title="Drag to resize panes; double-click to reset to 50/50"
        on:pointerdown={startDividerDrag}
        on:pointermove={moveDividerDrag}
        on:pointerup={endDividerDrag}
        on:pointercancel={endDividerDrag}
        on:dblclick={resetDivider}
      ></div>
    {/if}

    {#if layout !== "source-only"}
      <section class="wj-compare-pane">
        <div class="wj-pane-header">
          <span class="wj-pane-label">
            <span class="wj-status-dot" class:wj-status-ready={targetReady}></span>
            <strong>Translation</strong>
            <code>
              {targetSite}/{targetSlug}{offset !== null ? `/offset/${offset}` : ""}
            </code>
            {#if targetTitle}
              <span class="wj-pane-title">— {targetTitle}</span>
            {/if}
          </span>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
          <a href={targetUrl} target="_blank" rel="noopener noreferrer">Open ↗</a>
        </div>
        <iframe bind:this={targetFrame} title="Translated page" src={targetPaneUrl}
        ></iframe>
      </section>
    {/if}
  </main>
</div>

<style>
  .wj-compare-shell {
    display: flex;
    flex-direction: column;
    height: 100vh;
    font-family:
      system-ui,
      -apple-system,
      sans-serif;
    color: #e6e8ec;
    background: #11141a;
  }
  .wj-compare-toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    justify-content: space-between;
    padding: 8px 12px;
    font-size: 13px;
    background: #151922;
    border-bottom: 1px solid #262c38;
  }
  .wj-compare-selector {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .wj-brand {
    margin-right: 4px;
    color: #f3f6fb;
    white-space: nowrap;
  }
  .wj-sep {
    color: #6b7688;
  }
  .wj-input,
  .wj-select,
  .wj-btn {
    padding: 4px 8px;
    font-size: 12px;
    color: #e6e8ec;
    background: #1d2330;
    border: 1px solid #323b4d;
    border-radius: 4px;
  }
  .wj-input-site {
    width: 132px;
  }
  .wj-input-slug {
    width: 118px;
  }
  .wj-btn {
    cursor: pointer;
  }
  .wj-btn:hover {
    background: #273042;
  }
  .wj-btn-primary {
    color: #fff;
    background: #2563eb;
    border-color: #3b82f6;
  }
  .wj-btn-primary:hover {
    background: #1d4ed8;
  }
  .wj-btn-active {
    color: #fff;
    background: #2e4b7a;
    border-color: #60a5fa;
  }
  .wj-btn-icon {
    padding: 4px 7px;
  }
  .wj-compare-controls {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
  }
  .wj-offset-group {
    display: flex;
    gap: 4px;
    align-items: center;
  }
  .wj-control-label {
    margin-right: 2px;
    font-size: 12px;
    color: #9aa6b8;
  }
  .wj-badge {
    padding: 2px 6px;
    font-size: 11px;
    background: #2e4b7a;
    border-radius: 999px;
  }
  .wj-toggle {
    display: flex;
    gap: 5px;
    align-items: center;
    font-size: 12px;
    cursor: pointer;
    user-select: none;
  }
  .wj-scroll-pct {
    min-width: 32px;
    font-variant-numeric: tabular-nums;
    color: #9aa6b8;
  }
  .wj-compare-grid {
    display: grid;
    flex: 1;
    min-height: 0;
  }
  .wj-dragging iframe {
    pointer-events: none;
  }
  .wj-layout-side-by-side {
    grid-template-columns: 50% 6px 1fr;
  }
  .wj-layout-stacked {
    grid-template-rows: 1fr 1fr;
  }
  .wj-layout-source-only,
  .wj-layout-target-only {
    grid-template-columns: 1fr;
  }
  .wj-divider {
    cursor: col-resize;
    background: #262c38;
    transition: background 0.15s ease;
  }
  .wj-divider:hover {
    background: #3b82f6;
  }
  .wj-compare-pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .wj-pane-header {
    display: flex;
    gap: 8px;
    align-items: center;
    justify-content: space-between;
    padding: 6px 10px;
    font-size: 12px;
    background: #181c24;
    border-bottom: 1px solid #262c38;
  }
  .wj-pane-header a {
    color: #7cb3ff;
    white-space: nowrap;
    text-decoration: none;
  }
  .wj-pane-header a:hover {
    text-decoration: underline;
  }
  .wj-pane-label {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
    overflow: hidden;
  }
  .wj-pane-label code {
    color: #b7c4d8;
  }
  .wj-pane-title {
    overflow: hidden;
    text-overflow: ellipsis;
    color: #8b96a9;
    white-space: nowrap;
  }
  .wj-status-dot {
    flex-shrink: 0;
    width: 7px;
    height: 7px;
    background: #64748b;
    border-radius: 50%;
  }
  .wj-status-ready {
    background: #22c55e;
  }
  iframe {
    flex: 1;
    width: 100%;
    background: #fff;
    border: 0;
  }
</style>
