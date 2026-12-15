<script lang="ts">
  import { autocompletion } from "@codemirror/autocomplete"
  import { defaultKeymap, history, historyKeymap } from "@codemirror/commands"
  import { linter, lintGutter } from "@codemirror/lint"
  import { Compartment, EditorState, type Extension } from "@codemirror/state"
  import { EditorView, keymap, lineNumbers } from "@codemirror/view"
  import { onDestroy, onMount } from "svelte"
  import {
    DEFAULT_SHEAF_SETTINGS,
    loadSheafSettings,
    type SheafSettings
  } from "../settings"
  import { sheafFormattingKeymap } from "./formatting-assistance"
  import { ftmlLanguage } from "./ftml-language"
  import { ftmlCompletionSource, ftmlLinterSource } from "./ftml-language-service"
  import {
    createFtmlSpellcheckLinter,
    cursorLinesChanged,
    type PersonalDictionary,
    type SpellDictionary
  } from "./spellcheck"

  export type SheafEditorRole = "page" | "forum" | "comment" | "readonly"

  interface Props {
    value?: string
    role?: SheafEditorRole
    settings?: SheafSettings
    dictionary?: SpellDictionary | null
    personalDictionary?: PersonalDictionary
    onchange?: (nextValue: string) => void
  }

  let {
    value = $bindable(""),
    role = "page",
    settings: suppliedSettings,
    dictionary = null,
    personalDictionary,
    onchange
  }: Props = $props()

  let savedSettings = $state({ ...DEFAULT_SHEAF_SETTINGS })
  const settings = $derived(suppliedSettings ?? savedSettings)
  const spelling = new Compartment()
  let hostElement: HTMLDivElement | undefined = $state()
  let view = $state.raw<EditorView | null>(null)

  function buildExtensions(): Extension[] {
    const extensions: Extension[] = [
      ftmlLanguage,
      history(),
      keymap.of([...sheafFormattingKeymap, ...defaultKeymap, ...historyKeymap]),
      autocompletion({ override: [ftmlCompletionSource] }),
      linter(ftmlLinterSource),
      spelling.of([]),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          const next = update.state.doc.toString()
          value = next
          onchange?.(next)
        }
      })
    ]

    if (settings.gutters) {
      extensions.push(lineNumbers(), lintGutter())
    }
    if (settings.lineWrapping) {
      extensions.push(EditorView.lineWrapping)
    }
    if (role === "readonly") {
      extensions.push(EditorState.readOnly.of(true))
    }
    return extensions
  }

  $effect(() => {
    const nearCursor = settings.spellcheckNearCursor
    const extension =
      settings.spellcheck && dictionary
        ? linter(createFtmlSpellcheckLinter(dictionary, personalDictionary, nearCursor), {
            needsRefresh: nearCursor ? cursorLinesChanged : undefined
          })
        : []
    view?.dispatch({ effects: spelling.reconfigure(extension) })
  })

  onMount(() => {
    if (!hostElement) return
    if (!suppliedSettings) savedSettings = loadSheafSettings(globalThis.localStorage)
    view = new EditorView({
      state: EditorState.create({
        doc: value,
        extensions: buildExtensions()
      }),
      parent: hostElement
    })
  })

  onDestroy(() => {
    view?.destroy()
    view = null
  })
</script>

<div class="wj-sheaf-editor" data-role={role} bind:this={hostElement}></div>

<style>
  .wj-sheaf-editor {
    min-height: 12rem;
    background: var(--wj-editor-bg, #fff);
    border: 1px solid var(--wj-border-color, #ccc);
    border-radius: 4px;
  }
</style>
