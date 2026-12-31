<script lang="ts">
  import type { WikitextSyntaxDiagnostic } from "$lib/wikidot/wikitext-syntax-diagnostics"
  import {
    describeWikitextIssue,
    wikitextGuardSummary,
    wikitextInterfaceText,
    wikitextLineAt,
    type WikitextMessageLocale
  } from "$lib/wikidot/wikitext-syntax-messages"

  const MAX_LISTED = 10

  let {
    problems,
    source,
    locale,
    title,
    jumpLabel,
    saveAnywayLabel,
    onJump,
    onSaveAnyway,
    onDismiss
  }: {
    problems: readonly WikitextSyntaxDiagnostic[]
    source: string
    locale: WikitextMessageLocale
    title: string
    jumpLabel: string
    saveAnywayLabel: string
    onJump: () => void
    onSaveAnyway: () => void
    onDismiss: () => void
  } = $props()

  let dialog: HTMLDivElement
  let jumpButton: HTMLButtonElement
  let lastActive: Element | null = null
  let jumped = false

  $effect(() => {
    if (!dialog) return
    lastActive = document.activeElement
    jumpButton?.focus()
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault()
        onDismiss()
        return
      }
      if (event.key !== "Tab") return
      const focusable = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [href], input, textarea, select, [tabindex]:not([tabindex="-1"])'
        )
      )
      if (focusable.length === 0) return
      const index = focusable.indexOf(document.activeElement as HTMLElement)
      const next =
        focusable[
          (index + (event.shiftKey ? -1 : 1) + focusable.length) % focusable.length
        ]
      event.preventDefault()
      next?.focus()
    }
    dialog.addEventListener("keydown", keydown)
    return () => {
      dialog.removeEventListener("keydown", keydown)
      if (!jumped) (lastActive as HTMLElement | null)?.focus?.()
    }
  })
</script>

<div
  class="wikitext-save-guard-backdrop"
  role="presentation"
  onclick={(event) => event.target === event.currentTarget && onDismiss()}
>
  <div
    bind:this={dialog}
    class="wikitext-save-guard"
    role="dialog"
    aria-modal="true"
    aria-labelledby="wikitext-save-guard-title"
  >
    <h2 id="wikitext-save-guard-title">{title}</h2>
    <p>{wikitextGuardSummary(problems.length, locale)}</p>
    <ul>
      {#each problems.slice(0, MAX_LISTED) as problem (problem)}
        <li>
          {wikitextInterfaceText(locale).line(wikitextLineAt(source, problem.from))}:
          {describeWikitextIssue(problem, source, locale).title}
        </li>
      {/each}
    </ul>
    <div class="wikitext-save-guard-actions">
      <button
        bind:this={jumpButton}
        type="button"
        onclick={() => {
          jumped = true
          onJump()
        }}
      >
        {jumpLabel}
      </button>
      <button type="button" onclick={onSaveAnyway}>{saveAnywayLabel}</button>
    </div>
  </div>
</div>

<style>
  .wikitext-save-guard-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1000;
    display: grid;
    place-items: center;
    padding: 1rem;
    background: rgb(0 0 0 / 45%);
  }

  .wikitext-save-guard {
    width: min(32rem, 100%);
    padding: 1rem;
    color: var(--col-text, #111);
    background: var(--col-background-dim, #fff);
    border: 1px solid var(--col-border, #777);
    box-shadow: 0 0.5rem 2rem rgb(0 0 0 / 35%);
  }

  .wikitext-save-guard-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    justify-content: flex-end;
  }
</style>
