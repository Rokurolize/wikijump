<script lang="ts">
  import { defaultKeymap, history, historyKeymap } from "@codemirror/commands"
  import { bracketMatching, syntaxHighlighting } from "@codemirror/language"
  import { highlightSelectionMatches, searchKeymap } from "@codemirror/search"
  import { Compartment, EditorState, Prec } from "@codemirror/state"
  import {
    crosshairCursor,
    drawSelection,
    dropCursor,
    EditorView,
    highlightActiveLine,
    highlightActiveLineGutter,
    highlightSpecialChars,
    keymap,
    lineNumbers,
    placeholder as editorPlaceholder,
    rectangularSelection
  } from "@codemirror/view"
  import { diagnosticCount, setDiagnosticsEffect } from "@codemirror/lint"
  import type { Diagnostic } from "@codemirror/lint"
  import { classHighlighter } from "@lezer/highlight"
  import SheafSettingsMenu from "$lib/component/SheafSettingsMenu.svelte"
  import WikitextEditorToolbar from "$lib/component/WikitextEditorToolbar.svelte"
  import {
    DEFAULT_SHEAF_SETTINGS,
    loadSheafSettings,
    saveSheafSettings,
    type SheafSettings
  } from "$lib/editor/settings"
  import { browserSpellcheck } from "$lib/editor/sheaf/spellcheck"
  import {
    clampSelectionToDoc,
    loadSheafState,
    saveSheafState,
    SHEAF_STATE_VERSION
  } from "$lib/editor/state"
  import {
    currentEditorLabels,
    formatEditorLabel
  } from "$lib/wikidot/editor-labels-client"
  import {
    insertAltTextIntoWikitext,
    scanMissingAltText
  } from "$lib/wikidot/editor-alt-text"
  import {
    detectHorizontalSwipe,
    nextMobilePaneForSwipe,
    type MobileEditorPane,
    type TouchPoint
  } from "$lib/wikidot/mobile-editor"
  import { wikitextAssistExtensions } from "$lib/wikidot/wikitext-editor-assist"
  import {
    applyToolbarOperation,
    toolbarOperations,
    type ToolbarOperationId
  } from "$lib/wikidot/wikitext-editor-toolbar"
  import { wikitextEditorLanguage } from "$lib/wikidot/wikitext-editor-language"
  import { onMount } from "svelte"
  import WikitextSaveGuard from "$lib/component/WikitextSaveGuard.svelte"
  import { createWikitextSaveGuard } from "$lib/wikidot/wikitext-save-guard"
  import {
    diagnoseWikitext,
    type WikitextSyntaxDiagnostic
  } from "$lib/wikidot/wikitext-syntax-diagnostics"

  let {
    value = $bindable(""),
    name = "wikitext",
    label = "Page source",
    placeholder = "",
    id = "wikitext-editor",
    storageKey = "",
    previewHtml = "",
    onRequestPreview
  }: {
    value?: string
    name?: string
    label?: string
    placeholder?: string
    id?: string
    storageKey?: string
    previewHtml?: string
    onRequestPreview?: () => void
  } = $props()

  let host: HTMLDivElement
  let enhanced = $state(false)
  let hintCount = $state(0)
  let direction = $state<"ltr" | "rtl">("ltr")
  let sheafSettings = $state<SheafSettings>({ ...DEFAULT_SHEAF_SETTINGS })
  let altTextDraft = $state("")
  let altPromptDismissed = $state(false)
  let mobilePane = $state<MobileEditorPane>("write")
  let mobileLintOpen = $state(false)
  let swipeStart: TouchPoint | null = null
  const altReport = $derived(scanMissingAltText(value))
  let view: EditorView | undefined
  let composing = false
  let pendingExternalValue: string | null = null
  const gutterCompartment = new Compartment()
  const wrapCompartment = new Compartment()
  const contentAttrCompartment = new Compartment()
  const labels = $derived(currentEditorLabels())
  const effectiveDirection = $derived<"ltr" | "rtl">(
    sheafSettings.rtlPreview ? "rtl" : direction
  )
  let mirroredValue = value
  let diagnostics = $state<WikitextSyntaxDiagnostic[]>([])
  let guardOpen = $state(false)
  let diagnosticsTimer: ReturnType<typeof setTimeout> | undefined

  const persistCurrentState = () => {
    if (!view || !storageKey || !sheafSettings.restoreState) return
    const selection = view.state.selection.main
    saveSheafState(globalThis.localStorage, {
      version: SHEAF_STATE_VERSION,
      key: storageKey,
      savedAt: Date.now(),
      doc: view.state.doc.toString(),
      selectionAnchor: selection.anchor,
      selectionHead: selection.head,
      scrollTop: view.scrollDOM.scrollTop,
      scrollLeft: view.scrollDOM.scrollLeft
    })
  }

  const buildContentAttributes = (dir: "ltr" | "rtl", settings: SheafSettings) => [
    browserSpellcheck(settings),
    EditorView.contentAttributes.of({
      "role": "textbox",
      "aria-label": label,
      "aria-multiline": "true",
      "aria-describedby": `${id}-toolbar-note`,
      "autocapitalize": "off",
      "autocorrect": "off",
      "dir": dir,
      "tabindex": "0"
    })
  ]

  const applySettingsToView = (next: SheafSettings) => {
    saveSheafSettings(globalThis.localStorage, next)
    if (!view) return
    const dir: "ltr" | "rtl" = next.rtlPreview ? "rtl" : direction
    view.dispatch({
      effects: [
        gutterCompartment.reconfigure(
          next.gutters ? [lineNumbers(), highlightActiveLineGutter()] : []
        ),
        wrapCompartment.reconfigure(next.lineWrapping ? EditorView.lineWrapping : []),
        contentAttrCompartment.reconfigure(buildContentAttributes(dir, next))
      ]
    })
    view.contentDOM.dir = dir
  }

  const synchronizeValue = EditorView.updateListener.of((update) => {
    if (update.docChanged) {
      mirroredValue = update.state.doc.toString()
      if (!composing && !view?.composing) value = mirroredValue
    }
    if (update.docChanged || update.selectionSet) {
      persistCurrentState()
    }
    if (update.docChanged) scheduleDiagnostics(update.state.doc.toString())
    if (
      update.transactions.some((transaction) =>
        transaction.effects.some((effect) => effect.is(setDiagnosticsEffect))
      )
    ) {
      hintCount = diagnosticCount(update.state)
    }
  })

  const focusDiagnostic = (diagnostic: WikitextSyntaxDiagnostic) => {
    if (!view) return
    view.dispatch({
      selection: {
        anchor: diagnostic.from,
        head: Math.max(diagnostic.from, diagnostic.to)
      },
      scrollIntoView: true
    })
    setTimeout(() => view?.focus(), 0)
  }

  const saveGuard = createWikitextSaveGuard({
    onJump: focusDiagnostic,
    onOpen: () => (guardOpen = true),
    onClose: () => (guardOpen = false)
  })

  const scheduleDiagnostics = (source: string) => {
    diagnostics = diagnoseWikitext(source)
    if (diagnosticsTimer) clearTimeout(diagnosticsTimer)
    diagnosticsTimer = setTimeout(() => {
      const currentView = view
      if (!currentView) return
      const mapped: Diagnostic[] = diagnostics.map((issue) => ({
        from: Math.min(issue.from, currentView.state.doc.length),
        to: Math.min(currentView.state.doc.length, Math.max(issue.from + 1, issue.to)),
        severity: "error",
        message: issue.message,
        source: "wikitext"
      }))
      currentView.dispatch({ effects: setDiagnosticsEffect.of(mapped) })
    }, 300)
  }

  export const requestSaveGuard = (): Promise<boolean> => saveGuard.request(diagnostics)

  const runToolbarOperation = (operation: ToolbarOperationId) => {
    if (!view) return
    const state = view.state
    const selection = state.selection.main
    const input = {
      text: state.doc.toString(),
      from: selection.from,
      to: selection.to
    }
    const options: { linkTarget?: string; imageSource?: string } = {}
    if (operation === "link") {
      // eslint-disable-next-line no-alert
      const target = globalThis.prompt(labels.linkPrompt)
      if (target === null) return
      options.linkTarget = target
    }
    if (operation === "image") {
      // eslint-disable-next-line no-alert
      const source = globalThis.prompt(labels.imagePrompt)
      if (source === null) return
      options.imageSource = source
    }
    const result = applyToolbarOperation(input, operation, options)
    if (!result) return
    view.dispatch({
      changes: { from: 0, to: state.doc.length, insert: result.text },
      selection: { anchor: result.from, head: result.to }
    })
    view.focus()
  }

  const toolbarKeymap = toolbarOperations.flatMap((operation) =>
    operation.shortcut
      ? [
          {
            key: operation.shortcut.key,
            run: () => {
              runToolbarOperation(operation.id)
              return true
            }
          }
        ]
      : []
  )

  onMount(() => {
    sheafSettings = loadSheafSettings(globalThis.localStorage)
    const syncDirection = () => {
      direction = document.documentElement.dir.toLowerCase() === "rtl" ? "rtl" : "ltr"
      const dir: "ltr" | "rtl" = sheafSettings.rtlPreview ? "rtl" : direction
      if (view) view.contentDOM.dir = dir
    }
    syncDirection()
    const directionObserver = new MutationObserver(syncDirection)
    directionObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["dir"]
    })

    const restored =
      storageKey && sheafSettings.restoreState
        ? loadSheafState(globalThis.localStorage, storageKey)
        : null
    const initialDoc = restored && !value ? restored.doc : value
    if (initialDoc !== value) {
      mirroredValue = initialDoc
      value = initialDoc
    }
    const initialSelection = restored
      ? clampSelectionToDoc(
          restored.selectionAnchor,
          restored.selectionHead,
          initialDoc.length
        )
      : undefined
    const initialDir: "ltr" | "rtl" = sheafSettings.rtlPreview ? "rtl" : direction

    view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: initialDoc,
        ...(initialSelection ? { selection: initialSelection } : {}),
        extensions: [
          gutterCompartment.of(
            sheafSettings.gutters ? [lineNumbers(), highlightActiveLineGutter()] : []
          ),
          highlightSpecialChars(),
          history(),
          drawSelection(),
          dropCursor(),
          EditorState.allowMultipleSelections.of(true),
          rectangularSelection(),
          crosshairCursor(),
          highlightActiveLine(),
          bracketMatching(),
          highlightSelectionMatches(),
          wikitextEditorLanguage.extension,
          syntaxHighlighting(classHighlighter),
          wikitextAssistExtensions,
          wrapCompartment.of(sheafSettings.lineWrapping ? EditorView.lineWrapping : []),
          contentAttrCompartment.of(buildContentAttributes(initialDir, sheafSettings)),
          EditorView.domEventHandlers({
            scroll: () => {
              persistCurrentState()
              return false
            },
            compositionstart: () => {
              composing = true
              return false
            },
            compositionend: () => {
              composing = false
              const documentText = view?.state.doc.toString() ?? mirroredValue
              if (pendingExternalValue !== null) {
                const next = pendingExternalValue
                pendingExternalValue = null
                if (next !== documentText) {
                  view?.dispatch({
                    changes: { from: 0, to: view.state.doc.length, insert: next }
                  })
                }
              }
              mirroredValue = view?.state.doc.toString() ?? documentText
              value = mirroredValue
              return false
            }
          }),
          synchronizeValue,
          placeholder ? editorPlaceholder(placeholder) : [],
          Prec.high(keymap.of(toolbarKeymap)),
          keymap.of([...historyKeymap, ...searchKeymap, ...defaultKeymap])
        ]
      })
    })
    if (restored) {
      view.scrollDOM.scrollTop = restored.scrollTop
      view.scrollDOM.scrollLeft = restored.scrollLeft
    }
    enhanced = true
    scheduleDiagnostics(initialDoc)
    return () => {
      if (diagnosticsTimer) clearTimeout(diagnosticsTimer)
      persistCurrentState()
      directionObserver.disconnect()
      view?.destroy()
      view = undefined
    }
  })

  const focusEnhancedEditor = () => {
    if (enhanced) view?.focus()
  }

  const applyQuickAltText = () => {
    const firstMissing = altReport.missingAltItems[0]
    if (!firstMissing || !altTextDraft.trim()) return
    value = insertAltTextIntoWikitext(value, firstMissing, altTextDraft)
    altTextDraft = ""
  }

  const selectMobilePane = (pane: MobileEditorPane) => {
    mobilePane = pane
    if (pane === "preview") {
      onRequestPreview?.()
    }
  }

  const handleTouchStart = (event: TouchEvent) => {
    const touch = event.changedTouches[0]
    if (!touch) return
    swipeStart = { x: touch.clientX, y: touch.clientY, timeMs: Date.now() }
  }

  const handleTouchEnd = (event: TouchEvent) => {
    const touch = event.changedTouches[0]
    if (!touch || !swipeStart) return
    const directionDetected = detectHorizontalSwipe(swipeStart, {
      x: touch.clientX,
      y: touch.clientY,
      timeMs: Date.now()
    })
    swipeStart = null
    if (!directionDetected) return
    const nextPane = nextMobilePaneForSwipe(mobilePane, directionDetected)
    if (nextPane !== mobilePane) {
      selectMobilePane(nextPane)
    }
  }

  $effect(() => {
    if (!view) return
    if (composing || view.composing) {
      pendingExternalValue = value
      return
    }
    if (value === mirroredValue || value === view.state.doc.toString()) return
    mirroredValue = value
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: value }
    })
  })
