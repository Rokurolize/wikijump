<script lang="ts">
  import { resolve } from "$app/paths"
  import { onMount, untrack } from "svelte"
  import {
    buildComparePageHash,
    buildSourceDiffUrl,
    buildComparePageSearch,
    buildMirrorPaneUrl,
    COMPARE_ZOOM_OPTIONS,
    compareShortcut,
    stepCompareOffset,
    swapComparePanes,
    OFFICIAL_COMPARE_SITES,
    parseParallelCompareParams,
    sanitizeFragment,
    sanitizeOffset,
    sanitizePageSlug,
    sanitizeSiteUnix,
    type CompareNavigationTarget,
    type CompareZoom,
    type ParallelCompareParams
  } from "$lib/translate-compare"

  let {
    data
  }: {
    data: {
      params: ParallelCompareParams
      origin: string
    }
  } = $props()

  const initial = untrack(() => data.params)

  let sourceSite = $state(initial.sourceSite)
  let sourceSlug = $state(initial.sourceSlug)
  let targetSite = $state(initial.targetSite)
  let targetSlug = $state(initial.targetSlug)
  let offset: number | null = $state(initial.offset)
  let fragment: string | null = $state(initial.fragment)
  let layout: ParallelCompareParams["layout"] = $state(initial.layout)
  let focus: boolean = $state(initial.focus)
  let zoom: CompareZoom = $state(initial.zoom)
  let showSelector = $state(false)

  let draftSourceSite = $state(initial.sourceSite)
  let draftSourceSlug = $state(initial.sourceSlug)
  let draftTargetSite = $state(initial.targetSite)
  let draftTargetSlug = $state(initial.targetSlug)

  let syncControls = $state(initial.syncControls)
  let syncScroll = $state(true)
  let reloadTick = $state(0)
  let splitPercent = $state(50)
  let isDragging = $state(false)
  let scrollPercent = $state(0)
  let sourceTitle = $state("")
  let targetTitle = $state("")
  let sourceReady = $state(false)
  let targetReady = $state(false)
  let paneUrlFocus = $state(initial.focus)
  let paneUrlZoom = $state(initial.zoom)
  let historyIndex = 0
  let historyMaxIndex = 0
  let canGoBack = $state(false)
  let canGoForward = $state(false)

  let gridEl: HTMLElement | null = null
  let sourceFrame: HTMLIFrameElement | null = $state(null)
  let targetFrame: HTMLIFrameElement | null = $state(null)

  let offsetDraft = $derived(offset === null ? "" : String(offset))
  let fragmentDraft = $derived(fragment ?? "")

  const sourceUrl = $derived(
    buildMirrorPaneUrl(data.origin, sourceSite, sourceSlug, {
      offset,
      fragment
    })
  )
  const targetUrl = $derived(
    buildMirrorPaneUrl(data.origin, targetSite, targetSlug, {
      offset,
      fragment
    })
  )
  const sourcePaneUrl = $derived(
    withReload(
      buildMirrorPaneUrl(data.origin, sourceSite, sourceSlug, {
        offset,
        comparePane: true,
        focus: paneUrlFocus,
        zoom: paneUrlZoom
      }),
      reloadTick
    )
  )
  const targetPaneUrl = $derived(
    withReload(
      buildMirrorPaneUrl(data.origin, targetSite, targetSlug, {
        offset,
        comparePane: true,
        focus: paneUrlFocus,
        zoom: paneUrlZoom
      }),
      reloadTick
    )
  )

  function currentParams(): ParallelCompareParams {
    return {
      sourceSite,
      sourceSlug,
      targetSite,
      targetSlug,
      offset,
      fragment,
      layout,
      focus,
      syncControls,
      zoom
    }
  }

  function withReload(url: string, tick: number): string {
    if (tick === 0) return url
    const u = new URL(url)
    u.searchParams.set("_r", String(tick))
    return u.toString()
  }

  function updateHistoryFlags() {
    canGoBack = historyIndex > 0
    canGoForward = historyIndex < historyMaxIndex
  }

  function syncBrowserUrl(mode: "replace" | "push" = "replace") {
    if (typeof window === "undefined") return
    const nextSearch = buildComparePageSearch(currentParams())
    const nextHash = buildComparePageHash(fragment)
    const nextUrl = `${window.location.pathname}${nextSearch}${nextHash}`
    const currentUrl = `${window.location.pathname}${window.location.search}${window.location.hash}`
    if (mode === "push") {
      if (currentUrl === nextUrl) return
      historyIndex += 1
      historyMaxIndex = historyIndex
      window.history.pushState(
        { wjCompareIndex: historyIndex, wjCompareMaxIndex: historyMaxIndex },
        "",
        nextUrl
      )
      updateHistoryFlags()
      return
    }
    if (currentUrl === nextUrl) return
    const existingState =
      window.history.state && typeof window.history.state === "object"
        ? window.history.state
        : {}
    window.history.replaceState(
      {
        ...existingState,
        wjCompareIndex: historyIndex,
        wjCompareMaxIndex: historyMaxIndex
      },
      "",
      nextUrl
    )
    updateHistoryFlags()
  }

  function goBack() {
    if (!canGoBack || typeof window === "undefined") return
    window.history.back()
  }

  function goForward() {
    if (!canGoForward || typeof window === "undefined") return
    window.history.forward()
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
    paneUrlFocus = focus
    paneUrlZoom = zoom
    scrollPercent = 0
    showSelector = false
    syncBrowserUrl()
  }

  function swapPanes() {
    if (sourceSite === targetSite && sourceSlug === targetSlug) return
    applyLocationState(swapComparePanes(currentParams()))
    syncBrowserUrl()
  }

  let copyStatus = $state("")
  let copyTimer: number | undefined

  async function copyLink() {
    const url = window.location.href
    try {
      await navigator.clipboard.writeText(url)
      copyStatus = "Copied"
    } catch {
      copyStatus = "Copy failed — use address bar"
    }
    window.clearTimeout(copyTimer)
    copyTimer = window.setTimeout(() => (copyStatus = ""), 2000)
  }

  function navigateCompare(target: CompareNavigationTarget) {
    const nextOffset =
      target.offset === null ? null : Math.max(0, Math.min(99, Math.trunc(target.offset)))
    const nextFragment = sanitizeFragment(target.fragment)
    const offsetChanged = nextOffset !== offset
    const fragmentChanged = nextFragment !== fragment
    if (!offsetChanged && !fragmentChanged) {
      if (nextFragment) sendFragmentToFrames(nextFragment)
      return
    }
    if (offsetChanged) {
      sourceReady = false
      targetReady = false
      scrollPercent = 0
      paneUrlFocus = focus
      paneUrlZoom = zoom
    }
    offset = nextOffset
    fragment = nextFragment
    syncBrowserUrl("push")
    if (!offsetChanged) {
      sendFragmentToFrames(fragment)
    }
  }

  function setOffset(next: number | null) {
    navigateCompare({
      offset: next === null ? null : Math.max(0, Math.min(99, next)),
      fragment: null
    })
  }

  function stepOffset(delta: -1 | 1) {
    const next = stepCompareOffset(offset, delta)
    if (next !== offset) setOffset(next)
  }

  function applyOffsetDraft() {
    const cleaned = `${offsetDraft}`.trim()
    if (!cleaned) {
      setOffset(null)
      return
    }
    const parsed = sanitizeOffset(cleaned)
    if (parsed === null) {
      offsetDraft = offset === null ? "" : String(offset)
      return
    }
    setOffset(parsed)
  }

  function applyFragmentDraft() {
    navigateCompare({
      offset,
      fragment: sanitizeFragment(fragmentDraft)
    })
  }

  function clearFragment() {
    navigateCompare({ offset, fragment: null })
  }

  function reloadPanes() {
    sourceReady = false
    targetReady = false
    paneUrlFocus = focus
    paneUrlZoom = zoom
    scrollPercent = 0
    reloadTick += 1
  }

  function sendDisplayToFrame(frame: HTMLIFrameElement | null) {
    if (!frame?.contentWindow) return
    try {
      frame.contentWindow.postMessage(
        { type: "wj-compare-display", focus, zoom, syncControls },
        "*"
      )
    } catch {
      // Ignore detached frames.
    }
  }

  function sendFragmentToFrame(
    frame: HTMLIFrameElement | null,
    nextFragment: string | null = fragment
  ) {
    if (!frame?.contentWindow) return
    try {
      frame.contentWindow.postMessage(
        { type: "wj-compare-fragment", fragment: nextFragment },
        "*"
      )
    } catch {
      // Ignore detached frames.
    }
  }

  function sendFragmentToFrames(nextFragment: string | null = fragment) {
    sendFragmentToFrame(sourceFrame, nextFragment)
    sendFragmentToFrame(targetFrame, nextFragment)
  }

  function setFocusMode(next: boolean) {
    focus = next
    handleDisplayChange()
  }

  function handleDisplayChange() {
    sendDisplayToFrame(sourceFrame)
    sendDisplayToFrame(targetFrame)
    syncBrowserUrl()
  }

  function handleLayoutChange() {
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

  function applyLocationState(next: ParallelCompareParams) {
    const reloadNeeded =
      next.sourceSite !== sourceSite ||
      next.sourceSlug !== sourceSlug ||
      next.targetSite !== targetSite ||
      next.targetSlug !== targetSlug ||
      next.offset !== offset
    const fragmentChanged = next.fragment !== fragment
    const controlsChanged = next.syncControls !== syncControls
    const focusChanged = next.focus !== focus
    const zoomChanged = next.zoom !== zoom

    sourceSite = next.sourceSite
    sourceSlug = next.sourceSlug
    targetSite = next.targetSite
    targetSlug = next.targetSlug
    offset = next.offset
    fragment = next.fragment
    layout = next.layout
    syncControls = next.syncControls
    focus = next.focus
    zoom = next.zoom
    draftSourceSite = sourceSite
    draftSourceSlug = sourceSlug
    draftTargetSite = targetSite
    draftTargetSlug = targetSlug
    offsetDraft = offset === null ? "" : String(offset)
    fragmentDraft = fragment ?? ""

    if (reloadNeeded) {
      sourceTitle = ""
      targetTitle = ""
      sourceReady = false
      targetReady = false
      scrollPercent = 0
      paneUrlFocus = focus
      paneUrlZoom = zoom
      return
    }
    if (focusChanged || zoomChanged || controlsChanged) {
      sendDisplayToFrame(sourceFrame)
      sendDisplayToFrame(targetFrame)
    }
    if (fragmentChanged) {
      sendFragmentToFrames(fragment)
    }
  }

  function readLocationParams(): ParallelCompareParams {
    const url = new URL(window.location.href)
    return parseParallelCompareParams(url.searchParams, url.hash)
  }

  function handlePopState(event: PopStateEvent) {
    const state = event.state
    if (
      state &&
      typeof state === "object" &&
      typeof state.wjCompareIndex === "number" &&
      Number.isInteger(state.wjCompareIndex) &&
      state.wjCompareIndex >= 0
    ) {
      historyIndex = state.wjCompareIndex
    } else {
      historyIndex = 0
    }
    if (
      state &&
      typeof state === "object" &&
      typeof state.wjCompareMaxIndex === "number" &&
      Number.isInteger(state.wjCompareMaxIndex) &&
      state.wjCompareMaxIndex > historyMaxIndex
    ) {
      historyMaxIndex = state.wjCompareMaxIndex
    }
    updateHistoryFlags()
    applyLocationState(readLocationParams())
  }

  function handleHashChange() {
    applyLocationState(readLocationParams())
  }

  onMount(() => {
    const initialState = window.history.state
    const existingIndex =
      initialState &&
      typeof initialState === "object" &&
      typeof initialState.wjCompareIndex === "number" &&
      Number.isInteger(initialState.wjCompareIndex) &&
      initialState.wjCompareIndex >= 0
        ? initialState.wjCompareIndex
        : 0
    historyIndex = existingIndex
    historyMaxIndex = existingIndex
    window.history.replaceState(
      {
        ...(initialState && typeof initialState === "object" ? initialState : {}),
        wjCompareIndex: historyIndex,
        wjCompareMaxIndex: historyMaxIndex
      },
      "",
      `${window.location.pathname}${window.location.search}${window.location.hash}`
    )
    updateHistoryFlags()

    const initialFragment = sanitizeFragment(window.location.hash)
    if (initialFragment !== fragment) {
      fragment = initialFragment
      fragmentDraft = initialFragment ?? ""
    }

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
          sendFragmentToFrame(sourceFrame)
        } else {
          targetReady = true
          if (typeof msg.title === "string") targetTitle = msg.title
          sendDisplayToFrame(targetFrame)
          sendFragmentToFrame(targetFrame)
        }
      } else if (msg.type === "wj-compare-scroll" && typeof msg.ratio === "number") {
        scrollPercent = Math.round(Math.min(1, Math.max(0, msg.ratio)) * 100)
        if (!syncScroll) return
        if (isFromSource) {
          forwardScroll(targetFrame, msg.ratio)
        } else if (isFromTarget) {
          forwardScroll(sourceFrame, msg.ratio)
        }
      } else if (msg.type === "wj-compare-dismiss" && Number.isSafeInteger(msg.index)) {
        const peer = isFromSource ? targetFrame : sourceFrame
        peer?.contentWindow?.postMessage(
          { type: "wj-compare-dismiss", index: msg.index },
          "*"
        )
      } else if (msg.type === "wj-compare-navigate") {
        const nextOffset =
          msg.offset === null
            ? null
            : typeof msg.offset === "number" && Number.isInteger(msg.offset)
              ? sanitizeOffset(String(msg.offset))
              : null
        const nextFragment =
          typeof msg.fragment === "string" ? sanitizeFragment(msg.fragment) : null
        navigateCompare({ offset: nextOffset, fragment: nextFragment })
      }
    }

    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.composedPath()[0]
      const key = compareShortcut(event, target instanceof HTMLElement ? target : null)
      if (!key) return
      event.preventDefault()
      if (key === "r") reloadPanes()
      else if (key === "s") syncScroll = !syncScroll
      else if (key === "f") setFocusMode(!focus)
      else if (key === "x") swapPanes()
      else stepOffset(key === "[" ? -1 : 1)
    }

    window.addEventListener("message", onMessage)
    window.addEventListener("keydown", onKeyDown)
    window.addEventListener("popstate", handlePopState)
    window.addEventListener("hashchange", handleHashChange)
    return () => {
      window.clearTimeout(copyTimer)
      window.removeEventListener("message", onMessage)
      window.removeEventListener("keydown", onKeyDown)
      window.removeEventListener("popstate", handlePopState)
      window.removeEventListener("hashchange", handleHashChange)
    }
  })
