<script lang="ts">
  import { autocompletion } from "@codemirror/autocomplete"
  import { defaultKeymap, history, historyKeymap } from "@codemirror/commands"
  import { linter, lintGutter } from "@codemirror/lint"
  import { EditorState, type Extension } from "@codemirror/state"
  import { EditorView, keymap, lineNumbers } from "@codemirror/view"
  import { onDestroy, onMount } from "svelte"
  import { DEFAULT_SHEAF_SETTINGS, type SheafSettings } from "../settings"
  import { sheafFormattingKeymap } from "./formatting-assistance"
  import { ftmlLanguage } from "./ftml-language"
  import { ftmlCompletionSource, ftmlLinterSource } from "./ftml-language-service"
  import {
    createFtmlSpellcheckLinter,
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
    settings = DEFAULT_SHEAF_SETTINGS,
    dictionary = null,
    personalDictionary,
    onchange
  }: Props = $props()

  let hostElement: HTMLDivElement | undefined = $state()
  let view: EditorView | null = null

  function buildExtensions(): Extension[] {
    const extensions: Extension[] = [
      ftmlLanguage,
      history(),
      keymap.of([...sheafFormattingKeymap, ...defaultKeymap, ...historyKeymap]),
      autocompletion({ override: [ftmlCompletionSource] }),
      linter(ftmlLinterSource),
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
    if (settings.spellcheck && dictionary) {
      extensions.push(linter(createFtmlSpellcheckLinter(dictionary, personalDictionary)))
    }
    return extensions
  }

  onMount(() => {
    if (!hostElement) return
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
    border: 1px solid var(--wj-border-color, #ccc);
    border-radius: 4px;
    background: var(--wj-editor-bg, #fff);
  }
</style>