</script>

<div
  class={[
    "wikitext-editor",
    {
      "wikitext-editor-enhanced": enhanced,
      "wikitext-editor-dark": sheafSettings.darkMode
    }
  ]}
  data-mobile-pane={mobilePane}
  dir={effectiveDirection}
  role="region"
  aria-label={label}
  ontouchstart={handleTouchStart}
  ontouchend={handleTouchEnd}
>
  <div class="wikitext-editor-mobile-tabs" role="tablist" aria-label="Editor view">
    <button
      type="button"
      role="tab"
      aria-selected={mobilePane === "write"}
      onclick={() => selectMobilePane("write")}
    >
      Write
    </button>
    <button
      type="button"
      role="tab"
      aria-selected={mobilePane === "preview"}
      onclick={() => selectMobilePane("preview")}
    >
      Preview
    </button>
  </div>
  {#if enhanced}
    <SheafSettingsMenu
      {labels}
      bind:settings={sheafSettings}
      onChange={applySettingsToView}
    />
    <WikitextEditorToolbar
      noteId={`${id}-toolbar-note`}
      {labels}
      onOperate={runToolbarOperation}
    />
  {/if}
  {#if !altPromptDismissed && altReport.missingAltItems.length > 0}
    <div class="wikitext-editor-alt-prompt" role="status" aria-live="polite">
      <span>
        Accessibility tip: {altReport.missingAltItems.length}
        {altReport.missingAltItems.length === 1 ? "image is" : "images are"} missing alt text
        (line {altReport.missingAltItems[0].line}).
      </span>
      <input
        type="text"
        aria-label="Describe this image for screen readers"
        placeholder="Describe this image..."
        bind:value={altTextDraft}
      />
      <button type="button" onclick={applyQuickAltText}>Add alt text</button>
      <button type="button" onclick={() => (altPromptDismissed = true)}>Dismiss</button>
    </div>
  {:else if altReport.allHaveAlt}
    <p class="wikitext-editor-alt-reward" role="status" aria-live="polite">
      Great job! All {altReport.totalMediaCount}
      {altReport.totalMediaCount === 1 ? "image includes" : "images include"} alt text.
    </p>
  {/if}
  <textarea
    {id}
    {name}
    class="editor-wikitext wikitext-editor-fallback"
    aria-label={label}
    aria-hidden={enhanced ? "true" : undefined}
    tabindex={enhanced ? -1 : undefined}
    spellcheck={sheafSettings.spellcheck && !sheafSettings.spellcheckNearCursor}
    {placeholder}
    onfocus={focusEnhancedEditor}
    bind:value></textarea>
  <div
    class={[
      "wikitext-editor-cm",
      { "wikitext-editor-mobile-hidden": mobilePane === "preview" }
    ]}
    bind:this={host}
  ></div>
  {#if enhanced && sheafSettings.debugMode}
    <p class="wikitext-editor-debug-bar" role="status">
      dir={effectiveDirection} · chars={value.length} · lines={value.split("\n").length}
    </p>
  {/if}
  <div
    class={[
      "wikitext-editor-mobile-preview",
      { "wikitext-editor-mobile-hidden": mobilePane !== "preview" }
    ]}
    aria-live="polite"
  >
    {#if previewHtml}
      <!-- eslint-disable-next-line svelte/no-at-html-tags -- server-rendered preview markup -->
      {@html previewHtml}
    {:else}
      <p class="wikitext-editor-mobile-preview-empty">
        Swipe right to return to editing.
      </p>
    {/if}
  </div>
  {#if enhanced && hintCount > 0}
    <button
      type="button"
      class="wikitext-editor-hint-notice"
      aria-expanded={mobileLintOpen}
      onclick={() => (mobileLintOpen = !mobileLintOpen)}
    >
      {formatEditorLabel(labels, "hintNotice", { count: hintCount })}
    </button>
    {#if mobileLintOpen}
      <div class="wikitext-editor-mobile-lint-tooltip" role="tooltip">
        {formatEditorLabel(labels, "hintNotice", { count: hintCount })}
      </div>
    {/if}
  {/if}
  {#if guardOpen}
    <WikitextSaveGuard
      {diagnostics}
      title={labels.wikitextSaveGuardTitle}
      jumpLabel={labels.wikitextSaveGuardJump}
      saveAnywayLabel={labels.wikitextSaveGuardSaveAnyway}
      onJump={saveGuard.jump}
      onSaveAnyway={saveGuard.saveAnyway}
      onDismiss={saveGuard.dismiss}
    />
  {/if}
</div>

<style global lang="scss">
  .wikitext-editor {
    position: relative;
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 100%;
  }

  .wikitext-editor-fallback {
    width: 100%;
    height: 60vh;
    font-family: var(--font-mono, monospace);
  }

  .wikitext-editor-enhanced .wikitext-editor-fallback {
    position: absolute;
    width: 0;
    height: 0;
    padding: 0;
    overflow: hidden;
    border: 0;
    opacity: 0;
  }

  .wikitext-editor-toolbar {
    box-sizing: border-box;
    width: 100%;
    max-width: 100%;
    padding: 0.25rem;
    margin: 0 0 0.25rem;
    background: var(--col-background, rgb(246, 246, 246));
    border: 1px solid var(--col-border, rgb(180, 180, 180));
  }

  .wikitext-editor-toolbar-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.2rem;
    max-width: 100%;
  }

  .wikitext-editor-toolbar button {
    min-width: 1.9rem;
    min-height: 1.8rem;
    padding: 0.15rem 0.35rem;
    font: inherit;
    font-size: 0.86em;
    color: var(--col-text, rgb(20, 20, 20));
    cursor: pointer;
    background: var(--col-background-dim, rgb(255, 255, 255));
    border: 1px solid var(--col-border, rgb(150, 150, 150));
    border-radius: 2px;
  }

  .wikitext-editor-toolbar button:hover {
    background: var(--col-background-hover, rgb(235, 240, 245));
  }

  .wikitext-editor-toolbar button:focus-visible {
    outline: 2px solid var(--col-hint, rgb(50, 100, 180));
    outline-offset: 1px;
  }

  .wikitext-editor-toolbar-note {
    margin: 0.25rem 0 0;
    font-size: 0.82em;
    line-height: 1.35;
    color: var(--col-text-dim, rgb(80, 80, 80));
  }

  .wikitext-editor-cm {
    width: 100%;
    max-width: 100%;
  }

  .wikitext-editor-mobile-tabs {
    display: none;
    gap: 0.25rem;
    margin-bottom: 0.25rem;
  }

  .wikitext-editor-mobile-preview {
    display: none;
    min-height: 14rem;
    padding: 0.75rem;
    border: 1px solid var(--col-border, rgb(180, 180, 180));
  }

  .wikitext-editor-alt-prompt,
  .wikitext-editor-alt-reward {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    align-items: center;
    padding: 0.4rem 0.6rem;
    margin: 0 0 0.35rem;
    font-size: 0.86em;
    background: var(--col-background, rgb(246, 246, 246));
    border: 1px solid var(--col-border, rgb(180, 180, 180));
    border-radius: 3px;
  }

  @media (max-width: 768px) {
    .wikitext-editor-mobile-tabs {
      display: flex;
    }

    .wikitext-editor-mobile-preview {
      display: block;
    }

    .wikitext-editor-mobile-hidden {
      display: none;
    }
  }

  .wikitext-editor .cm-editor {
    box-sizing: border-box;
    width: 100%;
    max-width: 100%;
    height: 60vh;
    min-height: 14rem;
    color: var(--col-text, rgb(20, 20, 20));
    background: var(--col-background-dim, rgb(255, 255, 255));
    border: 1px solid var(--col-border, rgb(119, 119, 119));
  }

  .wikitext-editor .cm-editor.cm-focused {
    outline: 2px solid var(--col-hint, rgb(50, 100, 180));
    outline-offset: 1px;
    border-color: var(--col-hint, rgb(50, 100, 180));
  }

  .wikitext-editor .cm-scroller {
    overflow: auto;
    overscroll-behavior: auto;
    font-family: var(--font-mono, monospace);
    line-height: 1.45;
    touch-action: pan-x pan-y;
  }

  .wikitext-editor .cm-content {
    box-sizing: border-box;
    min-width: 0;
    padding: 0.45em 0;
  }

  .wikitext-editor .cm-line {
    padding-inline: 0.55em;
    overflow-wrap: anywhere;
  }

  .wikitext-editor .cm-gutters {
    color: var(--col-text-dim, rgb(105, 105, 105));
    background: var(--col-background, rgb(246, 246, 246));
    border-inline-end: 1px solid var(--col-border, rgb(221, 221, 221));
  }

  .wikitext-editor .cm-activeLine {
    background: rgb(80, 130, 190, 0.1);
  }

  .wikitext-editor .cm-activeLineGutter {
    background: rgb(80, 130, 190, 0.16);
  }

  .wikitext-editor .cm-selectionMatch,
  .wikitext-editor .cm-searchMatch {
    background: rgb(255, 210, 80, 0.35);
  }

  .wikitext-editor .tok-heading {
    font-weight: 700;
    color: rgb(166, 67, 93);
  }

  .wikitext-editor .tok-link {
    color: rgb(42, 124, 202);
    text-decoration: underline;
  }

  .wikitext-editor .tok-keyword {
    font-weight: 600;
    color: rgb(139, 83, 180);
  }

  .wikitext-editor .tok-comment {
    color: rgb(93, 132, 72);
  }

  .wikitext-editor .tok-strong {
    font-weight: 700;
  }

  .wikitext-editor .tok-emphasis {
    font-style: italic;
  }

  .wikitext-editor .tok-meta {
    color: rgb(0, 132, 143);
  }

  .wikitext-editor .cm-wikitext-heuristic {
    text-decoration: underline dotted rgb(190, 130, 20);
    text-decoration-thickness: 2px;
    background: rgb(255, 220, 120, 0.22);
  }

  .wikitext-editor .cm-tooltip {
    max-width: min(28rem, 90vw);
    color: var(--col-text, rgb(20, 20, 20));
    background: var(--col-background-dim, rgb(255, 255, 255));
    border: 1px solid var(--col-border, rgb(150, 150, 150));
    border-radius: 2px;
    box-shadow: 0 2px 8px rgb(0, 0, 0, 0.18);
  }

  .wikitext-editor .cm-tooltip-autocomplete ul li[aria-selected] {
    color: var(--col-background-dim, rgb(255, 255, 255));
    background: rgb(50, 100, 180);
  }

  .wikitext-assist-hover {
    padding: 0.45rem 0.6rem;
    font-size: 0.88em;
    line-height: 1.4;
  }

  .wikitext-assist-hover-title {
    font-weight: 700;
  }

  .wikitext-assist-hover-detail {
    color: var(--col-text-dim, rgb(80, 80, 80));
  }

  .wikitext-editor-hint-notice {
    margin: 0.25rem 0 0;
    font-size: 0.82em;
    color: rgb(120, 78, 10);
  }

  .wikitext-editor-debug-bar {
    margin-block: 0.25rem 0;
    font-family: var(--font-mono, monospace);
    font-size: 0.78em;
    color: var(--col-text-dim, rgb(80, 80, 80));
  }

  .wikitext-editor-dark .cm-editor {
    color: rgb(232, 236, 242);
    background: rgb(24, 28, 36);
    border-color: rgb(72, 82, 98);
  }

  .wikitext-editor-dark .cm-gutters {
    color: rgb(156, 168, 184);
    background: rgb(32, 37, 48);
    border-inline-end-color: rgb(62, 72, 88);
  }

  @media (pointer: coarse) {
    .wikitext-editor-toolbar button {
      min-width: 2.75rem;
      min-height: 2.75rem;
    }
  }

  @media (width <= 480px) {
    .wikitext-editor .cm-editor {
      height: 52vh;
      min-height: 12rem;
    }

    .wikitext-editor-toolbar button {
      min-width: 2.75rem;
      min-height: 2.75rem;
    }
  }
</style>