</script>

<svelte:head>
  <title>
    Parallel View — {sourceSlug}{offset !== null ? ` (offset ${offset})` : ""}{fragment
      ? `#${fragment}`
      : ""}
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
        class="wj-btn wj-btn-icon"
        title="Back"
        aria-label="Back"
        disabled={!canGoBack}
        onclick={goBack}
      >
        ←
      </button>
      <button
        type="button"
        class="wj-btn wj-btn-icon"
        title="Forward"
        aria-label="Forward"
        disabled={!canGoForward}
        onclick={goForward}
      >
        →
      </button>
      <button
        type="button"
        class={["wj-btn wj-page-pill", { "wj-btn-active": showSelector }]}
        aria-expanded={showSelector}
        title="Change compared sites and slugs"
        onclick={() => (showSelector = !showSelector)}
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
        aria-label="Swap panes"
        title="Swap source and translation panes (Alt+X)"
        onclick={swapPanes}
      >
        ⇄
      </button>
    </div>

    <div class="wj-compare-controls">
      <button
        type="button"
        class="wj-btn"
        onclick={copyLink}
        aria-label="Copy compare link"
      >
        <span aria-live="polite">{copyStatus || "Copy link"}</span>
      </button>
      <button
        type="button"
        class="wj-btn wj-btn-icon"
        aria-label="Keyboard shortcuts"
        title="Keyboard shortcuts"
        popovertarget="compare-shortcuts"
      >
        ?
      </button>
      <div id="compare-shortcuts" popover="auto">
        <strong>Keyboard shortcuts</strong>
        <div>Alt+S · Toggle sync scroll</div>
        <div>Alt+F · Toggle focus mode</div>
        <div>Alt+X · Swap panes</div>
        <div>Alt+[ · Previous offset</div>
        <div>Alt+] · Next offset</div>
        <div>Alt+R · Reload panes</div>
      </div>
      <div class="wj-segmented" role="group" aria-label="Reading mode (Alt+F)">
        <button
          type="button"
          class={["wj-btn", { "wj-btn-active": focus }]}
          title="Hide wiki header, sidebar, and footer to maximize reading width (Alt+F)"
          onclick={() => setFocusMode(true)}
        >
          Focus
        </button>
        <button
          type="button"
          class={["wj-btn", { "wj-btn-active": !focus }]}
          title="Show full Wikidot chrome (header, sidebar, footer) (Alt+F)"
          onclick={() => setFocusMode(false)}
        >
          Full page
        </button>
      </div>

      <select
        class="wj-select"
        bind:value={zoom}
        onchange={handleDisplayChange}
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
          class={["wj-btn", { "wj-btn-active": offset === null }]}
          onclick={() => setOffset(null)}
        >
          Off
        </button>
        <button
          type="button"
          class={["wj-btn", { "wj-btn-active": offset === 0 }]}
          onclick={() => setOffset(0)}
        >
          0
        </button>
        <button
          type="button"
          class={["wj-btn", { "wj-btn-active": offset === 1 }]}
          onclick={() => setOffset(1)}
        >
          1
        </button>
        <button
          type="button"
          class="wj-btn"
          title="Previous offset (Alt+[)"
          onclick={() => stepOffset(-1)}
        >
          −
        </button>
        <button
          type="button"
          class="wj-btn"
          title="Next offset (Alt+])"
          onclick={() => stepOffset(1)}
        >
          +
        </button>
        <input
          class="wj-input wj-offset-number"
          type="text"
          inputmode="numeric"
          pattern="[0-9]*"
          aria-label="Offset number"
          title="Jump to a ListPages offset"
          placeholder="–"
          bind:value={offsetDraft}
          onchange={applyOffsetDraft}
          onkeydown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault()
              applyOffsetDraft()
            }
          }}
        />
        {#if offset !== null && offset > 1}
          <span class="wj-badge">{offset}</span>
        {/if}
      </div>

      <form
        class="wj-fragment-group"
        aria-label="Fragment navigation"
        onsubmit={(event) => {
          event.preventDefault()
          applyFragmentDraft()
        }}
      >
        <span class="wj-control-label">Fragment</span>
        <input
          class="wj-input wj-fragment-input"
          aria-label="Fragment anchor"
          placeholder="section-id"
          title="Jump both panes to a fragment anchor"
          bind:value={fragmentDraft}
        />
        <button type="submit" class="wj-btn" title="Go to fragment">Go</button>
        {#if fragment}
          <button
            type="button"
            class="wj-btn"
            title="Clear fragment"
            aria-label="Clear fragment"
            onclick={clearFragment}
          >
            ×
          </button>
        {/if}
      </form>

      <label class="wj-toggle" title="Toggle synchronized scrolling (Alt+S)">
        <input type="checkbox" bind:checked={syncScroll} />
        Sync scroll
        <span class="wj-scroll-pct">{scrollPercent}%</span>
      </label>

      <label class="wj-toggle" title="Mirror tabs and collapsibles between panes">
        <input
          type="checkbox"
          bind:checked={syncControls}
          onchange={handleDisplayChange}
        />
        Sync controls
      </label>
      <a
        class="wj-btn"
        href={resolve(
          buildSourceDiffUrl({ sourceSite, sourceSlug, targetSite, targetSlug })
        )}
      >
        Source Diff
      </a>

      <select
        class="wj-select"
        bind:value={layout}
        onchange={handleLayoutChange}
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
        onclick={reloadPanes}
      >
        Reload
      </button>
    </div>
  </header>

  {#if showSelector}
    <form
      class="wj-selector-drawer"
      onsubmit={(event) => {
        event.preventDefault()
        applySelection()
      }}
    >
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
    class={[`wj-compare-grid wj-layout-${layout}`, { "wj-dragging": isDragging }]}
    style={layout === "side-by-side"
      ? `grid-template-columns: minmax(0, calc(${splitPercent}% - 3px)) 6px minmax(0, 1fr);`
      : undefined}
  >
    {#if layout !== "target-only"}
      <section class="wj-compare-pane">
        <div class="wj-pane-header">
          <span class="wj-pane-label">
            <span class={["wj-status-dot", { "wj-status-ready": sourceReady }]}></span>
            <strong>Original</strong>
            <code>
              {sourceSite}/{sourceSlug}{offset !== null
                ? `/offset/${offset}`
                : ""}{fragment ? `#${fragment}` : ""}
            </code>
            {#if sourceTitle}
              <span class="wj-pane-title">— {sourceTitle}</span>
            {/if}
          </span>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
          <a href={sourceUrl} target="_blank" rel="noopener noreferrer">Open ↗</a>
        </div>
        {#key sourcePaneUrl}
          <iframe bind:this={sourceFrame} title="Original page" src={sourcePaneUrl}
          ></iframe>
        {/key}
      </section>
    {/if}

    {#if layout === "side-by-side"}
      <div
        class="wj-divider"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize comparison panes (double-click to reset)"
        title="Drag to resize panes; double-click to reset to 50/50"
        onpointerdown={startDividerDrag}
        onpointermove={moveDividerDrag}
        onpointerup={endDividerDrag}
        onpointercancel={endDividerDrag}
        ondblclick={resetDivider}
      ></div>
    {/if}

    {#if layout !== "source-only"}
      <section class="wj-compare-pane">
        <div class="wj-pane-header">
          <span class="wj-pane-label">
            <span class={["wj-status-dot", { "wj-status-ready": targetReady }]}></span>
            <strong>Translation</strong>
            <code>
              {targetSite}/{targetSlug}{offset !== null
                ? `/offset/${offset}`
                : ""}{fragment ? `#${fragment}` : ""}
            </code>
            {#if targetTitle}
              <span class="wj-pane-title">— {targetTitle}</span>
            {/if}
          </span>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
          <a href={targetUrl} target="_blank" rel="noopener noreferrer">Open ↗</a>
        </div>
        {#key targetPaneUrl}
          <iframe bind:this={targetFrame} title="Translated page" src={targetPaneUrl}
          ></iframe>
        {/key}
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
  #compare-shortcuts {
    padding: 12px 16px;
    font-size: 14px;
    line-height: 1.8;
    color: #dbe4f3;
    background: #151922;
    border: 1px solid #526078;
    border-radius: 6px;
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
  .wj-btn:disabled {
    cursor: default;
    opacity: 0.4;
  }
  .wj-btn:disabled:hover {
    background: #1d2330;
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
  .wj-offset-number {
    width: 40px;
    padding-right: 4px;
    padding-left: 4px;
    text-align: center;
  }
  .wj-fragment-group {
    display: flex;
    gap: 4px;
    align-items: center;
    margin: 0;
  }
  .wj-fragment-input {
    width: 92px;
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
