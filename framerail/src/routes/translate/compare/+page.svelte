<script lang="ts">
  import { onMount } from "svelte"
  import {
    buildComparePageSearch,
    buildMirrorPaneUrl,
    COMPARE_ZOOM_OPTIONS,
    OFFICIAL_COMPARE_SITES,
    sanitizePageSlug,
    sanitizeSiteUnix,
    type CompareZoom,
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
  let focus: boolean = data.params.focus
  let zoom: CompareZoom = data.params.zoom
  let showSelector = false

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
    layout,
    focus,
    zoom
  } satisfies ParallelCompareParams

  const initialFocus = data.params.focus
  const initialZoom = data.params.zoom

  $: sourceUrl = buildMirrorPaneUrl(data.origin, sourceSite, sourceSlug, { offset })
  $: targetUrl = buildMirrorPaneUrl(data.origin, targetSite, targetSlug, { offset })
  $: sourcePaneUrl = withReload(
    buildMirrorPaneUrl(data.origin, sourceSite, sourceSlug, {
      offset,
      comparePane: true,
      focus: initialFocus,
      zoom: initialZoom
    }),
    reloadTick
  )
  $: targetPaneUrl = withReload(
    buildMirrorPaneUrl(data.origin, targetSite, targetSlug, {
      offset,
      comparePane: true,
      focus: initialFocus,
      zoom: initialZoom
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
    showSelector = false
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

  function sendDisplayToFrame(frame: HTMLIFrameElement | null) {
    if (!frame?.contentWindow) return
    try {
      frame.contentWindow.postMessage({ type: "wj-compare-display", focus, zoom }, "*")
    } catch {
      // Ignore detached frames.
    }
  }

  function setFocusMode(next: boolean) {
    focus = next
    sendDisplayToFrame(sourceFrame)
    sendDisplayToFrame(targetFrame)
    syncBrowserUrl()
  }

  function handleZoomChange() {
    sendDisplayToFrame(sourceFrame)
    sendDisplayToFrame(targetFrame)
    syncBrowserUrl()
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
          sendDisplayToFrame(sourceFrame)
        } else {
          targetReady = true
          if (typeof msg.title === "string") targetTitle = msg.title
          sendDisplayToFrame(targetFrame)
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
      } else if (event.key.toLowerCase() === "f") {
        event.preventDefault()
        setFocusMode(!focus)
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
    <div class="wj-toolbar-left">
      <button
        type="button"
        class="wj-btn wj-page-pill"
        class:wj-btn-active={showSelector}
        aria-expanded={showSelector}
        title="Change compared sites and slugs"
        on:click={() => (showSelector = !showSelector)}
      >
        <span class="wj-pill-pair">
          <code>{sourceSite}/{sourceSlug}</code>
          <span class="wj-sep">vs</span>
          <code>{targetSite}/{targetSlug}</code>
        </span>
        <span class="wj-caret">{showSelector ? "▴" : "▾"}</span>
      </button>
      <button
        type="button"
        class="wj-btn wj-btn-icon"
        title="Swap source and translation panes"
        on:click={swapPanes}
      >
        ⇄
      </button>
    </div>

    <div class="wj-compare-controls">
      <div class="wj-segmented" role="group" aria-label="Reading mode (Alt+F)">
        <button
          type="button"
          class="wj-btn"
          class:wj-btn-active={focus}
          title="Hide wiki header, sidebar, and footer to maximize reading width (Alt+F)"
          on:click={() => setFocusMode(true)}
        >
          Focus
        </button>
        <button
          type="button"
          class="wj-btn"
          class:wj-btn-active={!focus}
          title="Show full Wikidot chrome (header, sidebar, footer) (Alt+F)"
          on:click={() => setFocusMode(false)}
        >
          Full page
        </button>
      </div>

      <select
        class="wj-select"
        bind:value={zoom}
        on:change={handleZoomChange}
        aria-label="Pane zoom"
        title="Scale content inside both panes"
      >
        {#each COMPARE_ZOOM_OPTIONS as option (option)}
          <option value={option}>{option}%</option>
        {/each}
      </select>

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

  {#if showSelector}
    <form class="wj-selector-drawer" on:submit|preventDefault={applySelection}>
      <label class="wj-drawer-field">
        <span>Original</span>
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
      </label>
      <label class="wj-drawer-field">
        <span>Translation</span>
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
      </label>
      <button type="submit" class="wj-btn wj-btn-primary">Load</button>
    </form>
  {/if}

  <main
    bind:this={gridEl}
    class="wj-compare-grid wj-layout-{layout}"
    class:wj-dragging={isDragging}
    style={layout === "side-by-side"
      ? `grid-template-columns: minmax(0, calc(${splitPercent}% - 3px)) 6px minmax(0, 1fr);`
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
  :global(html),
  :global(body) {
    height: 100%;
    padding: 0;
    margin: 0;
    overflow: hidden;
  }
  .wj-compare-shell {
    display: flex;
    flex-direction: column;
    width: 100vw;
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
    gap: 8px;
    align-items: center;
    justify-content: space-between;
    padding: 5px 10px;
    font-size: 12px;
    background: #151922;
    border-bottom: 1px solid #262c38;
  }
  .wj-toolbar-left {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
  }
  .wj-page-pill {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    max-width: 420px;
    overflow: hidden;
    white-space: nowrap;
  }
  .wj-pill-pair {
    display: inline-flex;
    gap: 5px;
    align-items: center;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .wj-pill-pair code {
    font-size: 11px;
    color: #dbe4f3;
  }
  .wj-caret {
    font-size: 10px;
    color: #9aa6b8;
  }
  .wj-selector-drawer {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    padding: 6px 10px;
    font-size: 12px;
    background: #181d28;
    border-bottom: 1px solid #262c38;
  }
  .wj-drawer-field {
    display: inline-flex;
    gap: 5px;
    align-items: center;
    color: #9aa6b8;
  }
  .wj-segmented {
    display: inline-flex;
    gap: 2px;
    align-items: center;
  }
  .wj-sep {
    color: #6b7688;
  }
  .wj-input,
  .wj-select,
  .wj-btn {
    padding: 3px 7px;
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
    min-width: 0;
    min-height: 0;
  }
  .wj-dragging iframe {
    pointer-events: none;
  }
  .wj-layout-side-by-side {
    grid-template-columns: minmax(0, calc(50% - 3px)) 6px minmax(0, 1fr);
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
    min-width: 0;
    min-height: 0;
  }
  .wj-pane-header {
    display: flex;
    gap: 8px;
    align-items: center;
    justify-content: space-between;
    padding: 3px 10px;
    font-size: 11px;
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
